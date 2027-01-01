//! One narrowly scoped action when a higher-integrity game keeps foreground.
//! Never route navigation, shortcuts or ordinary buttons into a background panel.
use super::*;
use game_session_overlay::targets;

const HOLD: Duration = Duration::from_secs(1);
const LIMIT: Duration = Duration::from_secs(4);
const TIMEOUT: Duration = Duration::from_secs(15);
const GUIDE: u16 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Rendering,
    Neutral,
    Ready,
    Holding(Instant),
    Release(Instant),
    Confirmed,
    Cancelled,
}

impl Gesture {
    fn sample(self, now: Instant, pad: Option<XINPUT_GAMEPAD>) -> Self {
        use Gesture::*;
        let Some(mut pad) = pad else { return Cancelled };
        let held = pad.wButtons & GUIDE != 0;
        pad.wButtons &= !GUIDE;
        let quiet = handoff::neutral(pad);
        match self {
            Rendering | Confirmed | Cancelled => self,
            Neutral if !held && quiet => Ready,
            Neutral => Neutral,
            Ready if !held => Ready,
            Ready if quiet => Holding(now),
            Ready => Cancelled,
            Holding(start) | Release(start) => {
                let elapsed = now.saturating_duration_since(start);
                if !quiet || elapsed > LIMIT {
                    Cancelled
                } else if !held {
                    // A long gap in observation cannot substitute for seeing the
                    // button still held at the threshold.
                    if matches!(self, Release(_)) {
                        Confirmed
                    } else {
                        Cancelled
                    }
                } else if elapsed >= HOLD {
                    Release(start)
                } else {
                    self
                }
            }
        }
    }
}

struct Prompt {
    token: u32,
    slot: u32,
    target: String,
    gesture: Gesture,
}

static PROMPT: Mutex<Option<Prompt>> = Mutex::new(None);

// The UI acknowledges a painted instruction. It cannot synthesize consent.
#[tauri::command]
pub fn guide_prompt_visible(token: u32, id: String) {
    if let Some(p) = PROMPT.lock().unwrap().as_mut() {
        p.visible(token, &id);
    }
}

// Called on the existing controller thread, without a second XInput reader.
// Consume the release here so it cannot also toggle the overlay.
pub fn sample(now: Instant, pads: &[Option<XINPUT_GAMEPAD>; 4]) -> bool {
    let mut prompt = PROMPT.lock().unwrap();
    let Some(p) = prompt.as_mut() else {
        return false;
    };
    if p.token != desktop::GENERATION.load(Ordering::Acquire) || closing() {
        return false;
    }
    p.sample(now, pads)
}

impl Prompt {
    fn visible(&mut self, token: u32, id: &str) {
        if self.token == token && self.target == id && self.gesture == Gesture::Rendering {
            self.gesture = Gesture::Neutral;
            log("guide recovery instructions visible");
        }
    }

