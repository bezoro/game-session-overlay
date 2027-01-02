//! The physical Guide is independent of WebView navigation. The WebView
//! acknowledges a visible indicator but cannot start or complete a hold.
use super::*;
use game_session_overlay::targets;

const GUIDE: u16 = 0x400;
const TAP: Duration = Duration::from_millis(220);
const HOLD: Duration = Duration::from_secs(1);
const OFFER_TIMEOUT: Duration = Duration::from_secs(15);

struct Prompt {
    token: u32,
    slot: u32,
    game: Identity,
    visible: bool,
}
static PROMPT: Mutex<Option<Prompt>> = Mutex::new(None);
static HOLD_TOKEN: AtomicU32 = AtomicU32::new(0);
static PAINTED: AtomicU32 = AtomicU32::new(0);

#[tauri::command]
pub fn guide_prompt_visible(token: u32, id: String) {
    if let Some(p) = PROMPT.lock().unwrap().as_mut() {
        if p.token == token && p.game.key() == id {
            p.visible = true;
        }
    }
}

#[tauri::command]
pub fn guide_hold_visible(token: u32, press: u32) {
    if pending(token) {
        PAINTED.store(press, Ordering::Release);
    }
}

pub fn pending(token: u32) -> bool {
    token != 0 && HOLD_TOKEN.load(Ordering::Acquire) == token
}

fn elevated_target(target: Identity) -> bool {
    observe(target.handle()).is_some_and(|t| {
        t.identity == target && t.elevated == Some(true) && !t.minimized && elevation::game(&t)
    })
}

fn launcher(hwnd: usize) -> Option<Identity> {
    observe(hwnd)
        .filter(|t| !t.minimized && fullscreen_launcher(&t.process, &t.title))
        .map(|t| t.identity)
}

#[derive(Clone, Copy)]
pub(crate) struct GuideOwner {
    pub elevated: bool,
    pub game: Option<Identity>,
    foreground: Option<Identity>,
}

impl GuideOwner {
    fn capture(panel: HWND, token: u32, slot: usize) -> Option<Self> {
        let elevated = targets::own_elevation()?;
        let game = match PROMPT.lock().unwrap().as_ref().filter(|p| p.token == token) {
            Some(p) if p.visible && p.slot as usize == slot => Some(p.game),
            Some(_) => return None,
            None => None,
        };
        let h = unsafe { GetForegroundWindow() };
        let foreground = if h == panel {
            None
        } else if let Some(target) = game {
            Some(target)
        } else {
            Some(launcher(h as usize)?)
        };
        let owner = Self {
            elevated,
            game,
            foreground,
        };
        owner.current(panel).then_some(owner)
    }

    fn owns_foreground(self, panel: HWND) -> bool {
        let expected = self.foreground.map_or(panel as usize, Identity::handle);
        unsafe { GetForegroundWindow() as usize == expected }
    }

