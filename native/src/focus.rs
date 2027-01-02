use super::*;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
};

static CLOSING: AtomicBool = AtomicBool::new(false);
static READY: AtomicU32 = AtomicU32::new(0);

pub(crate) mod content;
mod handoff;
pub mod recovery;
pub use handoff::{observe_pads, pause_polling, Handoff};

pub fn reset_navigation() {
    READY.store(0, Ordering::Release);
    DOCUMENT.store(0, Ordering::Release);
}

fn queue(window: HWND) -> Option<GUITHREADINFO> {
    unsafe {
        let thread = GetWindowThreadProcessId(window, null_mut());
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        (thread != 0 && GetGUIThreadInfo(thread, &mut info) != 0).then_some(info)
    }
}

pub(super) fn focused(h: HWND) -> bool {
    if h.is_null() {
        return false;
    }
    unsafe {
        GetForegroundWindow() == h
            && IsWindowVisible(h) != 0
            && queue(h).is_some_and(|q| {
                q.hwndActive == h && (q.hwndFocus == h || IsChild(h, q.hwndFocus) != 0)
            })
    }
}

// The first frame only snapshots DOM focus. Later focus and blur events
// must apply to the same opening, even while the native worker is waiting.
static DOCUMENT: AtomicU32 = AtomicU32::new(0);

#[tauri::command]
pub fn document_focus(token: u32, focused: bool) {
    if token != 0
        && desktop::GENERATION.load(Ordering::Acquire) == token
        && outside::panel_visible()
        && !closing()
    {
        DOCUMENT.store(if focused { token } else { 0 }, Ordering::Release);
    }
}

fn document_focused(token: u32) -> bool {
    DOCUMENT.load(Ordering::Acquire) == token
}

fn request_document_focus(window: &WebviewWindow, panel: usize, token: u32) {
    let _ = window.with_webview(move |view| {
        let panel = panel as HWND;
        let current = || {
            desktop::GENERATION.load(Ordering::Acquire) == token
                && !closing()
                && outside::panel_visible()
                && !switching_windows()
                && focused(panel)
        };
        if current() && !document_focused(token) {
            content::request(
                &view.controller(),
                panel,
                restart::returning_to_standard(),
                current,
            );
        }
    });
}

pub fn accepts_input(h: HWND) -> bool {
    let token = READY.load(Ordering::Acquire);
    token != 0
        && token == desktop::GENERATION.load(Ordering::Acquire)
        && !closing()
        && document_focused(token)
        && focused(h)
}

pub fn closing() -> bool {
    CLOSING.load(Ordering::Acquire)
}

// A background launcher can still own focus in its own input queue.
fn still_active(id: Identity) -> bool {
    let h = id.handle() as HWND;
    queue(h).is_some_and(|q| q.hwndActive == h && !q.hwndFocus.is_null())
}

fn fullscreen_launcher(process: &str, title: &str) -> bool {
    process.eq_ignore_ascii_case("Playnite.FullscreenApp.exe")
        || (game_session_overlay::targets::launcher_group(process) == Some("steam")
            && matches!(
                title.trim().to_ascii_lowercase().as_str(),
                "steam big picture mode" | "steam big picture" | "big picture mode" | "big picture"
            ))
}

// A fullscreen launcher can retain an active input queue after Windows has already
// activated a different process. Only repair this observed split state.
// Use a fresh thread with its own disposable window, never the WebView queue.
fn release_launcher(id: Identity, overlay: usize, token: u32) {
    std::thread::spawn(move || unsafe {
        let Some(target) = observe(id.handle()) else {
            return;
        };
        if target.identity != id || !fullscreen_launcher(&target.process, &target.title) {
            return;
        }
        let thread = GetWindowThreadProcessId(id.handle() as HWND, null_mut());
        let own = GetCurrentThreadId();
        if thread == 0 || thread == own {
            return;
        }
        let helper = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            windows_sys::w!("STATIC"),
            null_mut(),
            WS_POPUP,
            -32000,
            -32000,
            1,
            1,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if helper.is_null() {
            return;
        }
        if id.current()
            && still_active(id)
            && focused(overlay as HWND)
            && desktop::GENERATION.load(Ordering::Acquire) == token
            && !closing()
            && AttachThreadInput(own, thread, 1) != 0
        {
            // No allocation, sleeps or message pump while attached.
            if GetActiveWindow() == id.handle() as HWND
                && GetForegroundWindow() == overlay as HWND
                && desktop::GENERATION.load(Ordering::Acquire) == token
                && !closing()
            {
                SetActiveWindow(helper);
            }
            AttachThreadInput(own, thread, 0);
        }
        DestroyWindow(helper);
        log("launcher focus recovery finished");
    });
}

