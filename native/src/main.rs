#![windows_subsystem = "windows"]
mod artwork;
mod automation;
mod battery;
mod captures;
mod cursor;
mod desktop;
mod diagnostics;
mod display;
mod documents;
mod elevation;
mod focus;
mod installation;
mod instance;
mod integration;
mod outside;
mod playnite;
mod pointer;
mod restart;
mod shortcuts;
mod sounds;
mod steam;
mod themes;
mod updates;
#[cfg(test)]
mod webview_check;
use diagnostics::log;
use game_session_overlay::targets::{observe, Identity};
use std::{
    env,
    fs::OpenOptions,
    io::Write,
    ptr::null_mut,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};
use windows_sys::Win32::{
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::*,
    UI::{
        Input::{KeyboardAndMouse::*, XboxController::*},
        WindowsAndMessaging::*,
    },
};
static ACTIVATION: OnceLock<instance::Activation> = OnceLock::new();
static PREV: Mutex<Option<Identity>> = Mutex::new(None);
struct OpeningPad {
    slot: u32,
    connection: focus::Handoff,
}
struct Opening {
    // Windows can move the HWND again during show/DPI changes. The first
    // profile layout must use the selected display until the frame arrives.
    monitor: usize,
    start: Instant,
    pad: Option<OpeningPad>,
}
static OPEN: Mutex<Option<Opening>> = Mutex::new(None);
#[cfg(test)]
fn live_steam_game() -> String {
    env::var("GSO_TEST_GAME_EXE").unwrap_or_else(|_| "MonsterHunterWilds.exe".to_owned())
}

fn flag(s: &str) -> bool {
    env::args().any(|a| a == s)
}
fn handle(w: &WebviewWindow) -> *mut std::ffi::c_void {
    w.hwnd().unwrap().0
}
fn pid(h: *mut std::ffi::c_void) -> u32 {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(h, &mut id);
        id
    }
}
fn budget(w: &WebviewWindow, low: bool) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, TrySuspendCompletedHandler};
    use windows_core::Interface;
    let _ = w.with_webview(move |view| unsafe {
        let Ok(core) = view.controller().CoreWebView2() else {
            return;
        };
        if let Ok(memory) = core.cast::<ICoreWebView2_19>() {
            let level = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = memory.SetMemoryUsageTargetLevel(level);
        }
        if let Ok(runtime) = core.cast::<ICoreWebView2_3>() {
            if low {
                let _ = view.controller().SetIsVisible(false);
                let handler = TrySuspendCompletedHandler::create(Box::new(|hr, ok| {
                    if flag("--verify") {
                        log(&format!("suspend={ok:?} hr={hr:?}"))
                    }
                    Ok(())
                }));
                if let Err(e) = runtime.TrySuspend(&handler) {
                    log(&format!("WebView suspension failed: {:?}", e.code()));
                }
            } else {
                let _ = runtime.Resume();
                let _ = view.controller().SetIsVisible(true);
            }
        }
    });
}
#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Placement {
    Primary,
    Game,
    Active,
    Priority(Vec<String>),
}

#[tauri::command]
async fn display_details(window: WebviewWindow) -> Result<Vec<display::hdr::Screen>, String> {
    let host = unsafe { MonitorFromWindow(handle(&window), MONITOR_DEFAULTTONULL) } as usize;
    tauri::async_runtime::spawn_blocking(move || display::hdr::snapshot(host))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn displays() -> Result<Vec<display::Display>, String> {
    tauri::async_runtime::spawn_blocking(display::for_settings)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Default)]
enum Destination {
    #[default]
    Foreground,
    Primary,
    Window(Identity),
    Monitor(usize),
    Handoff {
        monitor: usize,
        target: Option<Identity>,
    },
}

static PLACEMENT: Mutex<Placement> = Mutex::new(Placement::Primary);

#[tauri::command]
fn guide_display(placement: Placement) {
    *PLACEMENT.lock().unwrap() = placement;
}

#[tauri::command]
fn controller_cursor(window: WebviewWindow, hide: bool) {
    let active = unsafe {
        GetForegroundWindow() == handle(&window) && IsWindowVisible(handle(&window)) != 0
    };
    if hide && active {
        cursor::park(handle(&window));
    } else {
        cursor::restore();
    }
    let _ = window.set_cursor_visible(!(hide && active));
}
use windows_sys::Win32::Foundation::{HWND, RECT};

fn panel_bounds(r: RECT, right: bool) -> (i32, i32, i32, i32) {
    let width = r.right - r.left;
    let height = r.bottom - r.top;
    let pw = (height * 55 / 100).min(width * 96 / 100);
    let x = if right {
        r.right - pw - width / 50
    } else {
        r.left + width / 50
    };
    (x, r.top + height / 40, pw, height * 95 / 100)
}

