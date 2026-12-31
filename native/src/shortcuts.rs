//! Dispatch only known application actions. Always release successfully sent keys.
use super::*;
pub(super) enum SessionShortcut {
    Steam(steam::Shortcut),
    GameBar,
}

impl SessionShortcut {
    // Run on a worker after release and hide. Never retry a toggle.
    pub(super) fn deliver(
        self,
        id: Identity,
        token: u32,
        handoff: focus::Handoff,
    ) -> Result<(), String> {
        let active = || {
            desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
                && id.current()
                && unsafe { GetForegroundWindow() as usize == id.handle() }
        };
        for _ in 0..30 {
            if active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !active() {
            return Err("Session window did not receive focus.".into());
        }
        let ready = || handoff.still_released() && active();
        match self {
            Self::Steam(binding) => steam::request(id, binding, ready),
            Self::GameBar => send(&[VK_LWIN, VK_G], ready),
        }
    }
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
