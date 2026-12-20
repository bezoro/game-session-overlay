//! Theme exchange is limited to small JSON documents in one user-owned folder.
use super::*;
use crate::captures::library::pin_folder;
use std::{fs, io::Read, os::windows::fs::OpenOptionsExt, path::PathBuf};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

const LIMIT: u64 = 16 * 1024;
fn folder(w: &WebviewWindow) -> Result<PathBuf, String> {
    Ok(w.app_handle()
        .path()
        .document_dir()
        .map_err(|e| e.to_string())?
        .join("Game Session Overlay Themes"))
}

#[tauri::command]
pub async fn export_theme(
    window: WebviewWindow,
    token: u32,
    data: String,
) -> Result<String, String> {
    let path = folder(&window)?;
    let h = handle(&window) as usize;
    tauri::async_runtime::spawn_blocking(move || {
        let current = || {
            desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
                && focus::accepts_input(h as _)
        };
        if flag("--demo")
            || !current()
            || data.len() > LIMIT as usize
            || serde_json::from_str::<serde_json::Value>(&data).is_err()
        {
            return Err("Export unavailable.".into());
        }
        fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let _guard = pin_folder(&path)?;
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
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_themes(window: WebviewWindow) -> Result<Vec<(String, String)>, String> {
    let path = folder(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        if !path.try_exists().map_err(|e| e.to_string())? {
            return Ok(Vec::new());
        }
        let _guard = pin_folder(&path)?;
        let mut results = vec![];
        for item in fs::read_dir(path).map_err(|e| e.to_string())?.flatten() {
            let Some(name) = item.file_name().into_string().ok() else {
                continue;
            };
            if !name.ends_with(".json") || !item.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let mut data = String::new();
            if let Ok(file) = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(item.path())
            {
                if file.take(LIMIT + 1).read_to_string(&mut data).is_ok()
                    && data.len() <= LIMIT as usize
                {
                    results.push((name, data));
                    if results.len() == 128 {
                        break;
                    }
                }
            }
        }
        Ok::<_, String>(results)
    })
    .await
    .map_err(|e| e.to_string())?
}