fn place_panel(h: HWND, r: RECT, right: bool) -> Result<(), &'static str> {
    let desired = panel_bounds(r, right);
    let (x, y, w, height) = desired;
    // A monitor transition can synchronously apply Windows' suggested DPI rect.
    // Check physical pixels after the move and correct once before showing.
    unsafe {
        for attempt in 0..=2 {
            let mut actual = RECT::default();
            if GetWindowRect(h, &mut actual) == 0 {
                return Err("Panel bounds unavailable");
            }
            let bounds = (
                actual.left,
                actual.top,
                actual.right - actual.left,
                actual.bottom - actual.top,
            );
            if bounds == desired {
                log(&format!("panel={bounds:?} placement_passes={attempt}"));
                return Ok(());
            }
            if attempt == 2 || SetWindowPos(h, HWND_TOPMOST, x, y, w, height, SWP_NOACTIVATE) == 0 {
                break;
            }
        }
    }
    Err("Panel placement failed")
}

#[test]
fn panel_uses_physical_display_pixels() {
    let tv = RECT {
        left: 0,
        top: 0,
        right: 3840,
        bottom: 2160,
    };
    assert_eq!(panel_bounds(tv, false), (76, 54, 1188, 2052));
    assert_eq!(panel_bounds(tv, true), (2576, 54, 1188, 2052));
    assert_eq!(
        panel_bounds(
            RECT {
                left: -1920,
                top: 0,
                right: 0,
                bottom: 1080
            },
            false
        ),
        (-1882, 27, 594, 1026)
    );
}
#[test]
#[ignore = "Requires at least two connected displays with different DPI settings"]
fn hidden_panel_mixed_dpi() {
    let scales = exercise_hidden_panel();
    assert!(
        scales.len() >= 2,
        "Connect displays with different DPI settings"
    );
}

#[test]
#[ignore = "Requires an interactive Windows desktop"]
fn hidden_panel_desktop() {
    assert!(!exercise_hidden_panel().is_empty());
}

#[cfg(test)]
fn exercise_hidden_panel() -> std::collections::BTreeSet<u32> {
    use windows_sys::Win32::UI::HiDpi::*;
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(!old.is_null());
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            windows_sys::w!("STATIC"),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            100,
            100,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        assert!(!h.is_null());
        unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: isize) -> i32 {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            if GetMonitorInfoW(m, &mut info) != 0 {
                (*(data as *mut Vec<RECT>)).push(info.rcMonitor);
            }
            1
        }
        let mut screens = Vec::<RECT>::new();
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut screens as *mut _ as isize,
        );
        let mut scales = std::collections::BTreeSet::new();
        for r in screens.iter().chain(screens.iter().rev()) {
            for right in [false, true] {
                place_panel(h, *r, right).unwrap();
                assert_eq!(IsWindowVisible(h), 0);
            }
            let dpi = GetDpiForWindow(h);
            assert_ne!(dpi, 0);
            scales.insert(dpi);
            eprintln!("width={} dpi={}", r.right - r.left, dpi);
        }
        // Reproduce a late OS move between initial placement and profile layout.
        if screens.len() > 1 {
            let selected = MonitorFromRect(&screens[0], MONITOR_DEFAULTTONULL);
            for right in [false, true] {
                place_panel(h, screens[1], false).unwrap();
                assert_ne!(MonitorFromWindow(h, MONITOR_DEFAULTTONULL), selected);
                desktop::place_profile(h, Some(selected as usize), right).unwrap();
                assert_eq!(MonitorFromWindow(h, MONITOR_DEFAULTTONULL), selected);
                assert_eq!(IsWindowVisible(h), 0);
            }
        }
        DestroyWindow(h);
        SetThreadDpiAwarenessContext(old);
        scales
    }
}

fn open(
    w: &WebviewWindow,
    destination: Destination,
    source: &'static str,
    opening_pad: Option<OpeningPad>,
) {
    if focus::closing() {
        return;
    }
    focus::reset_navigation();
    let from_pad = opening_pad.is_some();
    desktop::invalidate();
    let generation = desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire);
    log(&format!("opening={generation} source={source}"));
    let start = Instant::now();
    let h = handle(w);
    let opening_monitor;
    unsafe {
        let foreground = GetForegroundWindow();
        // UAC or the outgoing host can own the foreground during a restart.
        // Resolve the return target before the first WebView session request.
        let previous = match destination {
            Destination::Handoff { target, .. } => target.filter(|id| id.current()),
            _ if !foreground.is_null()
                && foreground != h
                && pid(foreground) != std::process::id()
                && IsWindowVisible(foreground) != 0 =>
            {
                observe(foreground as usize).map(|t| {
                    log(&format!("previous elevated={:?}", t.elevated));
                    desktop::record_foreground(&t);
                    t.identity
                })
            }
            _ => None,
        };
        *PREV.lock().unwrap() = previous;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        let primary = || {
            MonitorFromPoint(
                windows_sys::Win32::Foundation::POINT::default(),
                MONITOR_DEFAULTTOPRIMARY,
            )
        };
        let monitor = match destination {
            _ if flag("--primary") => primary(),
            Destination::Primary => primary(),
            Destination::Monitor(handle)
            | Destination::Handoff {
                monitor: handle, ..
            } => handle as HMONITOR,
            Destination::Window(id) if id.current() => {
                MonitorFromWindow(id.handle() as *mut _, MONITOR_DEFAULTTOPRIMARY)
            }
            _ => MonitorFromWindow(foreground, MONITOR_DEFAULTTOPRIMARY),
        };
        let selected = if GetMonitorInfoW(monitor, &mut mi) != 0 {
            monitor
        } else {
            let fallback = primary();
            if GetMonitorInfoW(fallback, &mut mi) == 0 {
                log("monitor unavailable");
                return;
            }
            fallback
        };
        opening_monitor = selected as usize;
        let r = mi.rcMonitor;
        log(&format!(
            "monitor={},{} {}x{}",
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top
        ));
        if let Err(e) = place_panel(h, r, flag("--right")) {
            log(e);
            return;
        }
    }
    budget(w, false);
    if w.show().is_err() {
        log("Panel unavailable");
        return;
    }
    sounds::play(sounds::Cue::Open, 1);
    if w.set_focus().is_err() {
        log("window focus request failed");
    }
    *OPEN.lock().unwrap() = Some(Opening {
        monitor: opening_monitor,
        start,
        pad: opening_pad,
    });
    outside::visible(true);
    let pending_focus = from_pad && unsafe { GetForegroundWindow() != h };
    if w.eval(format!(
        "window.nativeShow({generation},{from_pad},{},{pending_focus})",
        automation::enabled()
    ))
    .is_err()
    {
        log("webview show request failed");
    }
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum HideInput {
    ControllerBack,
    Escape,
    Footer,
    OutsideClick,
    OutsideEscape,
}

