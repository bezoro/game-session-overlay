//! Opt-in WebView2 test. No desktop control, hotkeys or access to the user's library.
use super::*;
use tauri::WebviewWindowBuilder;

struct Library(PathBuf);

// No test host should fall back to the real Pictures directory.
pub(super) fn folder(window: &WebviewWindow) -> Result<PathBuf, String> {
    window
        .try_state::<Library>()
        .map(|dir| dir.0.clone())
        .ok_or_else(|| "Missing gallery fixture".into())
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
    window.eval(include_str!("viewer-check.js")).unwrap();
}

#[tauri::command]
fn finish_viewer_check(window: WebviewWindow, report: String, passed: bool) {
    eprintln!("WebView2: {report}");
    window.app_handle().exit(i32::from(!passed));
}

#[test]
#[ignore = "Requires Windows WebView2 and the built frontend. Uses an isolated, hidden window"]
fn hidden_gallery_webview() {
    let root = env::temp_dir().join(format!(
        "gso-viewer-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    fs::create_dir(&root).unwrap();
    let file = root.join("gso-1700000000000.png");
    write_chart(fs::File::create_new(&file).unwrap());

    let mut context = tauri::generate_context!();
    let config = context.config_mut().app.windows.remove(0);
    let app = tauri::Builder::default()
        .any_thread()
        .manage(Library(root.clone()))
        .setup(move |app| {
            WebviewWindowBuilder::from_config(app, &config)?
                .incognito(true)
                .visible(false)
                .build()?;
            Ok(())
        })
        .invoke_handler(|request| {
            match request.message.command() {
                "gallery" | "preview" | "view_screenshot" | "ready" | "finish_viewer_check" => {
                    let handle: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
                        library::gallery, library::preview, library::view_screenshot,
                        ready, finish_viewer_check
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
    fs::remove_dir(root).unwrap();
    assert_eq!(
        result, 0,
        "WebView2 gallery verification failed or timed out"
    );
}
