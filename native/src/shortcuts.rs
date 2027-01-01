//! Dispatch only known application actions. Always release successfully sent keys.
use super::*;
pub(super) enum SessionShortcut {
    Steam(steam::Shortcut),
    GameBar,
}

// A foreground window can still be restoring its input queue and renderer.
// Steam exposes no ready signal here. Use the interval validated with a
// resuming game, cancel on interruption, and never repeat a toggle.
const STEAM_SETTLE: Duration = Duration::from_secs(1);
const FOCUS_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Default)]
struct ShortcutFocus {
    since: Option<Duration>,
}

impl ShortcutFocus {
    fn ready(
        &mut self,
        elapsed: Duration,
        focused: bool,
        settle: Duration,
    ) -> Result<bool, &'static str> {
        if elapsed > FOCUS_TIMEOUT + settle || (self.since.is_none() && elapsed > FOCUS_TIMEOUT) {
            return Err("Shortcut focus timed out.");
        }
        if !focused {
            return if self.since.is_some() {
                Err("Shortcut target lost keyboard focus.")
            } else {
                Ok(false)
            };
        }
        Ok(elapsed.saturating_sub(*self.since.get_or_insert(elapsed)) >= settle)
    }
}

impl SessionShortcut {
    // Called once on a worker after controller release and panel hide.
    pub(super) fn deliver(
        self,
        id: Identity,
        token: u32,
        handoff: focus::Handoff,
    ) -> Result<(), String> {
        let target = id.handle() as *mut _;
        let steam = matches!(self, Self::Steam(_));
        let settle = if steam { STEAM_SETTLE } else { Duration::ZERO };
        let focused = || {
            if steam {
                focus::focused(target)
            } else {
                unsafe { GetForegroundWindow() == target }
            }
        };
        let current = || {
            desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
                && handoff.still_released()
        };
        let start = Instant::now();
        let mut wait = ShortcutFocus::default();
        loop {
            if !current() {
                return Err("Shortcut cancelled: session or controller input changed.".into());
            }
            let foreground = unsafe { GetForegroundWindow() };
            if foreground != target
                && !foreground.is_null()
                && pid(foreground) != std::process::id()
            {
                return Err("Shortcut cancelled: another window took focus.".into());
            }
            if wait.ready(start.elapsed(), focused(), settle)? {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let active = || current() && id.current() && focused();
        match self {
            Self::Steam(binding) => steam::request(id, binding, active),
            Self::GameBar => send(&[VK_LWIN, VK_G], active),
        }
    }
}

#[test]
fn steam_waits_from_keyboard_focus_not_panel_hide() {
    let mut wait = ShortcutFocus::default();
    let mut sample = |ms, focused| wait.ready(Duration::from_millis(ms), focused, STEAM_SETTLE);
    assert_eq!(sample(0, false), Ok(false));
    assert_eq!(sample(200, true), Ok(false));
    assert_eq!(sample(1199, true), Ok(false));
    assert_eq!(sample(1200, true), Ok(true));
}

#[test]
fn shortcut_cancels_on_focus_loss_or_timeout() {
    let mut wait = ShortcutFocus::default();
    assert_eq!(wait.ready(Duration::ZERO, true, STEAM_SETTLE), Ok(false));
    assert!(wait.ready(STEAM_SETTLE, false, STEAM_SETTLE).is_err());
    let late = FOCUS_TIMEOUT + Duration::from_millis(1);
    assert!(ShortcutFocus::default()
        .ready(late, true, STEAM_SETTLE)
        .is_err());
    assert!(wait.ready(late + STEAM_SETTLE, true, STEAM_SETTLE).is_err());
}

#[test]
fn game_bar_needs_no_settling_interval() {
    let mut wait = ShortcutFocus::default();
    assert_eq!(wait.ready(Duration::ZERO, false, Duration::ZERO), Ok(false));
    assert_eq!(wait.ready(FOCUS_TIMEOUT, true, Duration::ZERO), Ok(true));
}

fn key(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

pub(super) fn send(keys: &[u16], active: impl Fn() -> bool) -> Result<(), String> {
    unsafe {
        let down: Vec<_> = keys.iter().map(|vk| key(*vk, 0)).collect();
        let up: Vec<_> = keys
            .iter()
            .rev()
            .map(|vk| key(*vk, KEYEVENTF_KEYUP))
            .collect();
        let count = down.len() as u32;
        let size = size_of::<INPUT>() as i32;
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .chain(keys.iter())
            .any(|v| GetAsyncKeyState(*v as i32) < 0)
            || !active()
        {
            return Err("Shortcut cancelled.".into());
        }
        let sent = SendInput(count, down.as_ptr(), size);
        if sent == count {
            std::thread::sleep(Duration::from_millis(65));
        }
        if sent > 0 {
            let release = &up[up.len() - sent as usize..];
            if SendInput(sent, release.as_ptr(), size) != sent {
                return Err("Shortcut release failed.".into());
            }
        }
        if sent != count {
            return Err("Shortcut unavailable.".into());
        }
    }
    Ok(())
}

// Keep text out of the clipboard and logs. Never submit a form or send control keys.
fn text_events(text: &str) -> Result<Vec<INPUT>, String> {
    if text.is_empty() || text.chars().any(char::is_control) || text.encode_utf16().count() > 256 {
        return Err("Enter 1–256 printable characters.".into());
    }
    Ok(text
        .encode_utf16()
        .flat_map(|unit| {
            [0, KEYEVENTF_KEYUP].map(|flags| {
                let mut event = key(0, flags | KEYEVENTF_UNICODE);
                event.Anonymous.ki.wScan = unit;
                event
            })
        })
        .collect())
}
pub struct Composition {
    target: Identity,
    events: Vec<INPUT>,
}
impl Composition {
    pub fn prepare(id: &str, text: &str) -> Result<Self, String> {
        let target = PREV
            .lock()
            .unwrap()
            .filter(|t| t.key() == id && t.current())
            .ok_or("Previous window unavailable.")?;
        Ok(Self {
            target,
            events: text_events(text)?,
        })
    }
    pub fn deliver(self, token: u32, handoff: focus::Handoff) {
        let current = || {
            desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
                && self.target.current()
        };
        for _ in 0..30 {
            if !current() {
                return;
            }
            if unsafe { GetForegroundWindow() as usize } == self.target.handle() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe {
            if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                .any(|v| GetAsyncKeyState(*v as i32) < 0)
                || !handoff.still_released()
                || !current()
                || GetForegroundWindow() as usize != self.target.handle()
            {
                log("Typing cancelled");
                return;
            }
            let count = self.events.len() as u32;
            let size = size_of::<INPUT>() as i32;
            let sent = SendInput(count, self.events.as_ptr(), size);
            if sent != count {
                if sent % 2 == 1 {
                    SendInput(1, &self.events[sent as usize], size);
                }
                log("Typing incomplete");
            }
        }
    }
}

#[test]
fn composition_only_emits_balanced_unicode_pairs() {
    for invalid in ["", "a\nb", "\t", &"x".repeat(257)] {
        assert!(text_events(invalid).is_err());
    }
    let events = text_events("ç🎮").unwrap();
    assert_eq!(events.len(), 6);
    for (pair, unit) in events.as_chunks::<2>().0.iter().zip("ç🎮".encode_utf16()) {
        unsafe {
            assert_eq!(pair[0].Anonymous.ki.wScan, unit);
            assert_eq!(pair[1].Anonymous.ki.wScan, unit);
            assert_eq!(pair[0].Anonymous.ki.dwFlags, KEYEVENTF_UNICODE);
            assert_eq!(
                pair[1].Anonymous.ki.dwFlags,
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
            );
        }
    }
}