fn confirmed(web: bool, native: bool, previous_active: bool) -> bool {
    web && native && !previous_active
}

// Ignore incidental pointer motion and controller activity during game exit.
fn switching_windows() -> bool {
    [
        VK_TAB,
        VK_LWIN,
        VK_RWIN,
        VK_LBUTTON,
        VK_RBUTTON,
        VK_MBUTTON,
        VK_XBUTTON1,
        VK_XBUTTON2,
    ]
    .iter()
    .any(|key| unsafe { GetAsyncKeyState(*key as i32) < 0 })
}

// Recovering a split input queue suspends navigation. Only that launcher
// may trigger a refocus while input is suspended, even after a long session.
#[derive(Clone, Copy)]
struct LauncherWatch {
    deadline: Instant,
    target: Option<Identity>,
}

impl LauncherWatch {
    fn permits(self, target: Identity) -> bool {
        Instant::now() < self.deadline && self.target.is_none_or(|id| id == target)
    }
}

fn active_watch(
    opening: Option<LauncherWatch>,
    repair: Option<LauncherWatch>,
    navigation_ready: bool,
) -> Option<LauncherWatch> {
    if navigation_ready {
        opening
    } else {
        repair
    }
}

#[test]
fn late_queue_repair_can_refocus_while_navigation_is_suspended() {
    let expired = None;
    let repair = Some(LauncherWatch {
        deadline: Instant::now() + REPAIR_WINDOW,
        target: None,
    });
    assert!(active_watch(expired, repair, false).is_some());
    assert!(active_watch(expired, repair, true).is_none());
    assert!(active_watch(repair, None, false).is_none());
}

const OPENING_WATCH: Duration = Duration::from_secs(6);
const REPAIR_WINDOW: Duration = Duration::from_millis(600);

fn can_retry(from_pad: bool, switching: bool, age: Duration) -> bool {
    from_pad && !switching && age < OPENING_WATCH
}

#[test]
fn launcher_retry_respects_window_switches_and_deadline() {
    let late = Duration::from_secs(3);
    assert!(can_retry(true, false, late));
    assert!(!can_retry(true, true, late));
    assert!(!can_retry(false, false, late));
    assert!(!can_retry(true, false, Duration::from_secs(6)));
}

#[derive(PartialEq, Debug)]
enum LauncherAction {
    Refocus,
    Wait,
    Hide,
}

fn launcher_action(since_attempt: Option<Duration>) -> LauncherAction {
    match since_attempt {
        None => LauncherAction::Refocus,
        Some(age) if age < Duration::from_millis(250) => LauncherAction::Wait,
        Some(_) => LauncherAction::Hide,
    }
}

#[test]
fn persistent_launcher_activation_hides_instead_of_fighting_for_focus() {
    assert_eq!(launcher_action(None), LauncherAction::Refocus);
    assert_eq!(
        launcher_action(Some(Duration::from_millis(249))),
        LauncherAction::Wait
    );
    assert_eq!(
        launcher_action(Some(Duration::from_millis(250))),
        LauncherAction::Hide
    );
}

