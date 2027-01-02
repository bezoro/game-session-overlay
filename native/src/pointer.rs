//! Controller pointer pilot. Only the in-panel test surface consumes these
//! samples. It never changes the system cursor or sends input to other apps.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use tauri::ipc::Channel;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    sensitivity: u8,
    acceleration: bool,
    deadzone: u8,
    scroll: u8,
    invert: bool,
    swap_ab: bool,
    swap_xy: bool,
}

#[derive(Default, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Motion {
    x: f32,
    y: f32,
    wheel_x: f32,
    wheel_y: f32,
    left: bool,
    right: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Sample {
    Move(Motion),
    Keyboard,
    Back,
    Cancelled,
}

#[derive(Default)]
struct Pointer {
    armed: bool,
    previous: u16,
    next_nudge: Option<Instant>,
    last: Option<Instant>,
}

fn stick(x: i16, y: i16, deadzone: u8, curve: bool) -> (f32, f32) {
    let (x, y) = (x as f32, y as f32);
    let r = x.hypot(y);
    let threshold = 32767.0 * f32::from(deadzone.clamp(5, 65)) / 100.0;
    if r <= threshold {
        return (0., 0.);
    }
    let strength = ((r - threshold) / (32767. - threshold)).min(1.);
    let speed = if curve { strength * strength } else { strength };
    (x / r * speed, y / r * speed)
}

impl Pointer {
    fn step(&mut self, now: Instant, g: XINPUT_GAMEPAD, settings: Settings) -> Option<Sample> {
        let elapsed = self.last.replace(now).map_or(0., |t| {
            now.saturating_duration_since(t).as_secs_f32().min(0.04)
        });
        let buttons = g.wButtons;
        let (a, b) = if settings.swap_ab {
            (XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_A)
        } else {
            (XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B)
        };
        let (x, y) = if settings.swap_xy {
            (XINPUT_GAMEPAD_Y, XINPUT_GAMEPAD_X)
        } else {
            (XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y)
        };
        let (mx, my) = stick(
            g.sThumbLX,
            g.sThumbLY,
            settings.deadzone,
            settings.acceleration,
        );
        let (sx, sy) = stick(g.sThumbRX, g.sThumbRY, settings.deadzone, true);
        let neutral = buttons == 0
            && (mx, my, sx, sy) == (0., 0., 0., 0.)
            && g.bLeftTrigger < 30
            && g.bRightTrigger < 30;
        if !self.armed {
            self.armed = neutral;
            return None;
        }
        let before = std::mem::replace(&mut self.previous, buttons);
        // Release B or Y before changing input modes. No held press carries over.
        if before & b != 0 && buttons & b == 0 {
            return Some(Sample::Back);
        }
        if before & y != 0 && buttons & y == 0 {
            return Some(Sample::Keyboard);
        }
        let nudge = buttons & 15;
        let mut dx = 0.;
        let mut dy = 0.;
        if nudge == 0 {
            self.next_nudge = None;
        } else if before & 15 != nudge || self.next_nudge.is_none_or(|t| now >= t) {
            dx = ((nudge & 8 != 0) as i8 - (nudge & 4 != 0) as i8) as f32;
            dy = ((nudge & 2 != 0) as i8 - (nudge & 1 != 0) as i8) as f32;
            self.next_nudge =
                Some(now + Duration::from_millis(if before & 15 != nudge { 280 } else { 65 }));
        }
        let precision = (f32::from(g.bLeftTrigger) - 30.).max(0.) / 225.;
        let boost = (f32::from(g.bRightTrigger) - 30.).max(0.) / 225.;
        let distance = elapsed
            * f32::from(settings.sensitivity.clamp(25, 200))
            * 5.
            * (1. - 0.8 * precision)
            * (1. + boost);
        let wheel = elapsed
            * f32::from(settings.scroll.clamp(25, 200))
            * 0.12
            * if settings.invert { -1. } else { 1. };
        let motion = Motion {
            x: mx * distance + dx,
            y: -my * distance + dy,
            wheel_x: sx * wheel,
            wheel_y: sy * wheel,
            left: buttons & a != 0,
            right: buttons & x != 0,
        };
        let changed = (before ^ buttons) & (a | x) != 0;
        (changed
            || motion.x != 0.
            || motion.y != 0.
            || motion.wheel_x != 0.
            || motion.wheel_y != 0.)
            .then_some(Sample::Move(motion))
    }
}

