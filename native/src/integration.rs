use super::*;
use std::path::{Path, PathBuf};
use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use windows::{
    core::{Interface, HSTRING},
    Win32::{
        System::Com::*,
        UI::Shell::{
            FOLDERID_Startup, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
        },
    },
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
                    toggle(&w, Destination::Foreground, None);
                }
            }
        })
        .on_menu_event(|app, event| {
            let Some(w) = app.get_webview_window("main") else {
                return;
            };
            match event.id().as_ref() {
                "panel" => toggle(&w, Destination::Foreground, None),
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
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
fn apartment() -> Result<Apartment, String> {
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
fn read_link(path: &Path) -> windows::core::Result<(PathBuf, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(&HSTRING::from(path), STGM_READ)?;
        let mut exe = vec![0; 32768];
        let mut args = vec![0; 32768];
        link.GetPath(&mut exe, std::ptr::null_mut(), 0)?;
        link.GetArguments(&mut args)?;
        let decode =
            |s: &[u16]| String::from_utf16_lossy(s.split(|c| *c == 0).next().unwrap_or_default());
        Ok((PathBuf::from(decode(&exe)), decode(&args)))
    }
}
fn write_link(path: &Path, exe: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap()))?;
        link.SetArguments(&HSTRING::from(ARGS))?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(path), true)
    }
}
fn registered(path: &Path, exe: &Path) -> Result<bool, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(false);
    }
    if path.symlink_metadata().is_ok_and(|meta| meta.is_file())
        && read_link(path).is_ok_and(|(target, args)| target == exe && args == ARGS)
    {
        return Ok(true);
    }
    Err("Another shortcut uses this name. Check the Startup folder.".into())
}
fn apply(path: &Path, exe: &Path, desired: Option<bool>) -> Result<bool, String> {
    let before = registered(path, exe)?;
    let Some(enabled) = desired.filter(|v| *v != before) else {
        return Ok(before);
    };
    if enabled {
        write_link(path, exe).map_err(|e| e.to_string())?;
    } else {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    if registered(path, exe)? != enabled {
        return Err("Startup change was not confirmed.".into());
    }
    Ok(enabled)
}
// The uninstall hook only removes a link owned by this executable with the
// exact arguments we wrote. Refuse mismatched, redirected or foreign links.
pub fn unregister_on_uninstall() {
    if let (Ok(_com), Ok(exe)) = (apartment(), env::current_exe()) {
        if let Ok(path) = startup_path() {
            let _ = apply(&path, &exe, Some(false));
        }
    }
}

#[tauri::command]
pub async fn startup(enabled: Option<bool>) -> Result<bool, String> {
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
            if enabled != Some(false)
                && disabled_by_windows()
                && (enabled == Some(true) || registered(&path, &exe)?)
            {
                return Err("Enable Game Session Overlay in Windows Startup Apps.".into());
            }
            apply(&path, &exe, enabled)
        })());
    });
    rx.recv()
        .await
        .ok_or("The Windows startup worker stopped.")?
}

#[test]
fn startup_round_trip_preserves_other_shortcuts() {
    let _com = apartment().unwrap();
    let path = env::temp_dir().join(format!("gso-test-{}.lnk", std::process::id()));
    let exe = env::current_exe().unwrap();
    assert!(!apply(&path, &exe, None).unwrap());
    assert!(apply(&path, &exe, Some(true)).unwrap());
    assert!(apply(&path, &exe, Some(true)).unwrap());
    assert!(apply(&path, Path::new("other.exe"), Some(false)).is_err());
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
    let (exe, args) = read_link(&path).unwrap();
    assert!(exe.is_file());
    assert_eq!(args, ARGS);
    assert!(registered(&path, &exe).unwrap());
    assert!(!disabled_by_windows());
}
