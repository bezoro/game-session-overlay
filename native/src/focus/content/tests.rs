//! Exercise a real input-queue split with two private WebView2 controls.
//! The test never switches desktops, requests UAC or owns the Guide shortcut.
use super::*;
use std::{fs, path::Path, sync::mpsc};
use tauri::WebviewWindowBuilder;
use windows_sys::Win32::System::StationsAndDesktops::*;

fn document_has_focus(w: &WebviewWindow) -> bool {
    let (tx, rx) = mpsc::channel();
    w.eval_with_callback("document.hasFocus()", move |result| {
        let _ = tx.send(result);
    })
    .unwrap();
    rx.recv_timeout(Duration::from_secs(3)).unwrap() == "true"
}

fn activate(w: &WebviewWindow) {
    let window = w.clone();
    let (tx, rx) = mpsc::channel();
    w.run_on_main_thread(move || {
        budget(&window, false);
        window.show().unwrap();
        let h = handle(&window);
        unsafe {
            SetActiveWindow(h);
            SetFocus(h);
        }
        tx.send(()).unwrap();
    })
    .unwrap();
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
}

// Both views must share one browser, but WebView2 can keep it alive briefly
// after the host exits. Never let another test desktop inherit that browser.
fn open_view(app: &tauri::AppHandle, label: &str, profile: &Path) -> tauri::Result<()> {
    let mut config = app.config().app.windows[0].clone();
    config.label = label.into();
    WebviewWindowBuilder::from_config(app, &config)?
        .data_directory(profile.to_owned())
        .incognito(true)
        .build()?;
    Ok(())
}

fn exercise(
    app: tauri::AppHandle,
    profile: &Path,
    ready: mpsc::Receiver<WebviewWindow>,
    frame: mpsc::Receiver<()>,
) {
    // Create the observed split on an outgoing view, then replace it while
    // the browser process remains alive. The new view has an active host but
    // its document and browser input queue are both unfocused.
    let old = ready.recv_timeout(Duration::from_secs(7)).unwrap();
    activate(&old);
    let h = handle(&old) as usize;
    let (tx, rx) = mpsc::channel();
    old.with_webview(move |view| unsafe {
        let browser = BrowserWindow::find(&view.controller(), h as HWND).unwrap();
        assert_ne!(
            AttachThreadInput(GetCurrentThreadId(), browser.thread, 0),
            0
        );
        tx.send(browser.process).unwrap();
    })
    .unwrap();
    let original_browser = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    open_view(&app, "replacement", profile).unwrap();
    old.destroy().unwrap();
    let panel = ready.recv_timeout(Duration::from_secs(7)).unwrap();
    activate(&panel);
    let hwnd = handle(&panel) as usize;
    desktop::GENERATION.store(1, Ordering::Release);
    outside::visible(true);
    panel.eval("window.nativeShow(1,true)").unwrap();
    frame.recv_timeout(Duration::from_secs(4)).unwrap();
    assert!(!document_has_focus(&panel));
    assert!(!document_focused(1));
    // A regular MoveFocus request and a superseded opening must both leave
    // the queues separate. Only a current standard-mode return may repair it.
    for (repair, current) in [(false, true), (true, false), (true, true)] {
        let (tx, rx) = mpsc::channel();
        panel
            .with_webview(move |view| unsafe {
                let h = hwnd as HWND;
                request(&view.controller(), h, repair, || {
                    current && GetActiveWindow() == h
                });
                let child = BrowserWindow::find(&view.controller(), h).unwrap();
                let linked = queue(child.hwnd)
                    .is_some_and(|q| q.hwndActive == h && q.hwndFocus == GetFocus());
                tx.send((child.process, linked)).unwrap();
            })
            .unwrap();
        let (browser, linked) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(browser, original_browser);
        let dom = document_has_focus(&panel);
        assert_eq!(linked, repair && current);
        assert_eq!(dom, linked);
    }
    // Check the real DOM event through Tauri, including a stale blur.
    let start = Instant::now();
    while !document_focused(1) {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "missing DOM focus update"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    document_focus(2, false);
    assert!(document_focused(1));
    for _ in 0..3 {
        panel.hide().unwrap();
        activate(&panel);
        assert!(document_has_focus(&panel));
    }
    panel.run_on_main_thread(disconnect).unwrap();
}

fn run(root: &Path) {
    let mut context = tauri::generate_context!();
    assert!(env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none());
    context.config_mut().identifier = "com.bezoro.gamesessionoverlay.focus-test".into();
    context.config_mut().app.windows[0].create = false;
    let profile = root.join("web");
    let initial = profile.clone();
    let (tx, rx) = mpsc::channel();
    let (painted, frame) = mpsc::channel();
    let app = tauri::Builder::default()
        .any_thread()
        .setup(move |app| {
            open_view(app.handle(), "main", &initial)?;
            Ok(())
        })
        .invoke_handler(move |request| {
            match request.message.command() {
                "document_focus" => {
                    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
                        tauri::generate_handler![crate::focus::document_focus];
                    return handler(request);
                }
                "frame" => {
                    let _ = painted.send(());
                }
                "session" => {
                    request.resolver.resolve(serde_json::json!({
                        "generation": 1, "demo": true, "windows": [],
                        "foreground": null, "controller": null
                    }));
                    return true;
                }
                "mixer" => {
                    request.resolver.resolve(serde_json::json!({
                        "channels": [], "microphone": null
                    }));
                    return true;
                }
                "ready" => {
                    let view = request.message.webview();
                    tx.send(view.get_webview_window(view.label()).unwrap())
                        .unwrap();
                }
                _ => {}
            }
            request.resolver.resolve(());
            true
        })
        .build(context)
        .unwrap();
    let handle = app.handle().clone();
    let worker = std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            exercise(handle.clone(), &profile, rx, frame)
        }));
        handle.exit(0);
        result.is_ok()
    });
    app.run_return(|_, _| {});
    assert!(worker.join().unwrap());
}

