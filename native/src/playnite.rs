//! Controller-driven folder selection for the interactive Playnite shortcut.
//! Only the fixed Fullscreen executable in a local installation can be launched.
use crate::{
    desktop,
    documents::{file_stamp, pin_folder},
    handle,
};
use game_session_overlay::targets;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use tauri::WebviewWindow;
use windows_sys::Win32::Storage::FileSystem::*;

const EXE: &str = "Playnite.FullscreenApp.exe";
const UNAVAILABLE: &str =
    "Playnite changed or is unavailable. Choose its location in Quick access.";
const STANDARD: &str = "Use Playnite from a standard session.";
const LOCAL: &str = "Choose a local folder without shortcuts.";

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Installation {
    folder: String,
    stamp: String,
}

#[derive(Serialize)]
pub struct Listing {
    folders: Vec<String>,
    installation: Option<Installation>,
    truncated: bool,
}

fn local_drive(letter: u8) -> bool {
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3)
}

fn drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|&letter| mask & (1 << (letter - b'A')) != 0 && local_drive(letter))
        .map(|letter| format!("{}:\\", letter as char))
        .collect()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

// Reject device paths, network roots and traversal before touching the drive.
// Pin every component so a parent cannot be swapped for a junction mid-read.
fn pin_directory(folder: &str) -> Result<Vec<File>, String> {
    let path = folder.as_bytes();
    if path.len() < 3
        || !path[0].is_ascii_alphabetic()
        || &path[1..3] != b":\\"
        || folder.encode_utf16().count() > 1024
        || (!folder[3..].is_empty() && !folder[3..].split('\\').all(valid_name))
        || !local_drive(path[0])
    {
        return Err(LOCAL.into());
    }
    Path::new(folder)
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|path| pin_folder(path).map_err(|_| "Cannot open this folder. Check permissions or choose a folder without shortcuts.".to_owned()))
        .collect()
}

// The caller holds the parent handles until after the final identity check
// and process creation. Refuse edits or replacement while launching.
fn inspect(folder: &str) -> Option<(Installation, File)> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(Path::new(folder).join(EXE))
        .ok()?;
    let stamp = file_stamp(&file)?;
    Some((
        Installation {
            folder: folder.into(),
            stamp,
        },
        file,
    ))
}

fn list(folder: Option<&str>, current: impl Fn() -> bool) -> Result<Listing, String> {
    let Some(dir) = folder else {
        return Ok(Listing {
            folders: drives(),
            installation: None,
            truncated: false,
        });
    };
    let _parents = pin_directory(dir)?;
    let mut folders = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(dir)
        .map_err(|_| "Cannot read this folder.")?
        .flatten()
    {
        if !current() {
            return Err("Session changed.".into());
        }
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if valid_name(&name) {
            if folders.len() == 4096 {
                truncated = true;
                break;
            }
            folders.push(name);
        }
    }
    folders.sort_by_cached_key(|name| name.to_lowercase());
    Ok(Listing {
        folders,
        truncated,
        installation: inspect(dir).map(|(selection, _)| selection),
    })
}

#[tauri::command]
pub async fn playnite_folders(
    window: WebviewWindow,
    token: u32,
    folder: Option<String>,
) -> Result<Listing, String> {
    let owner = handle(&window) as usize;
    tauri::async_runtime::spawn_blocking(move || {
        if targets::own_elevation() != Some(false) {
            return Err(STANDARD.into());
        }
        if !desktop::owns_dispatch(token, owner) {
            return Err("Session changed.".into());
        }
        let result = list(folder.as_deref(), || {
            desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
        })?;
        if !desktop::owns_dispatch(token, owner) {
            return Err("Session changed.".into());
        }
        Ok(result)
    })
    .await
    .map_err(|_| "Playnite folder lookup stopped.".to_string())?
}

fn defaults() -> impl Iterator<Item = PathBuf> {
    ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|value| PathBuf::from(value).join("Playnite"))
}

struct PinnedInstallation {
    path: PathBuf,
    _parents: Vec<File>,
    _exe: File,
}

