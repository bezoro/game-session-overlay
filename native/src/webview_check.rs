//! Exercise the built UI and the real file commands in one private, hidden
//! WebView. No desktop control, hotkeys or access to the user's libraries.
use super::*;
use crate::captures::{encode, library};
use std::{fs, path::PathBuf};
use tauri::WebviewWindowBuilder;

struct Fixture(PathBuf);

// Never fall back to the real Pictures or Documents folder in a test host.
fn location(window: &WebviewWindow, name: &str) -> Result<PathBuf, String> {
    window
        .try_state::<Fixture>()
        .map(|dir| dir.0.join(name))
        .ok_or_else(|| "Missing isolated file fixture".into())
}

pub(super) fn pictures(window: &WebviewWindow) -> Result<PathBuf, String> {
    location(window, "Pictures")
}

pub(super) fn documents(window: &WebviewWindow) -> Result<PathBuf, String> {
    location(window, "Documents")
}

// A hidden WebView cannot own desktop focus. Only this isolated host gets
// the simulated grant. The command still checks its live session token.
pub(super) fn simulated_focus(window: &WebviewWindow) -> bool {
    window.try_state::<Fixture>().is_some()
}

pub(super) fn write_chart(file: impl std::io::Write) {
    let mut pixels = Vec::with_capacity(3840 * 2160 * 3);
    for y in 0..2160 {
        for x in 0..3840 {
            pixels.extend_from_slice(&[(x ^ y) as u8, (x / 16) as u8, (y / 9) as u8]);
        }
    }
    encode(file, 3840, 2160, &pixels).unwrap();
}

#[tauri::command]
fn ready(window: WebviewWindow) {
    window.eval(include_str!("webview-check.js")).unwrap();
}

#[tauri::command]
fn finish_webview_check(window: WebviewWindow, report: String, passed: bool) {
    eprintln!("WebView2: {report}");
    window.app_handle().exit(i32::from(!passed));
}

#[test]
#[ignore = "Requires Windows WebView2 and the built frontend. Uses an isolated, hidden window"]
fn hidden_gallery_webview_and_themes() {
    let root = env::temp_dir().join(format!(
        "gso-viewer-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    fs::create_dir(&root).unwrap();
    let pictures = root.join("Pictures");
    fs::create_dir(&pictures).unwrap();
    let documents = root.join("Documents");
    let themes = documents.join("Game Session Overlay Themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(themes.join("Broken.json"), "{").unwrap();
    let file = pictures.join("gso-1700000000000.png");
    write_chart(fs::File::create_new(&file).unwrap());

    let mut context = tauri::generate_context!();
    let config = context.config_mut().app.windows.remove(0);
    let app = tauri::Builder::default()
        .any_thread()
        .manage(Fixture(root.clone()))
        .setup(move |app| {
            WebviewWindowBuilder::from_config(app, &config)?
                .incognito(true)
                .visible(false)
                .build()?;
            Ok(())
        })
        .invoke_handler(|request| {
            match request.message.command() {
                "gallery" | "preview" | "import_themes" | "export_theme" | "ready" | "finish_webview_check" => {
                    let handle: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
                        library::gallery, library::preview, themes::import_themes, themes::export_theme,
                        ready, finish_webview_check
                    ];
                    return handle(request);
                }
                "session" => request.resolver.resolve(serde_json::json!({
                    "generation": 0, "demo": false, "windows": [], "foreground": null, "controller": null
                })),
                "mixer" => request.resolver.resolve(serde_json::json!({"channels": [], "microphone": null})),
                _ => request.resolver.resolve(()),
            }
            true
        })
        .build(context)
        .unwrap();
    let handle = app.handle().clone();
    let (stop, wait) = std::sync::mpsc::channel();
    let timeout = std::thread::spawn(move || {
        if wait.recv_timeout(Duration::from_secs(45)).is_err() {
            handle.exit(2);
        }
    });
    let result = app.run_return(|_, _| {});
    let _ = stop.send(());
    timeout.join().unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(pictures).unwrap();
    let mut exports = 0;
    for entry in fs::read_dir(&themes).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name != "Broken.json" {
            assert!(name.starts_with("Theme-") && name.ends_with(".json"));
            exports += 1;
        }
        fs::remove_file(entry.path()).unwrap();
    }
    fs::remove_dir(themes).unwrap();
    fs::remove_dir(documents).unwrap();
    fs::remove_dir(root).unwrap();
    assert_eq!(
        result, 0,
        "WebView2 gallery or theme verification failed or timed out"
    );
    assert_eq!(exports, 1, "Expected one committed theme");
}
