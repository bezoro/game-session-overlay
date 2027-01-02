//! Consent-based host replacement. Each side owns its own event. The other
//! side only observes it, including when crossing the integrity boundary.
//! No action or command line supplied by the WebView is forwarded.
mod standard;
use super::*;
use game_session_overlay::targets;
use std::os::windows::{
    ffi::OsStrExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Security::{GetTokenInformation, TOKEN_QUERY},
    System::Threading::*,
    UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
};

static BUSY: AtomicBool = AtomicBool::new(false);
static CHILD: OnceLock<Request> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Standard,
    GameAdmin,
    GuideAdmin,
}

struct Request {
    nonce: String,
    monitor: usize,
    target: Option<String>,
    mode: Mode,
}

fn parse(args: &[String]) -> Option<Request> {
    let [nonce, mode, display, window, ..] = args else {
        return None;
    };
    if nonce.len() != 32 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mode = match mode.as_str() {
        "admin" if window != "-" => Mode::GameAdmin,
        "guide-admin" => Mode::GuideAdmin,
        "standard" => Mode::Standard,
        _ => return None,
    };
    Some(Request {
        nonce: nonce.clone(),
        mode,
        monitor: display.parse().ok()?,
        target: (window != "-").then(|| window.clone()),
    })
}

fn event_name(nonce: &str, stage: &str, id: u32) -> Vec<u16> {
    format!(r"Local\Bezoro.GameSessionOverlay.Transfer.{nonce}.{stage}.{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

fn own(raw: HANDLE) -> Result<OwnedHandle, String> {
    if raw.is_null() {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }
}

fn create(name: &[u16]) -> Result<OwnedHandle, String> {
    unsafe {
        let event = CreateEventW(null_mut(), 1, 0, name.as_ptr());
        let exists = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = own(event)?;
        if exists {
            return Err("Restart already in progress.".into());
        }
        Ok(handle)
    }
}

fn signalled(name: &[u16]) -> bool {
    unsafe {
        own(OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()))
            .is_ok_and(|e| WaitForSingleObject(e.as_raw_handle(), 0) == WAIT_OBJECT_0)
    }
}

fn lookup(id: &str) -> Option<targets::Target> {
    let hwnd = usize::from_str_radix(id.split('-').next()?, 16).ok()?;
    observe(hwnd).filter(|t| t.id == id)
}

impl Mode {
    fn guide(elevated: bool, game: Option<Identity>) -> Self {
        if elevated {
            Self::Standard
        } else if game.is_some() {
            Self::GameAdmin
        } else {
            Self::GuideAdmin
        }
    }
}

impl Request {
    fn valid(&self) -> bool {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(self.monitor as HMONITOR, &mut info) } == 0 {
            return false;
        }
        self.mode != Mode::GameAdmin
            || self.target.as_deref().and_then(lookup).is_some_and(|t| {
                t.elevated == Some(true)
                    && !targets::launcher(&t.process)
                    && !t.process.eq_ignore_ascii_case("explorer.exe")
            })
    }

    // RunAs returns a process handle. Desktop automation does not. In both
    // directions the request has its own nonce and account-scoped grant.
    fn ready_signal(&self, pid: u32) -> Vec<u16> {
        if self.mode != Mode::Standard {
            event_name(&self.nonce, "ready", pid)
        } else {
            event_name(&self.nonce, "standard-ready", 0)
        }
    }

    fn parameters(&self) -> String {
        let mode = match self.mode {
            Mode::Standard => "standard",
            Mode::GameAdmin => "admin",
            Mode::GuideAdmin => "guide-admin",
        };
        let target = self.target.as_deref().unwrap_or("-");
        let mut args = format!("--handoff {} {mode} {} {target}", self.nonce, self.monitor);
        for option in ["--guide", "--diagnostics", "--blur"] {
            if flag(option) {
                args.push(' ');
                args.push_str(option)
            }
        }
        args
    }
}

