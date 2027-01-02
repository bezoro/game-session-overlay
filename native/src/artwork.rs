use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs, io::Read, path::Path};
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

fn install_matches(contents: &str, name: &str) -> bool {
    contents.lines().any(|line| {
        let mut parts = line.split('"');
        parts.next();
        parts
            .next()
            .is_some_and(|key| key.eq_ignore_ascii_case("installdir"))
            && parts
                .nth(1)
                .is_some_and(|value| value.eq_ignore_ascii_case(name))
    })
}
fn read_small(path: &Path, limit: u64) -> Option<Vec<u8>> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn steam_banner(exe: &Path) -> Option<String> {
    let game = exe.ancestors().find(|dir| {
        dir.parent()
            .and_then(Path::file_name)
            .is_some_and(|s| s.eq_ignore_ascii_case("common"))
    })?;
    let library = game.parent()?.parent()?;
    if !library.file_name()?.eq_ignore_ascii_case("steamapps") {
        return None;
    }
    let name = game.file_name()?.to_str()?;
    let root: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .ok()?
        .get_value("SteamPath")
        .ok()?;
    let cache = Path::new(&root).join("appcache/librarycache");
    for file in fs::read_dir(library).ok()?.flatten() {
        let path = file.path();
        let Some(id) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("appmanifest_"))
            .and_then(|s| s.strip_suffix(".acf"))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let Some(bytes) = read_small(&path, 512 * 1024) else {
            continue;
        };
        if !install_matches(&String::from_utf8_lossy(&bytes), name) {
            continue;
        }
        let base = cache.join(id.to_string());
        let mut dirs = vec![base.clone()];
        if let Ok(entries) = fs::read_dir(&base) {
            dirs.extend(
                entries
                    .flatten()
                    .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|d| d.path()),
            );
        }
        for asset in ["library_hero.jpg", "library_header.jpg", "header.jpg"] {
            for dir in &dirs {
                if let Some(bytes) = read_small(&dir.join(asset), 4 * 1024 * 1024)
                    .filter(|b| b.starts_with(&[255, 216, 255]))
                {
                    return Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)));
                }
            }
        }
        break;
    }
    None
}

fn app_icon(exe: &str) -> Option<String> {
    if exe.starts_with(r"\\") {
        return None;
    }
    let wide: Vec<_> = exe.encode_utf16().chain([0]).collect();
    let mut icon = null_mut();
    unsafe {
        if ExtractIconExW(wide.as_ptr(), 0, &mut icon, null_mut(), 1) != 1 || icon.is_null() {
            return None;
        }
        let pixels = captures::render_rgb(32, 32, |_, dc| {
            let brush = CreateSolidBrush(0x00242325);
            if brush.is_null() {
                return false;
            }
            let filled = FillRect(
                dc,
                &windows_sys::Win32::Foundation::RECT {
                    left: 0,
                    top: 0,
                    right: 32,
                    bottom: 32,
                },
                brush,
            );
            DeleteObject(brush);
            filled != 0 && DrawIconEx(dc, 0, 0, icon, 32, 32, 0, null_mut(), DI_NORMAL) != 0
        });
        DestroyIcon(icon);
        let mut bytes = Vec::new();
        captures::encode(&mut bytes, 32, 32, &pixels.ok()?).ok()?;
        Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    }
}

#[tauri::command]
pub async fn artwork(id: String, banner: bool) -> Option<String> {
    if flag("--demo") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let handle = usize::from_str_radix(id.split('-').next()?, 16).ok()?;
        let target = observe(handle)?;
        if target.id != id || target.executable.starts_with(r"\\") {
            return None;
        }
        if banner {
            steam_banner(Path::new(&target.executable))
        } else {
            app_icon(&target.executable)
        }
    })
    .await
    .ok()
    .flatten()
}

#[test]
fn matches_install_directory_instead_of_title() {
    let manifest = "\"name\" \"Game\"\n \"installdir\" \"Game Folder\"";
    assert!(install_matches(manifest, "game folder"));
    assert!(!install_matches(manifest, "Game"));
}
#[test]
#[ignore = "Requires a running Steam game with a discoverable window and local artwork"]
fn live_steam_art() {
    let expected = live_steam_game();
    let game = game_session_overlay::targets::discover()
        .unwrap()
        .into_iter()
        .find(|t| t.process.eq_ignore_ascii_case(&expected))
        .expect("The selected Steam game needs a visible window");
    assert!(steam_banner(Path::new(&game.executable)).is_some());
    assert!(app_icon(&game.executable).is_some());
}
