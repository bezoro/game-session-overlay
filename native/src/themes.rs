//! Theme exchange is limited to small JSON documents in one user-owned folder.
use super::*;
use crate::documents::{pin_folder, read_text};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 16 * 1024;
#[cfg(not(test))]
fn documents(w: &WebviewWindow) -> Result<PathBuf, String> {
    w.app_handle()
        .path()
        .document_dir()
        .map_err(|e| e.to_string())
}
#[cfg(test)]
use crate::webview_check::documents;

fn folder(w: &WebviewWindow) -> Result<PathBuf, String> {
    Ok(documents(w)?.join("Game Session Overlay Themes"))
}

#[tauri::command]
pub async fn export_theme(
    window: WebviewWindow,
    token: u32,
    data: String,
) -> Result<String, String> {
    let path = folder(&window)?;
    #[cfg(not(test))]
    let focused = {
        let owner = handle(&window) as usize;
        move || focus::accepts_input(owner as _)
    };
    #[cfg(test)]
    let focused = move || crate::webview_check::simulated_focus(&window);
    tauri::async_runtime::spawn_blocking(move || {
        let current =
            || desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token && focused();
        if flag("--demo") {
            return Err("Export unavailable.".into());
        }
        write_theme(&path, &data, current)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn write_theme(path: &Path, data: &str, current: impl Fn() -> bool) -> Result<String, String> {
    if !current()
        || data.len() > LIMIT as usize
        || !serde_json::from_str::<serde_json::Value>(data).is_ok_and(|v| v.is_object())
    {
        return Err("Export unavailable.".into());
    }
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    let _guard = pin_folder(path)?;
    let name = format!(
        "Theme-{:032x}.json",
        windows_core::GUID::new()
            .map_err(|e| e.to_string())?
            .to_u128()
    );
    if !current() {
        return Err("Session changed.".into());
    }
    let mut file = fs::File::create_new(path.join(&name)).map_err(|e| e.to_string())?;
    file.write_all(data.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(name)
}

#[tauri::command]
pub async fn import_themes(window: WebviewWindow) -> Result<Vec<(String, String)>, String> {
    if flag("--demo") {
        return Ok(Vec::new());
    }
    let path = folder(&window)?;
    tauri::async_runtime::spawn_blocking(move || read_themes(&path))
        .await
        .map_err(|e| e.to_string())?
}

fn read_themes(path: &Path) -> Result<Vec<(String, String)>, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    let _guard = pin_folder(path)?;
    // Read the newest documents first so a fresh export is still selectable
    // in a large library. File metadata alone never authorizes a read.
    let mut entries = Vec::new();
    for item in fs::read_dir(path).map_err(|e| e.to_string())?.flatten() {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        if !Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Ok(info) = item.metadata() else { continue };
        if info.is_file() && info.len() <= LIMIT {
            entries.push((info.modified().ok(), name));
        }
    }
    entries.sort_unstable_by(|a, b| b.cmp(a));
    Ok(entries
        .into_iter()
        .filter_map(|(_, name)| {
            let data = read_text(&path.join(&name), LIMIT).ok()?;
            Some((name, data))
        })
        .take(128)
        .collect())
}

#[test]
fn documents_round_trip_and_reject_interrupted_exports() {
    let dir = env::temp_dir().join(format!(
        "gso-themes-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    let json = r##"{"name":"Café","version":1,"colors":{"accent":"#ffc038"}}"##;
    assert!(read_themes(&dir).unwrap().is_empty());
    for invalid in ["{", "[]", &" ".repeat(LIMIT as usize + 1)] {
        assert!(write_theme(&dir, invalid, || true).is_err());
    }
    assert!(!dir.exists());
    let checks = std::cell::Cell::new(0);
    let result = write_theme(&dir, json, || {
        checks.set(checks.get() + 1);
        checks.get() == 1
    });
    assert!(result.is_err());
    assert_eq!(checks.get(), 2);
    assert!(fs::read_dir(&dir).unwrap().next().is_none());
    let exported = write_theme(&dir, json, || true).unwrap();
    fs::write(dir.join("Imported.JSON"), format!("\u{feff}{json}")).unwrap();
    fs::write(dir.join("oversize.json"), vec![b'x'; LIMIT as usize + 1]).unwrap();
    fs::write(dir.join("binary.json"), [0xff]).unwrap();
    fs::write(dir.join("other.txt"), "unrelated").unwrap();
    let files = read_themes(&dir).unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.contains(&(exported.clone(), json.into())));
    assert!(files.contains(&("Imported.JSON".into(), json.into())));
    assert_eq!(
        fs::read_to_string(dir.join("other.txt")).unwrap(),
        "unrelated"
    );
    for name in [
        &exported,
        "Imported.JSON",
        "oversize.json",
        "binary.json",
        "other.txt",
    ] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn fresh_export_is_available_in_a_large_library() {
    let dir = env::temp_dir().join(format!(
        "gso-themes-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    fs::create_dir(&dir).unwrap();
    for n in 0..129 {
        let file = fs::File::create_new(dir.join(format!("old-{n}.json"))).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
    }
    let name = write_theme(&dir, "{}", || true).unwrap();
    let list = read_themes(&dir).unwrap();
    assert_eq!(list.len(), 128);
    assert_eq!(list[0].0, name);
    fs::remove_file(dir.join(name)).unwrap();
    for n in 0..129 {
        fs::remove_file(dir.join(format!("old-{n}.json"))).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