// A credential prompt can select a different Windows account. Derive the
// rendezvous namespace independently on each side so that cannot complete.
fn account() -> Result<String, String> {
    account_of(&query_token(unsafe { GetCurrentProcess() })?)
}

fn query_token(process: HANDLE) -> Result<OwnedHandle, String> {
    let mut raw = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return Err("Cannot read Windows identity.".into());
    }
    own(raw)
}

fn account_of(token: &OwnedHandle) -> Result<String, String> {
    use windows_sys::Win32::Security::{GetLengthSid, TokenUser, TOKEN_USER};
    unsafe {
        let mut data = [0usize; 64];
        let mut written = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut written,
        ) == 0
        {
            return Err("Cannot verify Windows identity.".into());
        }
        let sid = (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let bytes = std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize);
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
}

pub fn prepare_child() -> bool {
    let args: Vec<_> = env::args().skip(2).collect();
    let Some(req) = parse(&args) else {
        return false;
    };
    if targets::own_elevation() != Some(req.mode != Mode::Standard) || !req.valid() {
        return false;
    }
    CHILD.set(req).is_ok()
}

pub fn returning_to_standard() -> bool {
    CHILD
        .get()
        .is_some_and(|request| request.mode == Mode::Standard)
}

pub fn destination() -> Option<Destination> {
    let req = CHILD.get()?;
    Some(Destination::Handoff {
        monitor: req.monitor,
        target: req.target.as_deref().and_then(lookup).map(|t| t.identity),
    })
}

// Called only in the replacement, before starting input listeners.
pub fn accept() -> bool {
    let Some(req) = CHILD.get() else { return false };
    if !wait_for_grant(req, 20_000) {
        return false;
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(Some(owner)) = instance::Activation::claim(true) {
            return ACTIVATION.set(owner).is_ok();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

// A ready signal alone never authorizes an input listener. The replacement
// must observe its own account's grant and then acquire the singleton above.
fn wait_for_grant(req: &Request, timeout_ms: u32) -> bool {
    let Ok(user) = account() else { return false };
    let name = event_name(&req.nonce, &user, 0);
    let Ok(grant) = own(unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) })
    else {
        return false;
    };
    let Ok(ready) = create(&req.ready_signal(std::process::id())) else {
        return false;
    };
    if !req.valid() || unsafe { SetEvent(ready.as_raw_handle()) } == 0 {
        return false;
    }
    unsafe { WaitForSingleObject(grant.as_raw_handle(), timeout_ms) == WAIT_OBJECT_0 }
}

struct Replacement {
    // RunAs supplies a process handle for early failure detection. The
    // desktop shell only confirms that it received the launch request.
    process: Option<OwnedHandle>,
    ready: Vec<u16>,
}

impl Replacement {
    fn start(req: &Request, valid: impl Fn() -> bool) -> Result<Self, String> {
        if req.mode == Mode::Standard {
            standard::launch(&req.parameters(), valid)?;
            return Ok(Self {
                process: None,
                ready: req.ready_signal(0),
            });
        }
        let path = env::current_exe().map_err(|e| e.to_string())?;
        let image: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let args: Vec<u16> = req.parameters().encode_utf16().chain([0]).collect();
        let mut call = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as _,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: windows_sys::w!("runas"),
            lpFile: image.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        if !valid() {
            return Err("Session changed.".into());
        }
        if unsafe { ShellExecuteExW(&mut call) } == 0 {
            let code = unsafe { GetLastError() };
            log(&format!(
                "restart administrator request failed win32={code}"
            ));
            return Err(std::io::Error::from_raw_os_error(code as i32).to_string());
        }
        let process = own(call.hProcess)?;
        let pid = unsafe { GetProcessId(process.as_raw_handle()) };
        if pid == 0 {
            return Err("Cannot identify replacement overlay.".into());
        }
        Ok(Self {
            process: Some(process),
            ready: req.ready_signal(pid),
        })
    }

    fn wait_for_ready(&self, valid: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while valid() && start.elapsed() < Duration::from_secs(15) {
            if let Some(child) = &self.process {
                if unsafe { WaitForSingleObject(child.as_raw_handle(), 50) } != WAIT_TIMEOUT {
                    return false;
                }
            } else {
                std::thread::sleep(Duration::from_millis(50));
            }
            if signalled(&self.ready) {
                return true;
            }
        }
        false
    }
}

use focus::recovery::GuideOwner;

enum Origin {
    Panel(Option<String>),
    HeldGuide(GuideOwner),
}

pub(super) fn busy() -> bool {
    BUSY.load(Ordering::Acquire)
}

// Only the native input reader can authorize this path. Never allow a
// WebView command to select a different focus owner for the restart.
pub(super) fn from_guide(
    window: WebviewWindow,
    token: u32,
    owner: GuideOwner,
    handoff: focus::Handoff,
) -> Result<(), String> {
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("Restart already pending.".into());
    }
    let result = transfer(window, token, Origin::HeldGuide(owner), handoff);
    if result.is_err() {
        BUSY.store(false, Ordering::Release);
    }
    result
}