pub fn confirm(
    window: WebviewWindow,
    token: u32,
    web_focus: bool,
    mut opening_pad: Option<OpeningPad>,
) {
    document_focus(token, web_focus);
    let from_pad = opening_pad.is_some();
    let h = handle(&window) as usize;
    let previous = *PREV.lock().unwrap();
    std::thread::spawn(move || {
        let current = || desktop::GENERATION.load(Ordering::Acquire) == token && !closing();
        let our = h as HWND;

        // The launcher consuming pad input need not be the return window.
        // Discover once per opening. Only inspect its queue while we own focus.
        let launchers: Vec<_> = if flag("--demo") {
            Vec::new()
        } else {
            game_session_overlay::targets::discover()
                .unwrap_or_default()
                .into_iter()
                .filter(|t| !t.minimized && fullscreen_launcher(&t.process, &t.title))
                .map(|t| t.identity)
                .collect()
        };
        let start = Instant::now();
        let opening = LauncherWatch {
            deadline: start + OPENING_WATCH,
            target: None,
        };
        let mut retry = from_pad;
        let mut attempted: Option<Instant> = None;
        let mut attempts = 0;
        let mut requested = false;
        let mut ready = false;
        let mut repaired = Vec::new();
        let mut repair = None;
        while current() && attempts < 30 {
            if recovery::pending(token) {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let native = focused(our);
            let web_focus = document_focused(token);
            if !ready && !web_focus {
                if !requested && native && start.elapsed() >= Duration::from_millis(75) {
                    requested = true;
                    request_document_focus(&window, h, token);
                }
                // Preserve the document's initial grace period before offering
                // Guide recovery. A later DOM event can still enable navigation.
                if start.elapsed() < Duration::from_millis(500) {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
            }
            if (!native || !web_focus) && !ready && attempts >= 3 && opening_pad.is_some() {
                if let (Some(pad), Some(target)) = (opening_pad.take(), previous) {
                    if recovery::offer(&window, token, pad, target, web_focus) {
                        return;
                    }
                }
            }
            if retry && !can_retry(from_pad, switching_windows(), start.elapsed()) {
                log("launcher watch ended: window switch or deadline");
                retry = false;
            }
            if repair.is_some() && switching_windows() {
                repair = None;
            }
            let watch = active_watch(retry.then_some(opening), repair, ready);
            let foreground = if watch.is_some() && !native {
                unsafe { GetForegroundWindow() as usize }
            } else {
                0
            };
            let action = launcher_action(attempted.map(|t| t.elapsed()));
            if let Some(watch) = watch
                .filter(|_| foreground != 0 && foreground != h && action != LauncherAction::Wait)
            {
                if let Some(target) =
                    observe(foreground).filter(|t| fullscreen_launcher(&t.process, &t.title))
                {
                    if !watch.permits(target.identity) {
                        log("launcher changed or recovery expired");
                        break;
                    }
                    if action == LauncherAction::Hide {
                        break;
                    }
                    attempted = Some(Instant::now());
                    let panel = window.clone();
                    let _ = window.run_on_main_thread(move || {
                        if desktop::GENERATION.load(Ordering::Acquire) != token
                            || closing()
                            || !observe(foreground).is_some_and(|t| {
                                t.identity == target.identity
                                    && fullscreen_launcher(&t.process, &t.title)
                            })
                            || unsafe { GetForegroundWindow() as usize != foreground }
                            || switching_windows()
                            || !watch.permits(target.identity)
                        {
                            return;
                        }
                        if !recovery::pending(token) {
                            log("late launcher activation: requesting panel focus");
                            let _ = panel.set_focus();
                        }
                    });
                } else {
                    log("launcher watch ended: other foreground window");
                    retry = false;
                    repair = None;
                }
            }
            let conflict = if native {
                launchers
                    .iter()
                    .copied()
                    .find(|id| still_active(*id) && id.current())
            } else {
                None
            };
            if ready && conflict.is_none() {
                if launchers.is_empty() && !retry {
                    return;
                }
                std::thread::sleep(Duration::from_millis(if retry { 16 } else { 100 }));
                continue;
            }
            if ready {
                if READY
                    .compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                {
                    return;
                }
                log("launcher queue active while panel focused");
                ready = false;
            }
            if confirmed(
                web_focus,
                native,
                conflict.is_some() || previous.is_some_and(still_active),
            ) {
                if !current() {
                    return;
                }
                opening_pad = None;
                repair = None;
                READY.store(token, Ordering::Release);
                log("focus confirmed: native, webview and previous window");
                if from_pad {
                    let _ = window.eval(format!("window.nativeFocusConfirmed({token})"));
                }
                if launchers.is_empty() && !retry {
                    return;
                }
                ready = true;
                attempts = 0;
                continue;
            }
            if attempts >= 4 && web_focus {
                if let Some(id) = conflict.filter(|id| !repaired.contains(id)) {
                    repaired.push(id);
                    log(if Some(id) == previous {
                        "recovering previous launcher queue"
                    } else {
                        "recovering background launcher queue"
                    });
                    if from_pad && !switching_windows() {
                        repair = Some(LauncherWatch {
                            deadline: Instant::now() + REPAIR_WINDOW,
                            target: Some(id),
                        });
                    }
                    release_launcher(id, h, token);
                }
            }
            attempts += 1;
            std::thread::sleep(Duration::from_millis(20));
        }
        if current() {
            READY
                .compare_exchange(token, 0, Ordering::AcqRel, Ordering::Acquire)
                .ok();
            if from_pad && recovery::launcher_offer(&window, token) && !current() {
                return;
            }
            log(&format!(
                "focus not confirmed native={} web={} previous_active={}",
                focused(our),
                document_focused(token),
                previous.is_some_and(still_active)
            ));
            let _ = window.clone().run_on_main_thread(move || {
                if desktop::GENERATION.load(Ordering::Acquire) == token {
                    dismiss(window, "focus not confirmed")
                }
            });
        }
    });
}

// Never wait on the dispatcher.
pub fn dismiss(window: WebviewWindow, reason: &'static str) {
    dismiss_to(window, AfterHide::Return(reason))
}
pub fn dismiss_with_shortcut(
    window: WebviewWindow,
    id: Identity,
    binding: shortcuts::SessionShortcut,
) {
    dismiss_to(window, AfterHide::Shortcut(id, binding))
}
pub fn exit_after_release(window: WebviewWindow) {
    dismiss_to(window, AfterHide::Exit)
}
pub fn dismiss_for_capture(window: WebviewWindow, request: captures::Request) {
    dismiss_to(window, AfterHide::Capture(request))
}
pub fn dismiss_to_type(window: WebviewWindow, text: shortcuts::Composition) {
    dismiss_to(window, AfterHide::Type(text))
}
pub fn dismiss_and_park(window: WebviewWindow) {
    dismiss_to(window, AfterHide::Park);
}
enum AfterHide {
    Park,
    Type(shortcuts::Composition),
    Return(&'static str),
    Shortcut(Identity, shortcuts::SessionShortcut),
    Exit,
    Capture(captures::Request),
}
fn dismiss_to(window: WebviewWindow, action: AfterHide) {
    if CLOSING.swap(true, Ordering::AcqRel) {
        return;
    }
    let reason = match &action {
        AfterHide::Return(reason) => *reason,
        AfterHide::Park => "park cursor",
        AfterHide::Type(_) => "on-screen keyboard",
        AfterHide::Capture(_) => "screenshot",
        AfterHide::Exit => "exit",
        AfterHide::Shortcut(_, shortcuts::SessionShortcut::Steam(_)) => "steam overlay",
        AfterHide::Shortcut(_, shortcuts::SessionShortcut::GameBar) => "game bar",
    };
    log(&format!(
        "closing={} reason={reason}",
        desktop::GENERATION.load(Ordering::Acquire)
    ));
    let mut handoff = Handoff::capture();
    reset_navigation();
    desktop::invalidate();
    let token = desktop::GENERATION.load(Ordering::Acquire);
    std::thread::spawn(move || {
        let released = handoff.wait_for_release(token, None);
        let _ = window.clone().run_on_main_thread(move || {
            if desktop::GENERATION.load(Ordering::Acquire) == token {
                let released = released && handoff.current();
                if !released {
                    PREV.lock().unwrap().take();
                    log("input release cancelled or timed out");
                }
                let app = window.app_handle().clone();
                super::finish_hide(window, released && matches!(action, AfterHide::Park));
                if matches!(action, AfterHide::Exit) {
                    app.exit(0);
                }
                if let AfterHide::Capture(request) = action {
                    request.finish(token, released);
                } else if let AfterHide::Type(text) = action {
                    if released {
                        std::thread::spawn(move || text.deliver(token, handoff));
                    }
                } else if let AfterHide::Shortcut(id, binding) = action {
                    if released {
                        std::thread::spawn(move || {
                            if let Err(e) = binding.deliver(id, token, handoff) {
                                log(&e)
                            }
                        });
                    }
                }
            }
            CLOSING.store(false, Ordering::Release);
        });
    });
}

#[test]
fn foreground_alone_cannot_enable_navigation() {
    assert!(!confirmed(true, true, true));
    assert!(!confirmed(false, true, false));
    assert!(!confirmed(true, false, false));
    assert!(confirmed(true, true, false));
}

#[test]
fn a_missing_owner_cannot_authorize_dispatch() {
    assert!(!focused(std::ptr::null_mut()));
}

#[test]
fn focus_recovery_only_targets_known_fullscreen_launchers() {
    assert!(fullscreen_launcher(
        "SteamWebHelper.exe",
        "Steam Big Picture Mode"
    ));
    assert!(fullscreen_launcher("Playnite.FullscreenApp.exe", ""));
    assert!(!fullscreen_launcher("steamwebhelper.exe", "Steam"));
    assert!(!fullscreen_launcher("Game.exe", "Steam Big Picture Mode"));
    assert!(!fullscreen_launcher("Playnite.DesktopApp.exe", "Playnite"));
}
