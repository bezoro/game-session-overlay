use super::*;
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::*,
};

pub fn loaded(id: Identity) -> bool {
    unsafe {
        let snapshot =
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, id.process_id());
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Module32FirstW(snapshot, &mut entry);
        let mut found = false;
        while next != 0 {
            let len = entry
                .szModule
                .iter()
                .position(|&v| v == 0)
                .unwrap_or(entry.szModule.len());
            if len == "gameoverlayrenderer.dll".len() || len == "gameoverlayrenderer64.dll".len() {
                let name = String::from_utf16_lossy(&entry.szModule[..len]);
                if name.eq_ignore_ascii_case("gameoverlayrenderer.dll")
                    || name.eq_ignore_ascii_case("gameoverlayrenderer64.dll")
                {
                    found = true;
                    break;
                }
            }
            next = Module32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found && id.current()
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

// Only the explicit Steam action sends the verified Steam shortcut. Do not
// retry it: a second toggle could close the Steam overlay.
pub fn request(id: Identity, token: u32, binding: Shortcut) -> Result<(), String> {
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
    if !active() || !loaded(id) {
        return Err("Steam game did not receive focus.".into());
    }
    unsafe {
        if shortcut()? != binding {
            return Err("Steam shortcut changed.".into());
        }
        let down: Vec<_> = binding.0.iter().map(|vk| key(*vk, 0)).collect();
        let up: Vec<_> = binding
            .0
            .iter()
            .rev()
            .map(|vk| key(*vk, KEYEVENTF_KEYUP))
            .collect();
        let count = down.len() as u32;
        let size = size_of::<INPUT>() as i32;
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .chain(binding.0.iter())
            .any(|v| GetAsyncKeyState(*v as i32) < 0)
            || !active()
        {
            return Err("Steam shortcut cancelled.".into());
        }
        let sent = SendInput(count, down.as_ptr(), size);
        if sent == count {
            std::thread::sleep(Duration::from_millis(65));
        }
        if sent > 0 {
            let release = &up[up.len() - sent as usize..];
            if SendInput(sent, release.as_ptr(), size) != sent {
                return Err("Steam shortcut release failed.".into());
            }
        }
        if sent != count {
            return Err("Steam shortcut unavailable.".into());
        }
    }
    log("Steam shortcut sent");
    Ok(())
}

#[test]
#[ignore = "Requires a running Steam game with the Steam renderer loaded"]
fn detects_running_game() {
    assert!(game_session_overlay::targets::discover()
        .unwrap()
        .iter()
        .any(|t| t.process.eq_ignore_ascii_case("MonsterHunterWilds.exe") && loaded(t.identity)));
}
use std::io::{BufRead, BufReader, Read};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

#[derive(Debug, PartialEq)]
pub struct Shortcut(Vec<u16>);

// Steam writes quoted, line-oriented KeyValues. Restrict reads to the
// active account's system section. An unfamiliar format fails closed.
fn binding(reader: impl BufRead) -> Option<Shortcut> {
    let mut depth = 0usize;
    let mut section = String::new();
    let mut system = false;
    for line in reader.lines() {
        let line = line.ok()?;
        match line.trim().trim_start_matches('\u{feff}') {
            "{" => {
                if depth == 0 && !section.eq_ignore_ascii_case("UserLocalConfigStore") {
                    return None;
                }
                if depth == 1 {
                    system = section.eq_ignore_ascii_case("system");
                }
                depth += 1;
                section.clear();
            }
            "}" => {
                depth = depth.checked_sub(1)?;
                if depth < 2 {
                    system = false;
                }
            }
            text => {
                let mut fields = text.split('"');
                if fields.next()?.trim() != "" {
                    continue;
                }
                let Some(key) = fields.next() else { continue };
                if depth == 2 && system && key.eq_ignore_ascii_case("InGameOverlayShortcutKey") {
                    if !fields.next()?.trim().is_empty() {
                        return None;
                    }
                    return parse_binding(fields.next()?);
                }
                if depth < 2 {
                    section = key.to_owned();
                }
            }
        }
    }
    None
}

fn parse_binding(value: &str) -> Option<Shortcut> {
    let mut keys = Vec::new();
    let upper = value.to_ascii_uppercase();
    let mut parts = upper.split_ascii_whitespace().peekable();
    while let Some(part) = parts.next() {
        let vk = match part {
            "SHIFT" => VK_LSHIFT,
            "CTRL" | "CONTROL" => VK_LCONTROL,
            "ALT" => VK_LMENU,
            _ => {
                if parts.peek().is_some() {
                    return None;
                }
                let code = part.strip_prefix("KEY_")?;
                let key = match code {
                    "TAB" => VK_TAB,
                    "SPACE" => VK_SPACE,
                    "BACKQUOTE" => VK_OEM_3,
                    "INSERT" => VK_INSERT,
                    "HOME" => VK_HOME,
                    "END" => VK_END,
                    _ if code.len() == 1 && code.as_bytes()[0].is_ascii_alphanumeric() => {
                        code.as_bytes()[0] as u16
                    }
                    _ => {
                        VK_F1
                            + code
                                .strip_prefix('F')?
                                .parse::<u16>()
                                .ok()?
                                .checked_sub(1)
                                .filter(|n| *n < 12)?
                    }
                };
                if keys.contains(&VK_LMENU) && matches!(key, VK_TAB | VK_F4 | VK_SPACE) {
                    return None;
                }
                keys.push(key);
                return Some(Shortcut(keys));
            }
        };
        if keys.contains(&vk) {
            return None;
        }
        keys.push(vk);
    }
    None
}

fn read_binding() -> Option<Shortcut> {
    let steam = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .ok()?;
    let root: String = steam.get_value("SteamPath").ok()?;
    let account: u32 = steam
        .open_subkey("ActiveProcess")
        .ok()?
        .get_value("ActiveUser")
        .ok()?;
    if account == 0 {
        return None;
    }
    let file = std::path::Path::new(&root)
        .join("userdata")
        .join(account.to_string())
        .join("config")
        .join("localconfig.vdf");
    binding(BufReader::new(
        std::fs::File::open(file).ok()?.take(16 * 1024 * 1024),
    ))
}
pub fn shortcut() -> Result<Shortcut, String> {
    read_binding().ok_or_else(|| {
        "Cannot read a supported Steam overlay shortcut. Check Steam settings.".into()
    })
}

#[test]
fn follows_steam_settings() {
    for (value, expected) in [
        ("Shift\tKEY_TAB", vec![VK_LSHIFT, VK_TAB]),
        ("Ctrl KEY_F8", vec![VK_LCONTROL, VK_F8]),
        ("KEY_F10", vec![VK_F10]),
        ("Ctrl Shift KEY_O", vec![VK_LCONTROL, VK_LSHIFT, 79]),
    ] {
        let doc=format!("\"UserLocalConfigStore\"\n{{\n\"system\"\n{{\n\"InGameOverlayShortcutKey\" \"{value}\"\n}}\n}}");
        assert_eq!(binding(doc.as_bytes()), Some(Shortcut(expected)));
    }
    for invalid in [
        "",
        "NONE",
        "Alt KEY_F4",
        "Alt KEY_TAB",
        "KEY_TAB KEY_A",
        "Shift",
        "KEY_F15",
        "Ctrl Ctrl KEY_K",
    ] {
        assert_eq!(parse_binding(invalid), None);
    }
}
#[test]
#[ignore = "Requires an active Steam account with a supported binding"]
fn installed_binding() {
    assert!(shortcut().is_ok())
}