#[tauri::command]
fn conceal(window: WebviewWindow, token: u32, input: HideInput) {
    if desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) != token {
        return;
    }
    focus::dismiss(
        window,
        match input {
            HideInput::ControllerBack => "controller back",
            HideInput::Escape => "escape",
            HideInput::Footer => "footer",
            HideInput::OutsideClick => "outside click",
            HideInput::OutsideEscape => "outside escape",
        },
    )
}
fn finish_hide(window: WebviewWindow, park_cursor: bool) {
    cursor::restore();
    let _ = window.set_cursor_visible(true);
    let h = handle(&window);
    let previous = PREV.lock().unwrap().take();
    let target = previous.map_or(0, Identity::handle);
    unsafe {
        let ours = GetForegroundWindow() == h;
        let t = target as *mut _;
        let valid = ours && previous.is_some_and(Identity::current);
        if valid {
            SetForegroundWindow(t);
        }
        outside::visible(false);
        let _ = window.hide();
        if IsWindowVisible(h) == 0 {
            sounds::play(sounds::Cue::Close, 1);
            // All close paths update the WebView only after Windows hides the panel.
            let _ = window.eval("window.nativeHidden?.()");
            budget(&window, true);
        }
        let after = GetForegroundWindow();
        if valid
            && after != t
            && (after.is_null() || after == h || pid(after) == std::process::id())
            && previous.is_some_and(Identity::current)
        {
            SetForegroundWindow(t);
        }
        let hidden = IsWindowVisible(h) == 0;
        let generation = desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire);
        std::thread::spawn(move || {
            // Observe delayed activation without retrying or logging application titles.
            let started = Instant::now();
            let outcome = loop {
                if generation != desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) {
                    break "superseded";
                }
                if !hidden {
                    break "still_visible";
                }
                if target == 0 {
                    break "no_return_target";
                }
                if GetForegroundWindow() as usize == target {
                    if let Some(t) = observe(target).filter(|t| Some(t.identity) == previous) {
                        if generation
                            == desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire)
                            && GetForegroundWindow() as usize == target
                        {
                            if park_cursor {
                                cursor::move_to_corner(t.identity, generation);
                            }
                            desktop::record_foreground(&t);
                            break "confirmed";
                        }
                    } else {
                        break "target_gone";
                    }
                }
                if started.elapsed() >= Duration::from_millis(500) {
                    break "other_foreground";
                }
                std::thread::sleep(Duration::from_millis(25));
            };
            log(&format!(
                "hidden={hidden} restored={} prior_focus={ours} outcome={outcome} elapsed_ms={}",
                outcome == "confirmed",
                started.elapsed().as_millis()
            ));
        });
    }
}
#[tauri::command]
fn quit(window: WebviewWindow) {
    focus::exit_after_release(window)
}
#[tauri::command]
fn frame(window: WebviewWindow, token: u32, web_focus: bool) {
    if token != desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    if let Some(Opening { start: t, pad, .. }) = OPEN.lock().unwrap().take() {
        focus::confirm(window.clone(), token, web_focus, pad);
        log(&format!(
            "frame_ms={} focused={} web_focus={}",
            t.elapsed().as_millis(),
            unsafe { GetForegroundWindow() == handle(&window) },
            web_focus
        ));
    }
}
fn toggle(
    w: &WebviewWindow,
    destination: Destination,
    source: &'static str,
    opening_pad: Option<OpeningPad>,
) {
    // A second release can be queued while the UI thread is still showing
    // the first panel. Never turn an outstanding open into a close or vice versa.
    let requested_from = opening_pad.as_ref().map(|_| outside::panel_visible());
    let window = w.clone();
    let _ = w.run_on_main_thread(move || {
        let Ok(visible) = window.is_visible() else {
            return;
        };
        if requested_from.is_some_and(|was_visible| visible != was_visible) {
            log("controller toggle ignored: panel already changed");
            return;
        }
        if visible {
            focus::dismiss(window, source)
        } else {
            open(&window, destination, source, opening_pad)
        }
    });
}
fn shortcuts(w: WebviewWindow) {
    unsafe {
        let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
        if RegisterHotKey(null_mut(), 1, mods, VK_F10 as _) == 0 {
            log("Shortcut unavailable");
            let _ = w.eval("alert('Ctrl+Alt+F10 unavailable · Alt+F4 to exit')");
        } else {
            log("Toggle hotkey registered");
        }
        if RegisterHotKey(null_mut(), 2, mods, VK_F11 as _) == 0 {
            log("Exit hotkey unavailable");
        }
        let mut msg = MSG::default();
        let mut outside = outside::Listener::start(handle(&w));
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if outside.process(&msg, &w) {
                continue;
            }
            if msg.message == WM_HOTKEY {
                if msg.wParam == 1 {
                    toggle(&w, Destination::Foreground, "hotkey", None)
                } else {
                    w.app_handle().exit(0);
                    break;
                }
            }
        }
    }
}
type Input = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
fn direction(g: XINPUT_GAMEPAD, deadzone: i16) -> &'static str {
    let b = g.wButtons;
    if b & 0xc000 == 0xc000 {
        return "F9";
    }
    if b & 1 != 0 || g.sThumbLY > deadzone {
        "ArrowUp"
    } else if b & 2 != 0 || g.sThumbLY < -deadzone {
        "ArrowDown"
    } else if b & 4 != 0 || g.sThumbLX < -deadzone {
        "ArrowLeft"
    } else if b & 8 != 0 || g.sThumbLX > deadzone {
        "ArrowRight"
    } else if b & 0x1000 != 0 {
        "Enter"
    } else if b & 0x2000 != 0 {
        "Escape"
    } else if b & 0x4000 != 0 {
        "x"
    } else if b & 0x8000 != 0 {
        "y"
    } else if b & 256 != 0 {
        "PageUp"
    } else if b & 512 != 0 {
        "PageDown"
    } else {
        ""
    }
}
// Report pressure in ten bands. A lower release threshold prevents
// jitter near the first band from generating repeated single taps.
fn pressure(left: u8, right: u8, previous: i32) -> i32 {
    let band = |value: u8, held: bool| {
        if value < if held { 20 } else { 30 } {
            0
        } else {
            1 + (i32::from(value).saturating_sub(30).max(0) * 9 / 225)
        }
    };
    match (band(left, previous < 0), band(right, previous > 0)) {
        (0, r) => r,
        (l, 0) => -l,
        _ => 0,
    }
}
#[test]
fn analog_trigger_bands() {
    assert_eq!(pressure(29, 0, 0), 0);
    assert_eq!(pressure(30, 0, 0), -1);
    assert_eq!(pressure(25, 0, -1), -1);
    assert_eq!(pressure(19, 0, -1), 0);
    assert_eq!(pressure(0, 255, 0), 10);
    assert_eq!(pressure(255, 255, 10), 0);
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum ActivationKey {
    #[default]
    Guide,
    Chord,
    Off,
}
#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Controls {
    key: ActivationKey,
    deadzone: i16,
    hold_ms: u16,
}
const DEFAULT_CONTROLS: Controls = Controls {
    key: ActivationKey::Guide,
    deadzone: 19000,
    hold_ms: 2000,
};
impl Default for Controls {
    fn default() -> Self {
        DEFAULT_CONTROLS
    }
}
static CONTROLS: Mutex<Controls> = Mutex::new(DEFAULT_CONTROLS);

