//! Use the interactive desktop to start the standard host. A UAC-linked
//! identification token cannot be used as a primary process token.
use super::*;
use std::path::Path;
use windows::{
    core::{Interface, BSTR},
    Win32::{
        System::{
            Com::{CoCreateInstance, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER},
            Variant::VARIANT,
        },
        UI::Shell::{
            IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
            SID_STopLevelBrowser, ShellWindows, CSIDL_DESKTOP, SVGIO_BACKGROUND, SWC_DESKTOP,
            SWFO_NEEDDISPATCH,
        },
    },
};
use windows_sys::Win32::Security::{TokenElevation, TOKEN_ELEVATION};

// Bind to the actual desktop view. Creating Shell.Application in the elevated
// process can execute its commands with the caller's privileges.
fn desktop() -> windows::core::Result<(IShellDispatch2, isize)> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0;
        let dispatch = windows.FindWindowSW(
            &VARIANT::from(CSIDL_DESKTOP as i32),
            &VARIANT::default(),
            SWC_DESKTOP,
            &mut hwnd,
            SWFO_NEEDDISPATCH,
        )?;
        let browser: IShellBrowser = dispatch
            .cast::<IServiceProvider>()?
            .QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder: IShellFolderViewDual = background.cast()?;
        Ok((folder.Application()?.cast()?, hwnd as isize))
    }
}

fn verify_desktop(hwnd: isize) -> Result<(), String> {
    let mut desktop_pid = 0;
    let mut shell_pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd as _, &mut desktop_pid);
        GetWindowThreadProcessId(GetShellWindow(), &mut shell_pid);
        if desktop_pid == 0 || desktop_pid != shell_pid {
            return Err("Windows desktop unavailable.".into());
        }
        let process = own(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, shell_pid))?;
        let shell = query_token(process.as_raw_handle())?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0;
        if account_of(&shell)? != account()?
            || GetTokenInformation(
                shell.as_raw_handle(),
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            ) == 0
            || elevation.TokenIsElevated != 0
        {
            return Err("A standard Windows desktop for this account is required.".into());
        }
    }
    Ok(())
}

fn path_string(path: &Path) -> BSTR {
    BSTR::from_wide(&path.as_os_str().encode_wide().collect::<Vec<_>>())
}

// The path is always the running executable, never a WebView argument.
// ShellExecute reports dispatch only. The caller keeps the Guide listener
// until the standard process confirms its account, access and WebView.
pub(super) fn launch(parameters: &str, valid: impl Fn() -> bool) -> Result<(), String> {
    let _com = integration::apartment()?;
    let (shell, hwnd) = desktop().map_err(|e| format!("Windows desktop unavailable. {e}"))?;
    let image = env::current_exe().map_err(|e| e.to_string())?;
    let folder = image.parent().ok_or("Overlay folder unavailable.")?;
    let program = path_string(&image);
    let directory = VARIANT::from(path_string(folder));
    let args = VARIANT::from(parameters);
    let show = if cfg!(test) { SW_HIDE } else { SW_SHOWNORMAL };
    verify_desktop(hwnd)?;
    if !valid() {
        return Err("Session changed.".into());
    }
    unsafe {
        shell.ShellExecute(
            &program,
            &args,
            &directory,
            &VARIANT::from("open"),
            &VARIANT::from(show),
        )
    }
    .map_err(|e| format!("Windows could not start the standard overlay. {e}"))
}

#[test]
fn readiness_is_scoped_to_the_direction_and_request() {
    let mut req = Request {
        nonce: "a".repeat(32),
        monitor: 1,
        target: None,
        mode: Mode::Standard,
    };
    let standard = req.ready_signal(42);
    assert_eq!(standard, req.ready_signal(0));
    req.mode = Mode::GameAdmin;
    assert_ne!(standard, req.ready_signal(42));
    assert_ne!(req.ready_signal(42), req.ready_signal(43));
    req.mode = Mode::Standard;
    req.nonce = "b".repeat(32);
    assert_ne!(standard, req.ready_signal(0));
}

#[test]
#[ignore = "Requires an interactive Windows desktop. Launches only this hidden test executable"]
fn desktop_starts_a_standard_process() {
    // An exact test filter plus a unique skip filter carry the nonce without
    // inheriting environment variables from the calling process.
    let child = env::args().skip_while(|v| v != "--skip").nth(1);
    let nonce = child
        .clone()
        .unwrap_or_else(|| format!("{:032x}", windows_core::GUID::new().unwrap().to_u128()));
    assert!(nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()));
    let monitor = unsafe {
        MonitorFromPoint(
            windows_sys::Win32::Foundation::POINT::default(),
            MONITOR_DEFAULTTOPRIMARY,
        )
    };
    let req = Request {
        nonce,
        monitor: monitor as usize,
        target: None,
        mode: Mode::Standard,
    };
    let done = event_name(&req.nonce, "test-complete", 0);
    let finish = event_name(&req.nonce, "test-finish", 0);
    if child.is_some() {
        assert_eq!(targets::own_elevation(), Some(false));
        let complete = create(&done).unwrap();
        assert!(wait_for_grant(&req, 8000));
        assert_ne!(unsafe { SetEvent(complete.as_raw_handle()) }, 0);
        let start = Instant::now();
        while !signalled(&finish) && start.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(10));
        }
        return;
    }

    let grant = create(&event_name(&req.nonce, &account().unwrap(), 0)).unwrap();
    let ack = create(&finish).unwrap();
    let ready = req.ready_signal(0);
    let args = format!(
        "--ignored --exact restart::standard::desktop_starts_a_standard_process --skip {}",
        req.nonce
    );
    assert_eq!(launch(&args, || false).unwrap_err(), "Session changed.");
    assert!(!signalled(&ready));
    launch(&args, || true).unwrap();
    let wait = |name: &[u16]| {
        let start = Instant::now();
        while !signalled(name) {
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "Missing standard process acknowledgement"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let replacement = Replacement {
        process: None,
        ready,
    };
    assert!(replacement.wait_for_ready(|| true));
    assert!(!signalled(&done));
    assert_ne!(unsafe { SetEvent(grant.as_raw_handle()) }, 0);
    wait(&done);
    assert_ne!(unsafe { SetEvent(ack.as_raw_handle()) }, 0);
    eprintln!("Desktop process verified standard access and received the same-account grant.");
}