struct Trial {
    slot: u32,
    token: u32,
    last_activity: Instant,
    pointer: Pointer,
    settings: Settings,
    events: Channel<Sample>,
}

static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);

#[tauri::command]
pub fn start_pointer_trial(
    window: WebviewWindow,
    token: u32,
    settings: Settings,
    events: Channel<Sample>,
) -> Result<(), String> {
    let slot = ACTIVE_PAD.load(Ordering::Acquire);
    if slot >= 4 {
        return Err("Connect a controller to test Mouse Mode.".into());
    }
    let owner = handle(&window);
    let mut trial = TRIAL.lock().unwrap();
    if !focus::accepts_input(owner)
        || token != desktop::GENERATION.load(Ordering::Acquire)
        || trial.is_some()
    {
        return Err("Controller test unavailable. Try again.".into());
    }
    *trial = Some(Trial {
        slot,
        token,
        last_activity: Instant::now(),
        pointer: Pointer::default(),
        settings,
        events,
    });
    Ok(())
}

#[tauri::command]
pub fn stop_pointer_trial(request: u32) {
    let mut slot = TRIAL.lock().unwrap();
    if slot.as_ref().is_some_and(|t| t.events.id() == request) {
        let released = slot.take();
        drop(slot);
        drop(released);
    }
}