#[tauri::command]
fn configure_controls(mut settings: Controls) -> bool {
    settings.deadzone = settings.deadzone.clamp(8000, 28000);
    settings.hold_ms = settings.hold_ms.clamp(500, 3000);
    *CONTROLS.lock().unwrap() = settings;
    flag("--guide") || installation::installed()
}

#[derive(Default)]
struct GuidePress {
    released: bool,
    started: Option<Instant>,
}

impl GuidePress {
    fn sample(&mut self, now: Instant, down: bool, hold_ms: u16) -> bool {
        if down {
            if self.released {
                self.started.get_or_insert(now);
            }
            return false;
        }
        self.released = true;
        self.started
            .take()
            .is_some_and(|start| now.duration_since(start) <= Duration::from_millis(hold_ms.into()))
    }
}

#[test]
fn guide_needs_a_fresh_short_press() {
    let mut press = GuidePress::default();
    let start = Instant::now();
    assert!(!press.sample(start, true, 2000));
    assert!(!press.sample(start, false, 2000));
    assert!(!press.sample(start, true, 2000));
    assert!(!press.sample(start + Duration::from_secs(3), false, 2000));
    assert!(!press.sample(start + Duration::from_secs(4), true, 2000));
    assert!(press.sample(start + Duration::from_secs(5), false, 2000));
    assert!(!press.sample(start + Duration::from_secs(5), false, 2000));
}

// Only the input reader writes this slot. Battery reads follow the same pad.
static ACTIVE_PAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(4);

