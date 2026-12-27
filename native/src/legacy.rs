//! Read a bounded copy of WPF preferences. Never open an arbitrary path from
//! the WebView or transfer executable paths, shortcuts or app bindings.
use crate::captures::library::pin_folder;
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::Read,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use tauri::Manager;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};

const INVALID: &str = "Previous settings are invalid or from an unsupported version.";
const UNAVAILABLE: &str = "Could not read the previous settings.";
const LIMIT: u64 = 65536;

#[derive(Deserialize, Serialize)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "camelCase"))]
struct Settings {
    version: u8,
    guide_x_input_enabled: Option<bool>,
    guide_open_max_hold_ms: Option<u16>,
    deadzone: Option<u16>,
    sound_feedback_enabled: Option<bool>,
    favorite_quick_actions: Option<Vec<String>>,
    panel_side: Option<String>,
    ui_scale_percent: Option<u16>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Profiles {
    version: u8,
    active_id: String,
    profiles: Vec<Profile>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    id: String,
    name: String,
    side: String,
    scale_percent: u16,
    output_id: Option<String>,
    output_name: Option<String>,
    volume_percent: Option<u8>,
}

#[derive(Serialize)]
pub struct Preview {
    settings: Option<Settings>,
    profiles: Option<Profiles>,
}

fn document<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, &'static str> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNAVAILABLE),
    };
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.is_file()
        || meta.len() > LIMIT
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(INVALID);
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 > LIMIT {
        return Err(INVALID);
    }
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(json).map(Some).map_err(|_| INVALID)
}

fn valid_layout(side: &str, scale: u16) -> bool {
    matches!(side, "Left" | "Right") && matches!(scale, 100 | 115 | 130 | 150)
}

fn preview(root: &Path) -> Result<Preview, &'static str> {
    let empty = "No previous settings found on this PC.";
    if !root.try_exists().map_err(|_| UNAVAILABLE)? {
        return Err(empty);
    }
    let _folder = pin_folder(root).map_err(|_| UNAVAILABLE)?;
    let settings = document::<Settings>(&root.join("settings.json"))?;
    let profiles = document::<Profiles>(&root.join("session-profiles.json"))?;
    if settings.is_none() && profiles.is_none() {
        return Err(empty);
    }
    if let Some(s) = &settings {
        if !(1..=3).contains(&s.version)
            || s.deadzone.is_some_and(|n| !(8000..=28000).contains(&n))
            || s.guide_open_max_hold_ms
                .is_some_and(|n| !(500..=3000).contains(&n) || n % 100 != 0)
            || !valid_layout(
                s.panel_side.as_deref().unwrap_or("Left"),
                s.ui_scale_percent.unwrap_or(100),
            )
        {
            return Err(INVALID);
        }
    }
    if let Some(doc) = &profiles {
        let mut ids = std::collections::HashSet::new();
        if doc.version != 1
            || !(2..=24).contains(&doc.profiles.len())
            || doc.profiles.iter().any(|p| {
                !ids.insert(p.id.as_str())
                    || p.id.is_empty()
                    || p.id.len() > 48
                    || !p.id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    || p.name.trim().is_empty()
                    || p.name.encode_utf16().count() > 48
                    || p.name.chars().any(char::is_control)
                    || !valid_layout(&p.side, p.scale_percent)
                    || p.volume_percent.is_some_and(|n| n > 100)
                    || p.output_name
                        .as_ref()
                        .is_some_and(|n| n.encode_utf16().count() > 180)
                    || p.output_id
                        .as_ref()
                        .is_some_and(|n| n.encode_utf16().count() > 1024)
            })
            || !ids.contains("tv")
            || !ids.contains("desktop")
        {
            return Err(INVALID);
        }
    }
    Ok(Preview { settings, profiles })
}

#[tauri::command]
pub async fn previous_settings(window: tauri::WebviewWindow) -> Result<Preview, String> {
    if super::flag("--demo") {
        return Err(UNAVAILABLE.into());
    }
    let root = window
        .app_handle()
        .path()
        .local_data_dir()
        .map_err(|_| UNAVAILABLE)?
        .join("Bezoro")
        .join("GameSessionOverlay");
    tauri::async_runtime::spawn_blocking(move || preview(&root))
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_only_supported_fields_and_preserves_originals() {
        let dir = std::env::temp_dir().join(format!(
            "gso-import-{}",
            windows_core::GUID::new().unwrap().to_u128()
        ));
        assert!(preview(&dir).is_err());
        fs::create_dir(&dir).unwrap();
        let settings = dir.join("settings.json");
        let profiles = dir.join("session-profiles.json");
        let text = r#"{"Version":3,"Deadzone":18300,"GuideXInputEnabled":false,"GuideOpenMaxHoldMs":1600,"PlaynitePath":"unused.exe"}"#;
        let layout = r#"{"version":1,"activeId":"tv","profiles":[{"name":"TV","id":"tv","scalePercent":115,"side":"Left"},{"name":"Desk","id":"desktop","scalePercent":100,"side":"Right"}]}"#;
        fs::write(&settings, text).unwrap();
        let data = serde_json::to_value(preview(&dir).unwrap()).unwrap();
        assert_eq!(data["settings"]["guideXInputEnabled"], false);
        assert_eq!(data["settings"]["guideOpenMaxHoldMs"], 1600);
        assert!(data["settings"].get("playnitePath").is_none());
        fs::write(&profiles, layout).unwrap();
        assert_eq!(preview(&dir).unwrap().profiles.unwrap().profiles.len(), 2);
        assert_eq!(fs::read_to_string(&settings).unwrap(), text);
        assert_eq!(fs::read_to_string(&profiles).unwrap(), layout);
        fs::write(&profiles, layout.replace("desktop", "tv")).unwrap();
        assert!(preview(&dir).is_err());
        fs::remove_file(&profiles).unwrap();
        for bad in [
            r#"{"Version":4}"#,
            r#"{"Version":3,"GuideXInputEnabled":0}"#,
            "{",
        ] {
            fs::write(&settings, bad).unwrap();
            assert!(preview(&dir).is_err());
        }
        fs::write(&settings, vec![b' '; LIMIT as usize + 1]).unwrap();
        assert!(preview(&dir).is_err());
        fs::remove_file(settings).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "Read the installed WPF settings without applying them"]
    fn inspect_installed_preferences() {
        let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("Bezoro")
            .join("GameSessionOverlay");
        let data = preview(&root).unwrap();
        println!(
            "Settings version {:?}, {} profiles",
            data.settings.map(|s| s.version),
            data.profiles.map_or(0, |p| p.profiles.len())
        );
    }
}
