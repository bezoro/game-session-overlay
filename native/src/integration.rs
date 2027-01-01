use super::*;
use std::path::PathBuf;
use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use windows::Win32::{
    System::Com::*,
    UI::Shell::{FOLDERID_Startup, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
};

pub fn tray(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle();
    let menu = MenuBuilder::new(app)
        .text("panel", "Show / hide overlay")
        .separator()
        .text("exit", "Exit Game Session Overlay")
        .build()?;
    let mut builder = TrayIconBuilder::with_id("session")
        .tooltip("Game Session Overlay")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                if let Some(w) = tray.app_handle().get_webview_window("main") {
                    toggle(&w, Destination::Foreground, "tray", None);
                }
            }
        })
        .on_menu_event(|app, event| {
            let Some(w) = app.get_webview_window("main") else {
                return;
            };
            match event.id().as_ref() {
                "panel" => toggle(&w, Destination::Foreground, "tray", None),
                "exit" if w.is_visible().unwrap_or(true) => quit(w),
                "exit" => app.exit(0),
                _ => {}
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn startup_name() -> &'static str {
    if installation::installed() {
        "Game Session Overlay.lnk"
    } else {
        "Game Session Overlay - Preview.lnk"
    }
}
const ARGS: &str = "--startup --guide";
pub(crate) struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub(crate) fn apartment() -> Result<Apartment, String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
    }
    Ok(Apartment)
}
fn startup_path() -> Result<PathBuf, String> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None)
            .map_err(|e| e.to_string())?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(PathBuf::from(path.map_err(|e| e.to_string())?).join(startup_name()))
    }
}
mod startup_link;
use startup_link::apply;

// The uninstall hook only removes a link owned by this executable with the
// exact arguments we wrote. Refuse mismatched, redirected or foreign links.
pub fn unregister_on_uninstall() {
    if let (Ok(_com), Ok(exe)) = (apartment(), env::current_exe()) {
        if let Ok(path) = startup_path() {
            let _ = apply(&path, &exe, Some(false));
        }
    }
}

#[derive(serde::Serialize, Debug, PartialEq)]
pub enum Startup {
    Off,
    On,
    Blocked,
}

fn startup_state(registered: bool, blocked: bool) -> Startup {
    match (registered, blocked) {
        (false, _) => Startup::Off,
        (true, true) => Startup::Blocked,
        (true, false) => Startup::On,
    }
}

#[tauri::command]
pub async fn startup(enabled: Option<bool>) -> Result<Startup, String> {
    if flag("--demo") || flag("--verify") {
        return Err("Unavailable in preview mode.".into());
    }
    // Use a dedicated STA. The async runtime's worker may already be an MTA.
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    std::thread::spawn(move || {
        let _ = tx.blocking_send((|| {
            let _com = apartment()?;
            let exe = env::current_exe().map_err(|e| e.to_string())?;
            let path = startup_path()?;
            // The shortcut is ours. The independent approval in Startup
            // Apps belongs to Windows. Never change it to force an opt-in.
            let registered = apply(&path, &exe, enabled)?;
            Ok(startup_state(
                registered,
                registered && disabled_by_windows(),
            ))
        })());
    });
    rx.recv()
        .await
        .ok_or("The Windows startup worker stopped.")?
}

#[test]
fn disabled_shortcuts_can_still_be_removed() {
    assert_eq!(startup_state(true, false), Startup::On);
    assert_eq!(startup_state(true, true), Startup::Blocked);
    assert_eq!(startup_state(false, true), Startup::Off);
    assert_eq!(startup_state(false, false), Startup::Off);
}

#[test]
fn startup_round_trip_preserves_other_shortcuts() {
    let _com = apartment().unwrap();
    let path = env::temp_dir().join(format!("gso-test-{}.lnk", std::process::id()));
    let exe = env::current_exe().unwrap();
    assert!(!apply(&path, &exe, None).unwrap());
    assert!(apply(&path, &exe, Some(true)).unwrap());
    assert!(apply(&path, &exe, Some(true)).unwrap());
    assert!(apply(&path, std::path::Path::new("other.exe"), Some(false)).is_err());
    assert!(apply(&path, &exe, None).unwrap());
    assert!(!apply(&path, &exe, Some(false)).unwrap());
}

fn disabled_by_windows() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        )
        .and_then(|key| key.get_raw_value(startup_name()))
        .is_ok_and(|value| matches!(value.bytes.first(), Some(3 | 7)))
}

#[test]
#[ignore = "Requires the preview shortcut in the current user's Startup folder"]
fn read_installed_shortcut() {
    let _com = apartment().unwrap();
    let path = startup_path().unwrap();
    let exe = startup_link::test_target(&path);
    assert!(exe.is_file());
    assert!(startup_link::registered(&path, &exe).unwrap());
    assert!(!disabled_by_windows());
}