#[derive(Default)]
struct Slot {
    connected: bool,
    neutral: bool,
    guide: GuidePress,
}

#[derive(Default)]
struct Pads {
    slots: [Slot; 4],
    last_activation: Option<Instant>,
    owner: Option<u32>,
    settings: Controls,
}

impl Pads {
    // Ignore the rest of this physical press, including any mirrored slot.
    // A replacement process also starts unarmed until it observes neutral.
    fn consume_hold(&mut self) {
        for slot in &mut self.slots {
            slot.guide = GuidePress::default();
        }
    }

    fn configure(&mut self, settings: Controls) {
        if self.settings != settings {
            self.settings = settings;
            for slot in &mut self.slots {
                slot.guide = GuidePress::default();
            }
        }
    }
    // A pad must first supply a neutral sample before a fresh input can take over.
    // A Guide release belongs only to the same continuously connected slot.
    fn sample(
        &mut self,
        now: Instant,
        states: &[Option<XINPUT_GAMEPAD>; 4],
        active: bool,
    ) -> (Option<u32>, bool, bool) {
        let mut guide = None;
        let mut activity = None;
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let Some(pad) = states[i] else {
                *slot = Slot::default();
                continue;
            };
            slot.connected = true;
            let mask = match self.settings.key {
                ActivationKey::Guide => 0x400,
                ActivationKey::Chord => XINPUT_GAMEPAD_BACK | XINPUT_GAMEPAD_START,
                ActivationKey::Off => 0,
            };
            let held = pad.wButtons & mask;
            let down = held != 0;
            // A partial chord neither arms nor completes a press.
            if mask != 0
                && (held == mask || !down)
                && slot.guide.sample(now, down, self.settings.hold_ms)
            {
                guide.get_or_insert(i as u32);
            }
            let quiet = direction(pad, self.settings.deadzone).is_empty()
                && pad.bLeftTrigger < 30
                && pad.bRightTrigger < 30
                && !down;
            if active && slot.neutral && !quiet && !down {
                activity.get_or_insert(i as u32);
            }
            slot.neutral = quiet;
        }
        // A virtual controller can repeat the shortcut across polls or slots.
        // Accept the first release immediately. An echo never extends the guard
        // and never consumes normal navigation, Back or the separate UAC hold.
        if guide.is_some() {
            if let Some(elapsed) = self
                .last_activation
                .map(|last| now.saturating_duration_since(last))
                .filter(|elapsed| *elapsed < Duration::from_millis(180))
            {
                log(&format!(
                    "controller toggle ignored: repeat after {} ms",
                    elapsed.as_millis()
                ));
                guide = None;
            } else {
                self.last_activation = Some(now);
            }
        }
        let previous = self.owner.filter(|i| states[*i as usize].is_some());
        let owner = guide
            .or(activity)
            .or(previous)
            .or_else(|| states.iter().position(Option::is_some).map(|v| v as u32));
        self.owner = owner;
        (
            owner,
            guide.is_some(),
            activity.is_some() && owner == activity && guide.is_none(),
        )
    }
}

#[test]
fn access_hold_is_consumed_in_the_original_and_replacement_listener() {
    let t = Instant::now();
    let mut pads = Pads::default();
    let sample = |pads: &mut Pads, ms, down| {
        let mut states = [None; 4];
        states[0] = Some(XINPUT_GAMEPAD {
            wButtons: if down { 1024 } else { 0 },
            ..Default::default()
        });
        pads.sample(t + Duration::from_millis(ms), &states, true).1
    };
    assert!(!sample(&mut pads, 0, false));
    assert!(!sample(&mut pads, 10, true));
    pads.consume_hold();
    for mut listener in [pads, Pads::default()] {
        assert!(!sample(&mut listener, 1300, true));
        assert!(!sample(&mut listener, 1400, false));
        assert!(!sample(&mut listener, 1600, true));
        assert!(sample(&mut listener, 1690, false));
    }
}

#[test]
fn repeated_guide_release_cannot_close_the_panel_during_opening() {
    let start = Instant::now();
    let mut pads = Pads::default();
    let mut sample = |ms, buttons, visible| {
        let mut states = [None; 4];
        states[0] = Some(XINPUT_GAMEPAD {
            wButtons: buttons,
            ..Default::default()
        });
        pads.sample(start + Duration::from_millis(ms), &states, visible)
    };
    assert!(!sample(0, 0, false).1);
    assert!(!sample(10, 1024, false).1);
    assert!(sample(50, 0, false).1);
    assert!(!sample(80, 1024, false).1);
    // The second toggle was dispatched 73 ms after the first on Playnite.
    assert!(!sample(123, 0, true).1);
    assert!(sample(132, XINPUT_GAMEPAD_B, true).2);
    assert!(!sample(145, 0, true).1);
    // The echo must not extend the original 180 ms guard.
    assert!(!sample(205, 1024, true).1);
    assert!(sample(230, 0, true).1);
}