// Called on the existing XInput reader. Never hold TRIAL while posting IPC.
pub fn consume(now: Instant, current: Option<(u32, XINPUT_GAMEPAD)>, guide: bool) -> bool {
    let (channel, sample) = {
        let mut slot = TRIAL.lock().unwrap();
        let Some(trial) = slot.as_mut() else {
            return false;
        };
        let sample = match current {
            Some((id, pad))
                if id == trial.slot
                    && desktop::GENERATION.load(Ordering::Acquire) == trial.token
                    && now.saturating_duration_since(trial.last_activity)
                        < Duration::from_secs(90) =>
            {
                if guide {
                    Some(Sample::Back)
                } else {
                    trial.pointer.step(now, pad, trial.settings)
                }
            }
            _ => Some(Sample::Cancelled),
        };
        let Some(sample) = sample else {
            return true;
        };
        trial.last_activity = now;
        let channel = trial.events.clone();
        if !matches!(sample, Sample::Move(_)) {
            slot.take();
        }
        (channel, sample)
    };
    if channel.send(sample).is_err() {
        stop_pointer_trial(channel.id());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    const SETTINGS: Settings = Settings {
        sensitivity: 100,
        acceleration: false,
        deadzone: 20,
        scroll: 100,
        invert: false,
        swap_ab: false,
        swap_xy: false,
    };
    fn press(buttons: u16) -> XINPUT_GAMEPAD {
        XINPUT_GAMEPAD {
            wButtons: buttons,
            ..Default::default()
        }
    }
    fn movement(sample: Option<Sample>) -> Motion {
        let Some(Sample::Move(m)) = sample else {
            panic!("expected pointer activity")
        };
        m
    }

    #[test]
    fn controller_trial_cancels_drags_and_releases_its_channel() {
        use std::sync::mpsc;
        use tauri::ipc::InvokeResponseBody;
        let now = Instant::now();
        let token = desktop::GENERATION.load(Ordering::Acquire);
        let begin = |generation| {
            let (tx, rx) = mpsc::channel();
            let events = Channel::new(move |body| {
                let InvokeResponseBody::Json(json) = body else {
                    panic!("expected a JSON pointer sample")
                };
                tx.send(serde_json::from_str::<serde_json::Value>(&json).unwrap())
                    .unwrap();
                Ok(())
            });
            let id = events.id();
            *TRIAL.lock().unwrap() = Some(Trial {
                slot: 1,
                token: generation,
                last_activity: now,
                pointer: Pointer::default(),
                settings: SETTINGS,
                events,
            });
            (id, rx)
        };
        let neutral = Some((1, press(0)));
        let (old, events) = begin(token);
        assert!(consume(now, neutral, false));
        assert!(consume(now, Some((1, press(XINPUT_GAMEPAD_A))), false));
        let sample = events.try_recv().unwrap();
        assert_eq!(sample["kind"], "move");
        assert_eq!(sample["left"], true);
        assert_eq!(sample["wheelX"], 0.);
        assert!(consume(now, None, false));
        assert_eq!(events.try_recv().unwrap()["kind"], "cancelled");
        assert!(!consume(now, neutral, false));
        for (generation, pad, elapsed) in [
            (token, Some((2, press(0))), 0),
            (token.wrapping_add(1), neutral, 0),
            (token, neutral, 90),
        ] {
            let (_, events) = begin(generation);
            stop_pointer_trial(old);
            assert!(consume(now + Duration::from_secs(elapsed), pad, false));
            assert_eq!(events.try_recv().unwrap()["kind"], "cancelled");
            assert!(!consume(now, neutral, false));
        }
        let (_, events) = begin(token);
        assert!(consume(now, neutral, true));
        assert_eq!(events.try_recv().unwrap()["kind"], "back");
        assert!(!consume(now, neutral, true));
        let (id, _) = begin(token);
        stop_pointer_trial(id);
        assert!(!consume(now, neutral, false));
    }

    #[test]
    fn neutral_entry_and_release_pairs() {
        let mut p = Pointer::default();
        let t = Instant::now();
        let mut sample = |b| p.step(t, press(b), SETTINGS);
        assert_eq!(sample(XINPUT_GAMEPAD_A), None);
        assert_eq!(sample(0), None);
        for _ in 0..2 {
            assert!(movement(sample(XINPUT_GAMEPAD_A)).left);
            assert_eq!(sample(XINPUT_GAMEPAD_A), None);
            assert!(!movement(sample(0)).left);
        }
        assert!(movement(sample(XINPUT_GAMEPAD_X)).right);
        assert!(!movement(sample(0)).right);
        assert_eq!(sample(XINPUT_GAMEPAD_B), None);
        assert_eq!(sample(0), Some(Sample::Back));
        let swapped = Settings {
            swap_ab: true,
            swap_xy: true,
            ..SETTINGS
        };
        assert!(movement(p.step(t, press(XINPUT_GAMEPAD_B), swapped)).left);
        assert!(!movement(p.step(t, press(0), swapped)).left);
        assert_eq!(p.step(t, press(XINPUT_GAMEPAD_X), swapped), None);
        assert_eq!(p.step(t, press(0), swapped), Some(Sample::Keyboard));
    }

    #[test]
    fn coordinates_drag_scrolling_and_trigger_speeds() {
        let t = Instant::now();
        let step = |left, right, invert| {
            let mut p = Pointer::default();
            let options = Settings { invert, ..SETTINGS };
            p.step(t, press(0), options);
            let g = XINPUT_GAMEPAD {
                sThumbLX: i16::MAX,
                sThumbRX: i16::MIN,
                sThumbRY: i16::MAX,
                bLeftTrigger: left,
                bRightTrigger: right,
                ..press(XINPUT_GAMEPAD_A)
            };
            movement(p.step(t + Duration::from_millis(20), g, options))
        };
        let normal = step(0, 0, false);
        assert!(normal.left && normal.x == 10. && normal.wheel_x < 0. && normal.wheel_y > 0.);
        assert!(step(255, 0, false).x < normal.x / 4.);
        assert_eq!(step(0, 255, true).x, 2. * normal.x);
        assert_eq!(step(0, 0, true).wheel_y, -normal.wheel_y);
        assert_eq!(stick(1000, -1000, 20, false), (0., 0.));
        assert!(stick(16000, 0, 20, true).0 < stick(16000, 0, 20, false).0);
        let (x, y) = stick(i16::MIN, i16::MAX, 20, true);
        assert!(x.hypot(y) <= 1.00001);
    }

    #[test]
    fn dpad_nudges_wait_before_repeating() {
        let mut p = Pointer::default();
        let t = Instant::now();
        p.step(t, press(0), SETTINGS);
        let right = press(XINPUT_GAMEPAD_DPAD_RIGHT);
        assert_eq!(movement(p.step(t, right, SETTINGS)).x, 1.);
        assert!(p
            .step(t + Duration::from_millis(279), right, SETTINGS)
            .is_none());
        assert_eq!(
            movement(p.step(t + Duration::from_millis(280), right, SETTINGS)).x,
            1.
        );
    }
}