fn pin_installation(folder: &str, expected: Option<&Installation>) -> Option<PinnedInstallation> {
    let parents = pin_directory(folder).ok()?;
    let (actual, exe) = inspect(folder)?;
    if expected.is_some_and(|chosen| chosen != &actual) {
        return None;
    }
    Some(PinnedInstallation {
        path: Path::new(folder).join(EXE),
        _parents: parents,
        _exe: exe,
    })
}

fn resolve(
    selection: Option<&Installation>,
    mut automatic: impl Iterator<Item = PathBuf>,
) -> Result<PinnedInstallation, String> {
    if let Some(chosen) = selection {
        return pin_installation(&chosen.folder, Some(chosen)).ok_or_else(|| UNAVAILABLE.into());
    }
    automatic
        .find_map(|dir| pin_installation(dir.to_str()?, None))
        .ok_or_else(|| "Playnite not found. Choose its location in Quick access.".into())
}

pub fn launch(selection: Option<&Installation>, current: impl Fn() -> bool) -> Result<(), String> {
    if targets::own_elevation() != Some(false) {
        return Err(STANDARD.into());
    }
    let install = resolve(selection, defaults())?;
    if !current() {
        return Err("Session changed.".into());
    }
    std::process::Command::new(&install.path)
        .current_dir(install.path.parent().unwrap())
        .spawn()
        .map_err(|_| "Could not start Playnite.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nonlocal_or_ambiguous_folders_before_access() {
        for path in [
            "",
            r"C:here",
            r"\\server\share",
            r"\\?\C:\Games",
            r"C:\..\file",
            r"C:\Games\.",
            r"C:\Games\\x",
            r"C:\file:stream",
            r"C:\folder ",
            "C:\\path\0more",
            "C:\\\u{202e}emag",
        ] {
            assert!(pin_directory(path).is_err(), "{path}");
        }
        assert!(valid_name("Game library"));
    }

    #[test]
    fn selected_folder_is_rechecked_and_never_falls_back() {
        let root = std::env::temp_dir().join(format!(
            "gso-path-{}",
            windows_core::GUID::new().unwrap().to_u128()
        ));
        let auto = root.join("Default");
        let custom = root.join("My portable copy");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&auto).unwrap();
        fs::create_dir(&custom).unwrap();
        let default_file = auto.join(EXE);
        let selected_file = custom.join(EXE);
        fs::write(&default_file, b"standard fixture").unwrap();
        let automatic = || std::iter::once(auto.clone());
        assert_eq!(resolve(None, automatic()).unwrap().path, default_file);
        let root_name = root.to_str();
        assert_eq!(
            list(root_name, || true).unwrap().folders,
            ["Default", "My portable copy"]
        );
        assert!(list(root_name, || false).is_err());
        fs::write(custom.join("Other.exe"), b"not Playnite").unwrap();
        assert!(list(custom.to_str(), || true)
            .unwrap()
            .installation
            .is_none());
        fs::write(&selected_file, b"custom fixture").unwrap();
        let pick = list(custom.to_str(), || true)
            .unwrap()
            .installation
            .unwrap();
        {
            let pinned = resolve(Some(&pick), automatic()).unwrap();
            assert_eq!(pinned.path, selected_file);
            assert!(OpenOptions::new().write(true).open(&selected_file).is_err());
        }
        fs::write(&selected_file, b"changed fixture").unwrap();
        assert!(resolve(Some(&pick), automatic()).is_err());
        fs::remove_file(&selected_file).unwrap();
        assert!(resolve(Some(&pick), automatic()).is_err());
        fs::remove_file(custom.join("Other.exe")).unwrap();
        fs::remove_file(default_file).unwrap();
        fs::remove_dir(custom).unwrap();
        fs::remove_dir(auto).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "Checks default Playnite discovery on a PC with Playnite installed"]
    fn installed_playnite_location() {
        let location = resolve(None, defaults()).expect("Default Playnite installation");
        let listing = list(location.path.parent().unwrap().to_str(), || true).unwrap();
        let selected = listing.installation.unwrap();
        assert_eq!(
            location.path,
            resolve(Some(&selected), std::iter::empty()).unwrap().path
        );
    }
}