#[test]
fn mirrored_guide_releases_are_one_toggle_across_controller_slots() {
    let start = Instant::now();
    let mut pads = Pads::default();
    let mut sample = |ms, first, second| {
        let pad = |buttons| {
            Some(XINPUT_GAMEPAD {
                wButtons: buttons,
                ..Default::default()
            })
        };
        let states = [pad(first), pad(second), None, None];
        pads.sample(start + Duration::from_millis(ms), &states, false)
            .1
    };
    assert!(!sample(0, 0, 0));
    assert!(!sample(10, 1024, 1024));
    assert!(sample(40, 0, 1024));
    assert!(!sample(60, 0, 0));
    assert!(!sample(240, 0, 1024));
    assert!(sample(290, 0, 0));
}

#[test]
fn other_pad_can_open_and_take_over_without_inheriting_a_press() {
    let now = Instant::now();
    let mut pads = Pads::default();
    let sample = |b| {
        Some(XINPUT_GAMEPAD {
            wButtons: b,
            ..Default::default()
        })
    };
    let mut values = [sample(0), sample(0), None, None];
    assert_eq!(pads.sample(now, &values, false).0, Some(0));
    values[1] = sample(1024);
    pads.sample(now, &values, false);
    values[1] = sample(0);
    assert_eq!(pads.sample(now, &values, false), (Some(1), true, false));
    values[0] = sample(4096);
    assert_eq!(pads.sample(now, &values, true), (Some(0), false, true));
    values[0] = sample(1024);
    pads.sample(now, &values, true);
    values[0] = None;
    assert_eq!(pads.sample(now, &values, true), (Some(1), false, false));
    values[0] = sample(1024);
    pads.sample(now, &values, true);
    values[0] = sample(0);
    assert!(!pads.sample(now, &values, true).1);
}