fn transfer(
    window: WebviewWindow,
    token: u32,
    origin: Origin,
    handoff: focus::Handoff,
) -> Result<(), String> {
    let owner = handle(&window);
    let valid = || {
        handoff.current()
            && desktop::GENERATION.load(Ordering::Acquire) == token
            && !focus::closing()
            && unsafe { IsWindowVisible(owner) != 0 }
    };
    let authorized = || match &origin {
        Origin::Panel(_) => focus::accepts_input(owner),
        Origin::HeldGuide(source) => source.current(owner),
    };
    if !valid() || flag("--demo") || !authorized() {
        return Err("Session changed.".into());
    }
    let previous = || {
        PREV.lock()
            .unwrap()
            .filter(|id| id.current())
            .map(Identity::key)
    };
    let (mode, target) = match &origin {
        Origin::Panel(Some(key)) => (Mode::GameAdmin, Some(lookup(key).ok_or("Game closed.")?.id)),
        Origin::Panel(None) => (Mode::Standard, previous()),
        Origin::HeldGuide(source) => (
            Mode::guide(source.elevated, source.game),
            source.game.map(Identity::key).or_else(previous),
        ),
    };
    if targets::own_elevation() != Some(mode == Mode::Standard) {
        return Err("Cannot confirm current privileges.".into());
    }
    let req = Request {
        nonce: format!(
            "{:032x}",
            windows_core::GUID::new()
                .map_err(|e| e.to_string())?
                .to_u128()
        ),
        mode,
        target,
        monitor: unsafe { MonitorFromWindow(owner, MONITOR_DEFAULTTONULL) } as usize,
    };
    let grant = create(&event_name(&req.nonce, &account()?, 0))?;
    // A native Guide hold has already consumed the physical press. Waiting
    // for its release here would block completion and re-arm the shortcut.
    if matches!(origin, Origin::Panel(_)) {
        handoff.before_switch(token, owner as usize)?;
    }
    if !req.valid() || !valid() || !authorized() {
        return Err("Game or display changed.".into());
    }
    log(if mode != Mode::Standard {
        "restart requesting administrator"
    } else {
        "restart requesting standard desktop"
    });
    let child = Replacement::start(&req, || req.valid() && valid() && authorized())?;
    log("restart waiting for replacement");
    if !child.wait_for_ready(valid) || !req.valid() || !valid() {
        log("restart replacement not ready or session changed");
        return Err("Restart cancelled. This overlay is still running.".into());
    }
    if unsafe { SetEvent(grant.as_raw_handle()) } == 0 {
        return Err("Could not confirm restart. This overlay is still running.".into());
    }
    log("restart granted");
    window.app_handle().exit(0);
    Ok(())
}