    pub(crate) fn current(self, panel: HWND) -> bool {
        self.owns_foreground(panel)
            && !switching_windows()
            && self.game.is_none_or(elevated_target)
            && self
                .foreground
                .is_none_or(|id| Some(id) == self.game || launcher(id.handle()) == Some(id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Show,
    Cancel,
    Confirm,
}

#[derive(Debug)]
struct Gesture {
    down: Instant,
    last: Instant,
    shown: Option<Instant>,
}

impl Gesture {
    fn new(now: Instant) -> Self {
        Self {
            down: now,
            last: now,
            shown: None,
        }
    }

    fn consumes_release(&self, now: Instant) -> bool {
        self.shown.is_some() || now.duration_since(self.down) >= TAP
    }

    fn sample(&mut self, now: Instant, painted: bool) -> Step {
        // A polling interruption cannot be evidence of a continuous press.
        if now.duration_since(self.last) > Duration::from_millis(200) {
            return Step::Cancel;
        }
        self.last = now;
        if let Some(shown) = self.shown {
            if now.duration_since(shown) >= HOLD {
                return if painted { Step::Confirm } else { Step::Cancel };
            }
        } else if now.duration_since(self.down) >= TAP {
            self.shown = Some(now);
            return Step::Show;
        }
        Step::Wait
    }
}

struct Press {
    token: u32,
    slot: usize,
    clock: Gesture,
    connection: Handoff,
    owner: GuideOwner,
}

fn only_guide(pads: &[Option<XINPUT_GAMEPAD>; 4], slot: usize) -> bool {
    pads[slot].is_some_and(|p| p.wButtons == GUIDE)
        && pads.iter().enumerate().all(|(i, state)| {
            state.is_none_or(|mut pad| {
                if i == slot {
                    pad.wButtons &= !GUIDE;
                }
                handoff::neutral(pad)
            })
        })
}

#[derive(Default)]
pub struct AccessHold {
    press: Option<Press>,
    sequence: u32,
}

fn render(window: &WebviewWindow, token: u32, press: u32, elevated: bool, phase: &str) -> bool {
    window
        .eval(format!(
            "window.nativeAccessHold({token},{press},{elevated},'{phase}')"
        ))
        .is_ok()
}

impl AccessHold {
    // Called after Pads::sample. Consume an interrupted or completed hold
    // through neutral. A short tap still belongs to the normal toggle.
    pub fn sample(
        &mut self,
        window: &WebviewWindow,
        panel: HWND,
        now: Instant,
        pads: &mut Pads,
        states: &[Option<XINPUT_GAMEPAD>; 4],
        enabled: bool,
    ) -> bool {
        let token = desktop::GENERATION.load(Ordering::Acquire);
        let enabled = enabled
            && pads.settings.key == ActivationKey::Guide
            && outside::panel_visible()
            && !closing()
            && !restart::busy();
        if self.press.is_none() {
            if !enabled {
                return restart::busy();
            }
            let Some(slot) = pads.slots.iter().position(|s| s.guide.started == Some(now)) else {
                return false;
            };
            if flag("--demo") || !only_guide(states, slot) {
                return false;
            }
            let Some(owner) = GuideOwner::capture(panel, token, slot) else {
                return false;
            };
            self.sequence = self.sequence.wrapping_add(1).max(1);
            self.press = Some(Press {
                token,
                slot,
                clock: Gesture::new(now),
                connection: Handoff::capture(),
                owner,
            });
            PAINTED.store(0, Ordering::Release);
            HOLD_TOKEN.store(token, Ordering::Release);
        }
        let p = self.press.as_mut().unwrap();
        let seq = self.sequence;
        let step = if !enabled
            || token != p.token
            || !only_guide(states, p.slot)
            || !p.connection.current()
            || !p.owner.owns_foreground(panel)
            || switching_windows()
        {
            Step::Cancel
        } else {
            p.clock.sample(now, PAINTED.load(Ordering::Acquire) == seq)
        };
        let show = |phase| render(window, p.token, seq, p.owner.elevated, phase);
        match step {
            Step::Wait => return true,
            Step::Show if show("holding") => return true,
            _ => {}
        }
        let p = self.press.take().unwrap();
        let consume = p.clock.consumes_release(now)
            || token != p.token
            || !p.connection.current()
            || states[p.slot].is_none_or(|pad| pad.wButtons != 0);
        if consume {
            pads.consume_hold();
        }
        if step == Step::Confirm && p.owner.current(panel) {
            let window = window.clone();
            log("Guide access hold completed");
            render(&window, token, seq, p.owner.elevated, "starting");
            std::thread::spawn(move || {
                if restart::from_guide(window.clone(), token, p.owner, p.connection).is_err() {
                    log("Guide access restart cancelled or unavailable");
                    render(&window, token, seq, p.owner.elevated, "cancelled");
                }
                HOLD_TOKEN
                    .compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire)
                    .ok();
            });
        } else {
            HOLD_TOKEN.store(0, Ordering::Release);
            if p.clock.shown.is_some() {
                render(window, p.token, seq, p.owner.elevated, "clear");
            }
        }
        consume
    }
}

// A blocked game keeps its original, slot-bound prompt. Normal navigation
// stays off. The same physical hold drives both this and the top banner.
pub(super) fn offer(
    window: &WebviewWindow,
    token: u32,
    pad: OpeningPad,
    target: Identity,
    web_focus: bool,
) -> bool {
    let panel = handle(window);
    let foreground = unsafe { GetForegroundWindow() };
    if flag("--demo")
        || CONTROLS.lock().unwrap().key != ActivationKey::Guide
        || !elevated_target(target)
        || targets::own_elevation() != Some(false)
        || switching_windows()
        || !pad.connection.current()
        || !(foreground as usize == target.handle() || (focused(panel) && !web_focus))
    {
        return false;
    }
    let current = || desktop::GENERATION.load(Ordering::Acquire) == token && !closing();
    {
        let mut prompt = PROMPT.lock().unwrap();
        if !current() {
            return true;
        }
        *prompt = Some(Prompt {
            token,
            slot: pad.slot,
            game: target,
            visible: false,
        });
    }
    let started = Instant::now();
    let mut gained = false;
    if window
        .eval(format!(
            "window.nativeGuidePrompt({token},'{}','offer')",
            target.key()
        ))
        .is_ok()
    {
        while current() && pad.connection.current() {
            if !pending(token) {
                if started.elapsed() >= OFFER_TIMEOUT || switching_windows() {
                    break;
                }
                let active = unsafe { GetForegroundWindow() };
                if active != foreground || (active == panel && document_focused(token)) {
                    gained = active == panel;
                    break;
                }
                if started.elapsed() >= Duration::from_secs(2)
                    && !PROMPT
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|p| p.token == token && p.visible)
                {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    {
        let mut prompt = PROMPT.lock().unwrap();
        if prompt.as_ref().is_some_and(|p| p.token == token) {
            *prompt = None;
        }
    }
    if gained {
        return false;
    }
    if current() {
        let panel = window.clone();
        let _ = window.run_on_main_thread(move || {
            if desktop::GENERATION.load(Ordering::Acquire) == token && !closing() {
                super::dismiss(panel, "guide recovery");
            }
        });
    }
    true
}

// When Steam/Playnite owns input, keep only the physical Guide available.
// No ordinary action is forwarded to a background panel.
pub(super) fn launcher_offer(window: &WebviewWindow, token: u32) -> bool {
    if flag("--demo") || CONTROLS.lock().unwrap().key != ActivationKey::Guide || switching_windows()
    {
        return false;
    }
    let h = unsafe { GetForegroundWindow() } as usize;
    let Some(id) = launcher(h) else { return false };
    let Some(elevated) = targets::own_elevation() else {
        return false;
    };
    let start = Instant::now();
    if !render(window, token, 0, elevated, "offer") {
        return false;
    }
    log("Guide access available while launcher retains focus");
    while desktop::GENERATION.load(Ordering::Acquire) == token && !closing() {
        if !pending(token)
            && (start.elapsed() >= OFFER_TIMEOUT
                || switching_windows()
                || unsafe { GetForegroundWindow() as usize != h }
                || !id.current())
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    render(window, token, 0, elevated, "clear");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_at_threshold_requires_a_painted_continuous_hold() {
        for painted in [true, false] {
            let t = Instant::now();
            let mut g = Gesture::new(t);
            for ms in (0..=1200).step_by(10) {
                let expected = if ms == 220 { Step::Show } else { Step::Wait };
                assert_eq!(g.sample(t + Duration::from_millis(ms), painted), expected);
            }
            assert_eq!(
                g.sample(t + TAP + HOLD, painted),
                if painted { Step::Confirm } else { Step::Cancel }
            );
        }
        let t = Instant::now();
        assert_eq!(Gesture::new(t).sample(t + HOLD, true), Step::Cancel);
    }
    #[test]
    fn short_taps_toggle_but_releasing_during_progress_only_cancels() {
        let t = Instant::now();
        let mut clock = Gesture::new(t);
        assert!(!clock.consumes_release(t + Duration::from_millis(150)));
        assert!(clock.consumes_release(t + TAP));
        assert_eq!(
            clock.sample(t + Duration::from_millis(180), false),
            Step::Wait
        );
        assert_eq!(clock.sample(t + TAP, false), Step::Show);
        assert!(clock.consumes_release(t + Duration::from_millis(350)));
    }

    #[test]
    fn require_same_slot_without_competing_input() {
        let mut pads = [None; 4];
        let pad = |buttons| {
            Some(XINPUT_GAMEPAD {
                wButtons: buttons,
                ..Default::default()
            })
        };
        pads[1] = pad(GUIDE);
        assert!(only_guide(&pads, 1));
        assert!(!only_guide(&pads, 0));
        for other in [GUIDE, XINPUT_GAMEPAD_A] {
            pads[2] = pad(other);
            assert!(!only_guide(&pads, 1));
        }
        pads[2] = None;
        for state in [None, pad(0), pad(GUIDE | XINPUT_GAMEPAD_A)] {
            pads[1] = state;
            assert!(!only_guide(&pads, 1));
        }
    }
}
