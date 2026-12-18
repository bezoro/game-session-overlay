use super::*;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
};

static CLOSING: AtomicBool = AtomicBool::new(false);
static READY: AtomicU32 = AtomicU32::new(0);

static SESSION_PADS: AtomicU32 = AtomicU32::new(0);

pub fn start_session(opening_pad: Option<u32>) {
    begin();
    SESSION_PADS.store(opening_pad.map_or(0, |index| 1 << index), Ordering::Release);
}

pub fn observe_slot(index: u32) {
    SESSION_PADS.fetch_or(1 << index, Ordering::AcqRel);
}

fn begin() {
    READY.store(0, Ordering::Release);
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

fn focused(h: HWND) -> bool {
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

pub fn accepts_input(h: HWND) -> bool {
    let token = READY.load(Ordering::Acquire);
    token != 0 && token == desktop::GENERATION.load(Ordering::Acquire) && !closing() && focused(h)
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

fn can_retry(from_pad: bool, switching: bool, age: Duration) -> bool {
    from_pad && !switching && age < Duration::from_secs(6)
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

pub fn confirm(window: WebviewWindow, token: u32, web_focus: bool, from_pad: bool) {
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
        let mut retry = from_pad;
        let mut attempted: Option<Instant> = None;
        let mut attempts = 0;
        let mut ready = false;
        let mut repaired = Vec::new();
        while current() && attempts < 30 {
            let native = focused(our);
            if retry && !can_retry(from_pad, switching_windows(), start.elapsed()) {
                log("launcher watch ended: window switch or deadline");
                retry = false;
            }
            let foreground = if retry && !native {
                unsafe { GetForegroundWindow() as usize }
            } else {
                0
            };
            let action = launcher_action(attempted.map(|t| t.elapsed()));
            if ready && foreground != 0 && foreground != h && action != LauncherAction::Wait {
                if let Some(target) =
                    observe(foreground).filter(|t| fullscreen_launcher(&t.process, &t.title))
                {
                    if action == LauncherAction::Refocus {
                        attempted = Some(Instant::now());
                    } else {
                        retry = false;
                    }
                    let panel = window.clone();
                    let _ = window.run_on_main_thread(move || {
                        if desktop::GENERATION.load(Ordering::Acquire) != token
                            || closing()
                            || !observe(foreground).is_some_and(|t| {
                                t.identity == target.identity
                                    && fullscreen_launcher(&t.process, &t.title)
                            })
                            || unsafe { GetForegroundWindow() as usize != foreground }
                            || !can_retry(from_pad, switching_windows(), start.elapsed())
                        {
                            return;
                        }
                        if action == LauncherAction::Refocus {
                            log("late launcher activation: requesting panel focus");
                            let _ = panel.set_focus();
                        } else {
                            // The launcher already has input. Hide without handing off
                            // to a stale game window or waiting for its buttons.
                            log("launcher retained foreground: hiding panel");
                            begin();
                            desktop::invalidate();
                            PREV.lock().unwrap().take();
                            super::finish_hide(panel, false);
                        }
                    });
                } else {
                    log("launcher watch ended: other foreground window");
                    retry = false;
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
                READY.store(token, Ordering::Release);
                log("focus confirmed: native, webview and previous window");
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
                    release_launcher(id, h, token);
                }
            }
            attempts += 1;
            std::thread::sleep(Duration::from_millis(20));
        }
        if current() {
            log(&format!(
                "focus not confirmed native={} web={} previous_active={}",
                focused(our),
                web_focus,
                previous.is_some_and(still_active)
            ));
            let _ = window.clone().run_on_main_thread(move || {
                if desktop::GENERATION.load(Ordering::Acquire) == token {
                    super::conceal(window)
                }
            });
        }
    });
}

fn neutral(pad: XINPUT_GAMEPAD) -> bool {
    pad.wButtons == 0
        && pad.bLeftTrigger < 30
        && pad.bRightTrigger < 30
        && [pad.sThumbLX, pad.sThumbLY, pad.sThumbRX, pad.sThumbRY]
            .into_iter()
            .all(|v| v.unsigned_abs() < 12000)
}

// A destination can sample the release later than our XInput reader. Keep
// focus through a continuous quiet interval, restarting it on renewed input.
const QUIET: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Release {
    since: Option<Duration>,
}
impl Release {
    fn sample(&mut self, elapsed: Duration, clear: bool) -> bool {
        if !clear {
            self.since = None;
            return false;
        }
        elapsed.saturating_sub(*self.since.get_or_insert(elapsed)) >= QUIET
    }
}

fn quiet_keyboard() -> bool {
    // Include native button activation (Space) and the Steam shortcut (Y).
    [VK_RETURN, VK_ESCAPE, VK_SPACE, VK_X, VK_Y]
        .iter()
        .all(|key| unsafe { GetAsyncKeyState(*key as i32) >= 0 })
}

fn sample_pads(
    required: &mut u32,
    mut read: impl FnMut(u32) -> Result<Option<XINPUT_GAMEPAD>, ()>,
) -> Result<bool, ()> {
    let mut quiet = true;
    for index in 0..4 {
        match read(index)? {
            Some(pad) => {
                *required |= 1 << index;
                quiet &= neutral(pad);
            }
            None if *required & (1 << index) != 0 => return Err(()),
            None => {}
        }
    }
    Ok(quiet)
}

fn read_pad(index: u32) -> Result<Option<XINPUT_GAMEPAD>, ()> {
    let mut state = XINPUT_STATE::default();
    match unsafe { XInputGetState(index, &mut state) } {
        0 => Ok(Some(state.Gamepad)),
        windows_sys::Win32::Foundation::ERROR_DEVICE_NOT_CONNECTED => Ok(None),
        _ => Err(()),
    }
}

#[test]
fn disconnect_cannot_complete_a_handoff() {
    let mut required = 0;
    assert_eq!(sample_pads(&mut required, |_| Ok(None)), Ok(true));
    assert_eq!(
        sample_pads(
            &mut required,
            |i| Ok((i == 2).then(XINPUT_GAMEPAD::default))
        ),
        Ok(true)
    );
    assert_eq!(sample_pads(&mut required, |_| Ok(None)), Err(()));
    assert_eq!(sample_pads(&mut required, |_| Err(())), Err(()));
}

// Workers only. Never launch or restore an application before this completes.
fn wait_for_release(token: u32, owner: Option<usize>) -> bool {
    let start = Instant::now();
    let mut release = Release::default();
    let mut required = SESSION_PADS.load(Ordering::Acquire);
    while start.elapsed() < Duration::from_secs(3) {
        if desktop::GENERATION.load(Ordering::Acquire) != token
            || owner.is_some_and(|h| !focused(h as HWND))
        {
            return false;
        }
        let Ok(quiet) = sample_pads(&mut required, read_pad) else {
            return false;
        };
        if release.sample(start.elapsed(), quiet_keyboard() && quiet) {
            log(&format!(
                "input neutral before handoff wait_ms={}",
                start.elapsed().as_millis()
            ));
            return true;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    false
}

pub fn before_switch(token: u32, owner: usize) -> Result<(), String> {
    if wait_for_release(token, Some(owner)) {
        Ok(())
    } else {
        Err("Switch cancelled. Release the keys and controller buttons and try again.".into())
    }
}

// Never wait on the dispatcher.
pub fn dismiss(window: WebviewWindow) {
    dismiss_to(window, AfterHide::Return)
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
    Return,
    Shortcut(Identity, shortcuts::SessionShortcut),
    Exit,
    Capture(captures::Request),
}
fn dismiss_to(window: WebviewWindow, action: AfterHide) {
    if CLOSING.swap(true, Ordering::AcqRel) {
        return;
    }
    begin();
    desktop::invalidate();
    let token = desktop::GENERATION.load(Ordering::Acquire);
    std::thread::spawn(move || {
        let released = wait_for_release(token, None);
        let _ = window.clone().run_on_main_thread(move || {
            if desktop::GENERATION.load(Ordering::Acquire) == token {
                if !released {
                    PREV.lock().unwrap().take();
                    log("release timeout");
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
                        std::thread::spawn(move || text.deliver(token));
                    }
                } else if let AfterHide::Shortcut(id, binding) = action {
                    if released {
                        std::thread::spawn(move || {
                            if let Err(e) = binding.deliver(id, token) {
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
fn requires_released_buttons_triggers_and_sticks() {
    let mut pad = XINPUT_GAMEPAD::default();
    assert!(neutral(pad));
    pad.wButtons = 8192;
    assert!(!neutral(pad));
    pad.wButtons = 0;
    pad.sThumbLX = i16::MIN;
    assert!(!neutral(pad));
    pad.sThumbLX = 0;
    pad.bLeftTrigger = 180;
    assert!(!neutral(pad));
}

#[test]
fn foreground_alone_cannot_enable_navigation() {
    assert!(!confirmed(true, true, true));
    assert!(!confirmed(false, true, false));
    assert!(!confirmed(true, false, false));
    assert!(confirmed(true, true, false));
}

#[test]
fn shortcut_handoff_requires_continuous_release() {
    let mut release = Release::default();
    for ms in [0, 16, 120, 500] {
        assert!(!release.sample(Duration::from_millis(ms), false));
    }
    for ms in [510, 526, 600] {
        assert!(!release.sample(Duration::from_millis(ms), true));
    }
    assert!(!release.sample(Duration::from_millis(610), false));
    assert!(!release.sample(Duration::from_millis(620), true));
    assert!(!release.sample(Duration::from_millis(739), true));
    assert!(release.sample(Duration::from_millis(740), true));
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