#[tauri::command]
pub async fn change_access(
    window: WebviewWindow,
    token: u32,
    id: Option<String>,
) -> Result<(), String> {
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("Restart already pending.".into());
    }
    let handoff = focus::Handoff::capture();
    // Explorer desktop automation needs a dedicated STA. A runtime worker
    // can already be initialized for a different COM apartment.
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    let worker = std::thread::Builder::new().spawn(move || {
        let result = transfer(window, token, Origin::Panel(id), handoff);
        let _ = tx.blocking_send(result);
    });
    let result = if worker.is_ok() {
        rx.recv()
            .await
            .unwrap_or_else(|| Err("Restart worker stopped.".into()))
    } else {
        Err("Restart worker unavailable.".into())
    };
    if result.is_err() {
        log("access change cancelled or failed");
        BUSY.store(false, Ordering::Release);
    }
    result
}

#[test]
fn guide_round_trip_does_not_require_an_elevated_game() {
    for (elevated, mode) in [(false, Mode::GuideAdmin), (true, Mode::Standard)] {
        let req = Request {
            nonce: "b".repeat(32),
            monitor: 1,
            target: None,
            mode: Mode::guide(elevated, None),
        };
        let args: Vec<_> = req
            .parameters()
            .split_whitespace()
            .skip(1)
            .map(String::from)
            .collect();
        assert_eq!(parse(&args).unwrap().mode, mode);
    }
}

#[test]
fn malformed_handoffs_never_start_a_host() {
    let mut args = vec!["a".repeat(32), "standard".into(), "1".into(), "-".into()];
    assert_eq!(parse(&args).unwrap().mode, Mode::Standard);
    args[1] = "guide-admin".into();
    assert_eq!(parse(&args).unwrap().mode, Mode::GuideAdmin);
    args[1] = "admin".into();
    assert!(parse(&args).is_none());
    args[3] = "a-1-b-3".into();
    assert_eq!(parse(&args).unwrap().mode, Mode::GameAdmin);
    args[0] = "invalid".into();
    assert!(parse(&args).is_none());
    assert!(parse(&[]).is_none());
}

#[test]
fn transfer_signals_are_one_shot_and_scoped_to_the_user_and_attempt() {
    let nonce = windows_core::GUID::new().unwrap().to_u128().to_string();
    let name = event_name(&nonce, &account().unwrap(), 0);
    let grant = create(&name).unwrap();
    assert!(create(&name).is_err());
    assert!(!signalled(&name));
    assert_ne!(unsafe { SetEvent(grant.as_raw_handle()) }, 0);
    assert!(signalled(&name));
    assert!(!signalled(&event_name(&nonce, "another-account", 0)));
    drop(grant);
    assert!(!signalled(&name));
}

#[test]
fn restart_requires_a_live_grant_across_processes() {
    use std::{os::windows::process::CommandExt, process::Command};
    const KEY: &str = "GSO_TEST_RESTART_NONCE";
    if let Ok(nonce) = env::var(KEY) {
        // Only exercise the named event rendezvous. Do not start the host,
        // request a different token, or acquire the user's Guide listener.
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
        let expected = env::var_os("GSO_TEST_GRANT").is_some();
        assert_eq!(
            wait_for_grant(&req, if expected { 5000 } else { 600 }),
            expected
        );
        return;
    }
    for allow in [false, true] {
        let nonce = format!("{:032x}", windows_core::GUID::new().unwrap().to_u128());
        let grant = create(&event_name(&nonce, &account().unwrap(), 0)).unwrap();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "restart::restart_requires_a_live_grant_across_processes",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .env(KEY, &nonce)
            .env_remove("GSO_TEST_GRANT");
        if allow {
            command.env("GSO_TEST_GRANT", "1");
        }
        let mut child = command.spawn().unwrap();
        let ready = event_name(&nonce, "standard-ready", 0);
        let start = Instant::now();
        while !signalled(&ready) {
            assert!(
                child.try_wait().unwrap().is_none(),
                "replacement never reported readiness"
            );
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        if allow {
            assert_ne!(unsafe { SetEvent(grant.as_raw_handle()) }, 0);
        }
        assert!(child.wait().unwrap().success());
        assert!(!signalled(&ready));
    }
}