    fn sample(&mut self, now: Instant, pads: &[Option<XINPUT_GAMEPAD>; 4]) -> bool {
        if pads
            .iter()
            .enumerate()
            .any(|(i, pad)| i != self.slot as usize && pad.is_some_and(|x| x.wButtons & GUIDE != 0))
        {
            self.gesture = Gesture::Cancelled;
        }
        self.gesture = self.gesture.sample(now, pads[self.slot as usize]);
        matches!(self.gesture, Gesture::Confirmed | Gesture::Cancelled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuideOwner {
    Game,
    Panel,
}

fn guide_owner(game_foreground: bool, panel_focused: bool, web_focus: bool) -> Option<GuideOwner> {
    match (game_foreground, panel_focused, web_focus) {
        (true, false, _) => Some(GuideOwner::Game),
        (false, true, false) => Some(GuideOwner::Panel),
        _ => None,
    }
}

fn elevated_target(target: Identity) -> bool {
    observe(target.handle()).is_some_and(|t| {
        t.identity == target && t.elevated == Some(true) && !t.minimized && elevation::game(&t)
    })
}

#[test]
fn recovery_requires_the_game_or_a_focused_panel_with_no_web_focus() {
    assert_eq!(guide_owner(true, false, true), Some(GuideOwner::Game));
    assert_eq!(guide_owner(false, true, false), Some(GuideOwner::Panel));
    assert_eq!(guide_owner(false, true, true), None);
    assert_eq!(guide_owner(false, false, false), None);
    assert_eq!(guide_owner(true, true, false), None);
}

// Runs on the focus worker only, before navigation has ever been enabled.
// Keep the same input owner throughout the gesture. Only the opening pad
// may request a normal UAC prompt, and only for this executable.
pub(super) fn offer(
    window: &WebviewWindow,
    token: u32,
    pad: OpeningPad,
    target: Identity,
    web_focus: bool,
) -> bool {
    let panel = handle(window);
    let Some(owner) = guide_owner(
        unsafe { GetForegroundWindow() as usize == target.handle() },
        focused(panel),
        web_focus,
    ) else {
        return false;
    };
    let owns_focus = || match owner {
        GuideOwner::Game => unsafe { GetForegroundWindow() as usize == target.handle() },
        GuideOwner::Panel => focused(panel),
    };
    let current = || {
        desktop::GENERATION.load(Ordering::Acquire) == token
            && !closing()
            && unsafe { IsWindowVisible(panel) != 0 }
    };
    if flag("--demo")
        || CONTROLS.lock().unwrap().key != ActivationKey::Guide
        || !elevated_target(target)
        || targets::own_elevation() != Some(false)
        || switching_windows()
    {
        return false;
    }
    let OpeningPad {
        slot,
        connection: handoff,
    } = pad;
    if !handoff.current() {
        return false;
    }
    {
        let mut prompt = PROMPT.lock().unwrap();
        if !current() {
            return true;
        }
        *prompt = Some(Prompt {
            token,
            slot,
            target: target.key(),
            gesture: Gesture::Rendering,
        });
    }
    let render = |phase: &str| {
        // Identity keys contain only hex digits and hyphens.
        window
            .eval(format!(
                "window.nativeGuidePrompt({token},'{}','{phase}')",
                target.key()
            ))
            .is_ok()
    };
    log(match owner {
        GuideOwner::Game => "guide recovery offered: elevated foreground retained input",
        GuideOwner::Panel => "guide recovery offered: panel content missing focus",
    });
    let start = Instant::now();
    let mut last = Gesture::Rendering;
    let mut confirmed = false;
    let mut gained_focus = false;
    if render("offer") {
        while current() && start.elapsed() < TIMEOUT && handoff.current() {
            if owner == GuideOwner::Game && unsafe { GetForegroundWindow() == panel } {
                gained_focus = true;
                break;
            }
            if !owns_focus() || switching_windows() {
                break;
            }
            let gesture = {
                let prompt = PROMPT.lock().unwrap();
                let Some(p) = prompt.as_ref().filter(|p| p.token == token) else {
                    return true;
                };
                p.gesture
            };
            if gesture == Gesture::Rendering && start.elapsed() > Duration::from_secs(2) {
                log("guide recovery instructions not acknowledged");
                break;
            }
            if gesture != last {
                last = gesture;
                match gesture {
                    Gesture::Holding(_) if !render("holding") => break,
                    Gesture::Release(_) if !render("release") => break,
                    Gesture::Confirmed => {
                        confirmed = true;
                        break;
                    }
                    Gesture::Cancelled => break,
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }
    {
        let mut prompt = PROMPT.lock().unwrap();
        if prompt.as_ref().is_some_and(|p| p.token == token) {
            *prompt = None;
        }
    }
    if !current() {
        return true;
    }
    if gained_focus {
        log("guide recovery returned to normal focus checks");
        return false;
    }
    if confirmed
        && handoff.current()
        && owns_focus()
        && elevated_target(target)
        && !switching_windows()
    {
        log("guide recovery confirmed on release");
        render("starting");
        if restart::from_guide(window.clone(), token, target, owner, handoff).is_ok() {
            return true;
        }
        log("guide recovery restart declined or unavailable");
        if current() && render("cancelled") {
            std::thread::sleep(Duration::from_millis(1600));
        }
    } else {
        log(if start.elapsed() >= TIMEOUT {
            "guide recovery timed out"
        } else {
            "guide recovery cancelled"
        });
    }
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        if desktop::GENERATION.load(Ordering::Acquire) == token && !closing() {
            super::dismiss(w, "guide recovery");
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::Gesture::*;
    use super::*;
    fn pad(held: bool) -> Option<XINPUT_GAMEPAD> {
        Some(XINPUT_GAMEPAD {
            wButtons: if held { GUIDE } else { 0 },
            ..Default::default()
        })
    }

    #[test]
    fn rendering_is_tied_to_the_opening_game_and_guide_slot() {
        let t = Instant::now();
        let mut prompt = Prompt {
            token: 12,
            slot: 1,
            target: "game".into(),
            gesture: Rendering,
        };
        let both = |first, second| [pad(first), pad(second), None, None];
        prompt.visible(11, "game");
        prompt.visible(12, "other");
        prompt.sample(t, &both(false, false));
        assert_eq!(prompt.gesture, Rendering);
        prompt.visible(12, "game");
        prompt.sample(t, &both(false, false));
        prompt.sample(t, &both(false, true));
        prompt.visible(12, "game");
        assert_eq!(prompt.gesture, Holding(t));
        assert!(prompt.sample(t + HOLD, &both(true, true)));
        assert_eq!(prompt.gesture, Cancelled);
        assert!(prompt.sample(t + HOLD, &both(false, false)));
        assert_eq!(prompt.gesture, Cancelled);
    }

    #[test]
    fn only_a_fresh_guide_hold_and_release_after_render_can_confirm() {
        let t = Instant::now();
        assert_eq!(Rendering.sample(t, pad(true)), Rendering);
        assert_eq!(Neutral.sample(t, pad(true)), Neutral);
        let ready = Neutral.sample(t, pad(false));
        assert_eq!(ready, Ready);
        let start = ready.sample(t, pad(true));
        assert_eq!(
            start.sample(t + Duration::from_millis(999), pad(true)),
            Holding(t)
        );
        let release = start.sample(t + HOLD, pad(true));
        assert_eq!(release, Release(t));
        assert_eq!(release.sample(t + HOLD, pad(false)), Confirmed);
        assert_eq!(start.sample(t + HOLD, pad(false)), Cancelled);
        assert_eq!(
            start.sample(t + Duration::from_millis(100), pad(false)),
            Cancelled
        );
        assert_eq!(release.sample(t + LIMIT + HOLD, pad(false)), Cancelled);
    }

    #[test]
    fn loss_and_competing_buttons_cancel_consent() {
        let t = Instant::now();
        let button = Some(XINPUT_GAMEPAD {
            wButtons: GUIDE | XINPUT_GAMEPAD_A,
            ..Default::default()
        });
        assert_eq!(Ready.sample(t, button), Cancelled);
        for stage in [Holding(t), Release(t)] {
            assert_eq!(stage.sample(t + HOLD, None), Cancelled);
            assert_eq!(stage.sample(t + HOLD, button), Cancelled);
            assert_eq!(
                stage.sample(t + HOLD, None).sample(t + HOLD, pad(false)),
                Cancelled
            );
        }
        assert_eq!(
            Ready.sample(
                t,
                Some(XINPUT_GAMEPAD {
                    wButtons: XINPUT_GAMEPAD_A,
                    ..Default::default()
                })
            ),
            Ready
        );
    }
}
