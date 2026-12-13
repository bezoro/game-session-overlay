//! Dispatch only known application actions. Always release successfully sent keys.
use super::*;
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