#[test]
#[ignore = "Starts a WebView2 fixture on a private Windows desktop"]
fn restore_document_after_handoff() {
    use std::os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::*};
    if let Some(expected) = env::args()
        .skip_while(|s| s != "--skip")
        .nth(1)
        .filter(|s| s.starts_with("GsoTest-"))
    {
        let mut desktop_name = [0u16; 128];
        unsafe {
            assert_ne!(
                GetUserObjectInformationW(
                    GetThreadDesktop(GetCurrentThreadId()),
                    UOI_NAME,
                    desktop_name.as_mut_ptr().cast(),
                    size_of_val(&desktop_name) as u32,
                    null_mut()
                ),
                0
            );
        }
        let desktop_name = String::from_utf16_lossy(&desktop_name);
        assert_eq!(desktop_name.trim_end_matches('\0'), expected);
        let root = env::temp_dir().join(expected);
        // The child has no console. Report the first failure to the parent.
        let report = root.join("failure.txt");
        std::panic::set_hook(Box::new(move |info| {
            if let Ok(mut f) = fs::File::create_new(&report) {
                let _ = writeln!(f, "{info}");
            }
        }));
        run(&root);
        return;
    }
    // WebView2 needs the entire test process on this desktop. Moving just
    // the test thread leaves its browser on the user's desktop.
    let desktop_name = format!("GsoTest-{}", windows_core::GUID::new().unwrap().to_u128());
    let mut name: Vec<u16> = desktop_name.encode_utf16().chain([0]).collect();
    let image: Vec<u16> = env::current_exe()
        .unwrap()
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let test = std::thread::current();
    let test_name = test.name().unwrap();
    assert!(test_name.ends_with("::restore_document_after_handoff"));
    let mut args: Vec<u16> = format!("fixture --ignored --exact {test_name} --skip {desktop_name}")
        .encode_utf16()
        .chain([0])
        .collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as _,
        lpDesktop: name.as_mut_ptr(),
        ..Default::default()
    };
    let mut child = PROCESS_INFORMATION::default();
    let root = env::temp_dir().join(&desktop_name);
    fs::create_dir(&root).unwrap();
    let code = unsafe {
        let desktop = CreateDesktopW(
            name.as_ptr(),
            null_mut(),
            null_mut(),
            0,
            DESKTOP_CREATEWINDOW
                | DESKTOP_CREATEMENU
                | DESKTOP_READOBJECTS
                | DESKTOP_WRITEOBJECTS
                | DESKTOP_ENUMERATE,
            null_mut(),
        );
        assert!(!desktop.is_null());
        let launched = CreateProcessW(
            image.as_ptr(),
            args.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            CREATE_NO_WINDOW,
            null_mut(),
            null_mut(),
            &startup,
            &mut child,
        );
        if launched == 0 {
            CloseDesktop(desktop);
            panic!("could not start the test process");
        }
        let process = OwnedHandle::from_raw_handle(child.hProcess);
        drop(OwnedHandle::from_raw_handle(child.hThread));
        let status = WaitForSingleObject(process.as_raw_handle(), 25000);
        assert_ne!(CloseDesktop(desktop), 0);
        assert_eq!(status, WAIT_OBJECT_0);
        let mut code = 1;
        assert_ne!(GetExitCodeProcess(process.as_raw_handle(), &mut code), 0);
        code
    };
    let failure = fs::read_to_string(root.join("failure.txt")).unwrap_or_default();
    // Only the test created this random directory. Release can trail process exit.
    let deadline = Instant::now() + Duration::from_secs(4);
    while let Err(error) = fs::remove_dir_all(&root) {
        assert!(
            Instant::now() < deadline,
            "WebView2 cleanup failed: {error}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(code, 0, "isolated WebView2 focus test failed: {failure}");
}