fn controller(w: WebviewWindow) {
    unsafe {
        let h = handle(&w);
        let guide = flag("--guide") || installation::installed();
        let dll = GetModuleHandleA(c"xinput1_4.dll".as_ptr().cast());
        let ext = if guide {
            GetProcAddress(dll, 100 as *const u8).map(|f| std::mem::transmute::<_, Input>(f))
        } else {
            None
        };
        let read: Input = ext.unwrap_or(XInputGetState);
        let mut last = "";
        let mut trigger = 0;
        let mut trigger_ready = false;
        let mut pads = Pads::default();
        let mut access = focus::recovery::AccessHold::default();
        let mut probe = Instant::now();
        let mut last_display = None;
        let mut connected = None;
        let mut armed = false;
        loop {
            let active = focus::accepts_input(h);
            if active && cursor::moved() {
                let _ = w.set_cursor_visible(true);
                let _ = w.eval("window.nativeMouse()");
            }
            let mut settings = *CONTROLS.lock().unwrap();
            if !guide {
                settings.key = ActivationKey::Off;
            }
            pads.configure(settings);
            if !active && settings.key == ActivationKey::Off && !outside::panel_visible() {
                pointer::consume(Instant::now(), None, false);
                // Polling is paused. A hidden read must not remain pinned to
                // a slot whose controller can disappear while shortcuts are off.
                if connected.take().is_some() {
                    focus::pause_polling();
                    ACTIVE_PAD.store(4, std::sync::atomic::Ordering::Release);
                }
                pads = Pads::default();
                probe = Instant::now();
                trigger_ready = false;
                if trigger != 0 {
                    trigger = 0;
                    let _ = w.eval("window.nativePressure(0)");
                }
                armed = false;
                if !last.is_empty() {
                    let _ = w.eval("window.nativeKey(null)");
                    last = "";
                }
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let now = Instant::now();
            let discover = now >= probe;
            if discover {
                probe = now + Duration::from_millis(400);
            }
            let states = std::array::from_fn(|i| {
                if !discover && !pads.slots[i].connected {
                    return None;
                }
                let mut input = XINPUT_STATE::default();
                (read(i as u32, &mut input) == 0).then_some(input.Gamepad)
            });
            if pads
                .slots
                .iter()
                .zip(&states)
                .any(|(slot, state)| slot.connected != state.is_some())
            {
                focus::observe_pads(&states);
            }
            let (found, guide_released, fresh) = pads.sample(now, &states, active);
            let gamepad = found.and_then(|i| states[i as usize]).unwrap_or_default();
            if connected != Some(found) {
                ACTIVE_PAD.store(found.unwrap_or(4), std::sync::atomic::Ordering::Release);
                trigger_ready = fresh;
                armed = fresh;
                if trigger != 0 {
                    trigger = 0;
                    let _ = w.eval("window.nativePressure(0)");
                }
                if !last.is_empty() {
                    let _ = w.eval("window.nativeKey(null)");
                    last = "";
                }
                if active {
                    let _ = w.eval("window.nativePadChanged?.()");
                }
                log(&format!("xinput={:?} guide_api={}", found, ext.is_some()));
                connected = Some(found)
            }
            let down = found.is_some() && gamepad.wButtons & 1024 != 0;
            let testing = pointer::consume(
                now,
                found.filter(|_| active).map(|slot| (slot, gamepad)),
                guide_released,
            );
            let consumed = access.sample(&w, h, now, &mut pads, &states, !testing);
            if guide_released && !testing && !consumed {
                let opening = found.map(|slot| OpeningPad {
                    slot,
                    connection: focus::Handoff::capture(),
                });
                let placement = PLACEMENT.lock().unwrap().clone();
                let foreground = GetForegroundWindow() as usize;
                let destination = if IsWindowVisible(h) != 0 {
                    Destination::Foreground
                } else {
                    match placement {
                        Placement::Primary => Destination::Primary,
                        Placement::Active => Destination::Foreground,
                        Placement::Game => display::guide_target(foreground, &mut last_display)
                            .map_or(Destination::Foreground, Destination::Window),
                        Placement::Priority(order) => display::by_priority(&order, foreground)
                            .map_or(Destination::Primary, Destination::Monitor),
                    }
                };
                let source = if settings.key == ActivationKey::Guide {
                    "guide"
                } else {
                    "controller chord"
                };
                toggle(&w, destination, source, opening)
            }
            let k = if found.is_some() {
                direction(gamepad, settings.deadzone)
            } else {
                ""
            };
            if !active || found.is_none() || down || testing || consumed {
                armed = false
            } else if k.is_empty() {
                armed = true
            }
            let left = gamepad.bLeftTrigger;
            let right = gamepad.bRightTrigger;
            if !armed || !k.is_empty() || (left >= 30 && right >= 30) {
                trigger_ready = false;
            } else if left < 20 && right < 20 {
                trigger_ready = true;
            }
            let next = if trigger_ready {
                pressure(left, right, trigger)
            } else {
                0
            };
            if next != trigger {
                trigger = next;
                let _ = w.eval(format!("window.nativePressure({trigger})"));
            }
            let key = if armed { k } else { "" };
            if key != last {
                // Only a neutral sample from the same live pad counts as release.
                if armed {
                    let _ = w.eval(format!("window.nativeKey('{key}')"));
                } else {
                    let _ = w.eval("window.nativeKey(null)");
                }
                last = key;
            }
            std::thread::sleep(Duration::from_millis(if active && found.is_some() {
                10
            } else if found.is_some() {
                12
            } else {
                400
            }));
        }
    }
}
#[tauri::command]
fn ready(
    window: WebviewWindow,
    placement: Placement,
    settings: Option<Controls>,
    panel: automation::Panel,
) {
    configure_controls(settings.unwrap_or_default());
    guide_display(placement);
    static READY: OnceLock<()> = OnceLock::new();
    if READY.set(()).is_err() {
        if ACTIVATION.get().is_some() {
            open(&window, Destination::Foreground, "webview reload", None);
        }
        return;
    }
    if flag("--handoff") {
        std::thread::spawn(move || {
            if restart::accept() {
                let host = window.clone();
                let _ = window.run_on_main_thread(move || start_host(host));
            } else {
                window.app_handle().exit(1);
            }
        });
        return;
    }
    automation::start(&window, panel);
    start_host(window)
}

fn start_host(window: WebviewWindow) {
    log("ready");
    if integration::tray(&window).is_err() {
        log("Tray unavailable");
    } else {
        log("Tray registered");
    }
    if flag("--blur") {
        let kind: i32 = 3;
        let hr =
            unsafe { DwmSetWindowAttribute(handle(&window), 38, (&kind as *const i32).cast(), 4) };
        log(&format!("backdrop_hr={hr}"));
    }
    let a = window.clone();
    std::thread::spawn(move || shortcuts(a));
    let b = window.clone();
    std::thread::spawn(move || controller(b));
    if let Some(destination) = restart::destination() {
        open(&window, destination, "restart", None);
    } else if flag("--startup") {
        // The hidden first launch skips finish_hide. Apply the same memory
        // target after the WebView has handed off the user's input settings.
        budget(&window, true);
    } else {
        open(&window, Destination::Foreground, "startup", None);
    }
    let host = window.clone();
    std::thread::spawn(move || {
        while ACTIVATION.get().unwrap().wait() {
            let panel = host.clone();
            if host
                .run_on_main_thread(move || {
                    if matches!(panel.is_visible(), Ok(false)) {
                        open(&panel, Destination::Foreground, "activation", None);
                    }
                })
                .is_err()
            {
                return;
            }
        }
        log("activation listener stopped");
    });
    if flag("--verify") {
        std::thread::spawn(move || {
            for ms in [3200, 8500, 700, 400, 700, 400, 700] {
                std::thread::sleep(Duration::from_millis(ms));
                toggle(&window, Destination::Foreground, "verification", None);
            }
            std::thread::sleep(Duration::from_millis(500));
            window.app_handle().exit(0);
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping() {
        for (mask, key) in [
            (1, "ArrowUp"),
            (2, "ArrowDown"),
            (4, "ArrowLeft"),
            (8, "ArrowRight"),
            (256, "PageUp"),
            (512, "PageDown"),
            (4096, "Enter"),
            (8192, "Escape"),
            (16384, "x"),
            (32768, "y"),
            (4097, "ArrowUp"),
            (0, ""),
        ] {
            assert_eq!(
                direction(
                    XINPUT_GAMEPAD {
                        wButtons: mask,
                        ..Default::default()
                    },
                    19000
                ),
                key
            );
        }
    }
}
#[tauri::command]
fn build_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

fn main() {
    installation::start();
    diagnostics::start();
    if flag("--handoff") {
        if !restart::prepare_child() {
            return;
        }
    } else {
        match instance::Activation::claim(flag("--startup") || flag("--verify") || flag("--demo")) {
            Ok(Some(owner)) => {
                let _ = ACTIVATION.set(owner);
            }
            Ok(None) => {
                log("existing native instance");
                diagnostics::finish();
                return;
            }
            Err(error) => {
                log(&format!("activation failed: {:?}", error.kind()));
                diagnostics::finish();
                std::process::exit(1);
            }
        }
    }
    log("starting");
    unsafe {
        let foreground = GetForegroundWindow();
        if !foreground.is_null() && IsWindowVisible(foreground) != 0 {
            *PREV.lock().unwrap() = observe(foreground as usize).map(|t| t.identity);
        }
    }
    tauri::Builder::default()
        .setup(|app| {
            log(&format!("installed={}", installation::installed()));
            log(&format!(
                "overlay elevated={:?}",
                game_session_overlay::targets::own_elevation()
            ));
            log(&format!(
                "Game Session Overlay {}",
                app.package_info().version
            ));
            Ok(())
        })
        .on_window_event(|_, event| {
            if let tauri::WindowEvent::Focused(focused) = event {
                if outside::panel_visible() {
                    log(if *focused {
                        "panel focus gained"
                    } else {
                        "panel focus lost"
                    });
                }
                outside::update();
            }
            if matches!(
                event,
                tauri::WindowEvent::Focused(false) | tauri::WindowEvent::Destroyed
            ) {
                cursor::restore();
            }
        })
        .invoke_handler(tauri::generate_handler![
            ready,
            diagnostics::recent_diagnostics,
            updates::update_status,
            updates::update_catalog,
            updates::download_update,
            updates::cancel_update,
            updates::install_update,
            automation::automation_panel,
            automation::automation_claim,
            automation::automation_applied,
            desktop::type_text,
            desktop::capture_display,
            artwork::artwork,
            captures::library::gallery,
            captures::library::viewer_bounds,
            captures::library::recycle,
            captures::library::preview,
            configure_controls,
            pointer::start_pointer_trial,
            pointer::stop_pointer_trial,
            guide_display,
            displays,
            display_details,
            display::hdr::preview::preview_hdr,
            display::hdr::preview::answer_hdr,
            controller_cursor,
            frame,
            focus::document_focus,
            focus::recovery::guide_prompt_visible,
            focus::recovery::guide_hold_visible,
            conceal,
            quit,
            outside::dismiss_on_click,
            build_version,
            themes::export_theme,
            themes::import_themes,
            sounds::configure_sounds,
            sounds::navigation_sound,
            integration::startup,
            restart::change_access,
            desktop::session,
            desktop::act,
            desktop::mixer,
            desktop::playback_devices,
            desktop::select_output,
            desktop::apply_profile_audio,
            desktop::undo_profile_audio,
            desktop::change_master,
            desktop::change_volume,
            desktop::microphone,
            desktop::playback,
            desktop::playback_sources,
            desktop::launch,
            playnite::playnite_folders,
            desktop::set_side
        ])
        .build(tauri::generate_context!())
        .expect("Tauri runtime")
        .run(|_, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if display::hdr::preview::defer_exit(code) {
                    api.prevent_exit();
                } else {
                    focus::content::disconnect();
                }
            } else if matches!(event, tauri::RunEvent::Exit) {
                diagnostics::finish();
            }
        });
}

#[test]
fn chord_waits_for_both_releases_and_ignores_held_switches() {
    let mut pads = Pads::default();
    let mut sample = |key, buttons| {
        pads.configure(Controls {
            key,
            ..Default::default()
        });
        let mut states = [None; 4];
        states[0] = Some(XINPUT_GAMEPAD {
            wButtons: buttons,
            ..Default::default()
        });
        pads.sample(Instant::now(), &states, false).1
    };
    use ActivationKey::*;
    for buttons in [48, 16, 0, 16, 0, 1024, 0, 32, 48, 16] {
        assert!(!sample(Chord, buttons));
    }
    assert!(sample(Chord, 0));
    assert!(!sample(Chord, 0));
    assert!(!sample(Chord, 48));
    assert!(!sample(Guide, 1024));
    assert!(!sample(Guide, 0));
    for buttons in [0, 1024, 0, 48, 0] {
        assert!(!sample(Off, buttons));
    }
}

#[test]
fn configured_stick_and_hold_thresholds() {
    let pad = XINPUT_GAMEPAD {
        sThumbLX: -15000,
        ..Default::default()
    };
    assert_eq!(direction(pad, 19000), "");
    assert_eq!(direction(pad, 12000), "ArrowLeft");
    let start = Instant::now();
    for (elapsed, expected) in [(500, true), (501, false)] {
        let mut press = GuidePress::default();
        press.sample(start, false, 500);
        press.sample(start, true, 500);
        assert_eq!(
            press.sample(start + Duration::from_millis(elapsed), false, 500),
            expected
        );
    }
}
