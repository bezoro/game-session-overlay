use super::*;
use game_session_overlay::{audio, media, outputs, targets};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};
// Store only opaque window identities. Titles and permissions come from the
// current discovery, never from a previous opening.
static HISTORY: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn promote(history: &mut Vec<String>, key: String) {
    history.retain(|item| *item != key);
    history.insert(0, key);
    history.truncate(5);
}

pub fn record_foreground(window: &targets::Target) {
    if !targets::launcher(&window.process) && !window.process.eq_ignore_ascii_case("explorer.exe") {
        promote(&mut HISTORY.lock().unwrap(), window.id.clone());
    }
}

#[test]
fn history_is_unique_newest_first_and_limited_to_five() {
    let mut history = Vec::new();
    for key in ["1", "2", "3", "4", "5", "6", "3"] {
        promote(&mut history, key.to_owned());
    }
    assert_eq!(history, ["3", "6", "5", "4", "2"]);
}

pub static GENERATION: AtomicU32 = AtomicU32::new(0);
pub fn invalidate() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}
fn permitted(token: u32) -> bool {
    !flag("--demo") && GENERATION.load(Ordering::SeqCst) == token
}
// Window discovery, binding lookup and executable resolution can outlive focus.
// Check on the worker at the last point before each native dispatch.
fn owns_dispatch(token: u32, owner: usize) -> bool {
    permitted(token) && focus::accepts_input(owner as _)
}

async fn worker<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|_| "Windows worker stopped".to_owned())?
}
#[derive(Serialize)]
pub struct Session {
    generation: u32,
    demo: bool,
    windows: Vec<targets::Target>,
    foreground: Option<String>,
    opening: Option<String>,
    recent: Vec<String>,
    steam: bool,
    elevated: Option<bool>,
    controller: Option<String>,
    access: Option<elevation::Offer>,
}
// Streaming can present a Bluetooth pad as wired. XInput's level byte
// is meaningful only for devices reporting a known wireless battery.
fn battery_label(kind: u8, level: u8) -> &'static str {
    match (kind, level) {
        (BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH, BATTERY_LEVEL_EMPTY) => "Empty",
        (BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH, BATTERY_LEVEL_LOW) => "Low",
        (BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH, BATTERY_LEVEL_MEDIUM) => "Medium",
        (BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH, BATTERY_LEVEL_FULL) => "Full",
        _ => "Battery unavailable",
    }
}
fn read_battery(index: u32) -> Option<&'static str> {
    let mut state = XINPUT_STATE::default();
    if unsafe { XInputGetState(index, &mut state) } != 0 {
        return None;
    }
    let mut info = XINPUT_BATTERY_INFORMATION::default();
    if unsafe { XInputGetBatteryInformation(index, BATTERY_DEVTYPE_GAMEPAD, &mut info) } != 0 {
        return Some("Battery unavailable");
    }
    Some(battery_label(info.BatteryType, info.BatteryLevel))
}

fn battery_for(active: u32, read: impl Fn(u32) -> Option<&'static str>) -> Option<&'static str> {
    if active < 4 {
        read(active)
    } else {
        (0..4).find_map(read)
    }
}

fn battery() -> Option<String> {
    let active = ACTIVE_PAD.load(Ordering::Acquire);
    let level = battery_for(active, read_battery)?;
    (active == ACTIVE_PAD.load(Ordering::Acquire)).then(|| level.to_owned())
}

#[test]
fn battery_follows_the_chosen_slot_and_never_substitutes_another_pad() {
    let read = |i| match i {
        0 => Some("Full"),
        2 => Some("Low"),
        _ => None,
    };
    assert_eq!(battery_for(4, read), Some("Full"));
    assert_eq!(battery_for(2, read), Some("Low"));
    assert_eq!(battery_for(1, read), None);
}

#[test]
fn virtual_pad_does_not_claim_a_connection_or_full_charge() {
    for kind in [
        BATTERY_TYPE_WIRED,
        BATTERY_TYPE_UNKNOWN,
        BATTERY_TYPE_DISCONNECTED,
    ] {
        assert_eq!(
            battery_label(kind, BATTERY_LEVEL_FULL),
            "Battery unavailable"
        );
    }
    assert_eq!(battery_label(BATTERY_TYPE_NIMH, BATTERY_LEVEL_LOW), "Low");
    assert_eq!(
        battery_label(BATTERY_TYPE_ALKALINE, BATTERY_LEVEL_FULL),
        "Full"
    );
}
#[tauri::command]
pub async fn session() -> Result<Session, String> {
    let generation = GENERATION.load(Ordering::SeqCst);
    let previous = *PREV.lock().unwrap();
    worker(move || {
        let demo = flag("--demo");
        let windows = if demo { vec![] } else { targets::discover()? };
        let recent = {
            let mut history = HISTORY.lock().unwrap();
            if generation != GENERATION.load(Ordering::Acquire) {
                return Err("Session changed.".into());
            }
            history.retain(|id| windows.iter().any(|w| &w.id == id));
            history.clone()
        };
        let card = targets::card_target(&windows, previous);
        let foreground = card.map(|t| t.id.clone());
        let steam = card.is_some_and(|t| steam::loaded(t.identity));
        let elevated = targets::own_elevation();
        let access = if demo {
            None
        } else {
            elevation::offer(generation, elevated, &windows, card)
        };
        Ok(Session {
            access,
            generation,
            demo,
            windows,
            steam,
            foreground,
            opening: previous.map(Identity::key),
            recent,
            elevated,
            controller: battery(),
        })
    })
    .await
}
#[tauri::command]
pub async fn mixer() -> Result<audio::Mixer, String> {
    worker(|| audio::snapshot().map_err(|e| e.to_string())).await
}
#[tauri::command]
pub async fn change_volume(
    ids: Vec<String>,
    change: audio::Change,
    token: u32,
) -> Result<audio::Channel, String> {
    worker(move || {
        audio::set(&ids, change, || permitted(token))
            .map_err(|_| "Audio change not fully confirmed. Check the mixer.".into())
    })
    .await
}
#[tauri::command]
pub async fn microphone(id: String, muted: bool, token: u32) -> Result<audio::Microphone, String> {
    worker(move || {
        audio::set_mic(&id, muted, || permitted(token))
            .map_err(|_| "The microphone changed or is unavailable.".into())
    })
    .await
}
#[tauri::command]
pub async fn playback_sources(token: u32) -> Result<Vec<media::Media>, String> {
    worker(move || {
        media::sources(|| permitted(token)).map_err(|_| "Media sources unavailable.".into())
    })
    .await
}

#[tauri::command]
pub async fn playback(
    selected: Option<String>,
    request: Option<(String, media::Transport)>,
    token: u32,
) -> Result<media::Media, String> {
    worker(move || {
        media::session(selected, request, || permitted(token))
            .map_err(|_| "No current media session.".into())
    })
    .await
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Focus,
    Park,
    Bring,
    Steam,
    GameBar,
    Minimize,
    Maximize,
    Restore,
    Pin,
    Unpin,
    Close,
}
#[tauri::command]
pub async fn act(
    window: WebviewWindow,
    id: String,
    op: Operation,
    token: u32,
) -> Result<(), String> {
    let park = matches!(op, Operation::Park);
    let shortcut = matches!(op, Operation::Steam | Operation::GameBar);
    // SW_MAXIMIZE and SW_RESTORE also activate the destination.
    let focus = matches!(
        op,
        Operation::Focus
            | Operation::Park
            | Operation::Steam
            | Operation::GameBar
            | Operation::Maximize
            | Operation::Restore
    );
    let owner = handle(&window) as usize;
    let (target, binding) = worker(move || {
        if focus {
            super::focus::before_switch(token, owner)?;
        }
        let windows = targets::discover()?;
        let t = windows
            .iter()
            .find(|w| w.id == id)
            .ok_or("Window no longer available.")?;
        if shortcut
            && targets::card_target(&windows, *PREV.lock().unwrap()).map(|c| c.identity)
                != Some(t.identity)
        {
            return Err("Session target changed.".into());
        }
        let binding = match op {
            Operation::GameBar => Some(shortcuts::SessionShortcut::GameBar),
            Operation::Steam => {
                if !steam::loaded(t.identity) {
                    return Err("Steam overlay is not available for this window.".into());
                }
                Some(shortcuts::SessionShortcut::Steam(steam::shortcut()?))
            }
            _ => None,
        };
        let h = t.identity.handle() as *mut _;
        if !t.identity.current() || !owns_dispatch(token, owner) {
            return Err("Session changed.".into());
        }
        unsafe {
            match op {
                Operation::Bring => {
                    display::bring_here(t.identity, owner, || owns_dispatch(token, owner))?;
                }
                Operation::Close => {
                    if PostMessageW(h, WM_CLOSE, 0, 0) == 0 {
                        return Err("Close request denied.".into());
                    }
                }
                Operation::Pin | Operation::Unpin => {
                    if SetWindowPos(
                        h,
                        if matches!(op, Operation::Pin) {
                            HWND_TOPMOST
                        } else {
                            HWND_NOTOPMOST
                        },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    ) == 0
                    {
                        return Err("Window order unavailable.".into());
                    }
                }
                _ => {
                    let state = match op {
                        Operation::Minimize => SW_SHOWMINNOACTIVE,
                        Operation::Maximize => SW_MAXIMIZE,
                        Operation::Focus
                        | Operation::Park
                        | Operation::Steam
                        | Operation::GameBar
                            if !t.minimized =>
                        {
                            SW_SHOWNA
                        }
                        _ => SW_RESTORE,
                    };
                    if ShowWindowAsync(h, state) == 0 {
                        return Err("Window request denied.".into());
                    }
                }
            }
        }
        Ok((t.identity, binding))
    })
    .await?;
    if focus && target.current() && permitted(token) {
        window
            .clone()
            .run_on_main_thread(move || {
                if permitted(token) && target.current() {
                    *PREV.lock().unwrap() = Some(target);
                    if let Some(binding) = binding {
                        focus::dismiss_with_shortcut(window, target, binding);
                    } else if park {
                        focus::dismiss_and_park(window);
                    } else {
                        conceal(window);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
#[tauri::command]
pub fn set_side(window: WebviewWindow, right: bool) -> Result<(), String> {
    let h = handle(&window);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    unsafe {
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            return Err("Monitor unavailable".into());
        }
    }
    place_panel(h, info.rcMonitor, right).map_err(String::from)
}

#[tauri::command]
pub fn type_text(
    window: WebviewWindow,
    token: u32,
    id: String,
    text: String,
) -> Result<(), String> {
    let composition = shortcuts::Composition::prepare(&id, &text)?;
    if !owns_dispatch(token, handle(&window) as usize) {
        return Err("Session changed.".into());
    }
    focus::dismiss_to_type(window, composition);
    Ok(())
}

#[tauri::command]
pub fn capture_display(window: WebviewWindow, token: u32) -> Result<(), String> {
    let owner = handle(&window) as usize;
    if !owns_dispatch(token, owner) {
        return Err("Session changed.".into());
    }
    let request = captures::Request::prepare(&window)?;
    if !owns_dispatch(token, owner) {
        return Err("Session changed.".into());
    }
    focus::dismiss_for_capture(window, request);
    Ok(())
}

#[tauri::command]
pub async fn launch(window: WebviewWindow, action: String, token: u32) -> Result<(), String> {
    let yield_to_launcher = matches!(
        action.as_str(),
        "Playnite" | "Steam" | "Sound settings" | "Task View"
    );
    let owner = handle(&window) as usize;
    worker(move || {
        focus::before_switch(token, owner)?;
        let uri = match action.as_str() {
            "Task View" => {
                return shortcuts::send(&[VK_LWIN, VK_TAB], || owns_dispatch(token, owner));
            }
            "Steam" => "steam://open/bigpicture",
            "Playnite" => {
                if targets::own_elevation() != Some(false) {
                    return Err("Launch Playnite from a standard session.".into());
                }
                let exe = ["LOCALAPPDATA", "ProgramFiles"]
                    .into_iter()
                    .filter_map(env::var_os)
                    .map(|dir| {
                        std::path::PathBuf::from(dir)
                            .join("Playnite")
                            .join("Playnite.FullscreenApp.exe")
                    })
                    .find(|path| path.is_absolute() && path.is_file())
                    .ok_or("Playnite installation not found.")?;
                if !owns_dispatch(token, owner) {
                    return Err("Session changed.".into());
                }
                std::process::Command::new(exe)
                    .spawn()
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            "Sound settings" => "ms-settings:sound",

            "Keyboard" => "osk.exe",
            _ => return Err("Unknown action".to_owned()),
        };
        let mut target = uri.to_owned();
        if action == "Keyboard" {
            let mut buffer = [0u16; 512];
            let len = unsafe {
                windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                    buffer.as_mut_ptr(),
                    buffer.len() as _,
                )
            };
            if len == 0 || len as usize >= buffer.len() {
                return Err("System directory unavailable".into());
            }
            target = format!(
                "{}\\osk.exe",
                String::from_utf16_lossy(&buffer[..len as usize])
            );
        }
        let wide: Vec<u16> = target.encode_utf16().chain([0]).collect();
        if !owns_dispatch(token, owner) {
            return Err("Session changed".into());
        }
        let result = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                null_mut(),
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as usize <= 32 {
            return Err(format!("{action} is unavailable."));
        }
        Ok(())
    })
    .await?;
    // Once Windows accepts a launcher request, do not compete with it by
    // explicitly activating the previous application as the panel closes.
    if permitted(token) {
        window
            .clone()
            .run_on_main_thread(move || {
                if permitted(token) {
                    if yield_to_launcher {
                        PREV.lock().unwrap().take();
                        log("launcher requested, yielding focus");
                    }
                    conceal(window);
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
#[ignore = "Requires Playnite Fullscreen and Monster Hunter Wilds running together"]
fn game_card_behind_playnite() {
    let mut windows = targets::discover().unwrap();
    windows.retain(|t| {
        t.process.eq_ignore_ascii_case("MonsterHunterWilds.exe")
            || t.process.eq_ignore_ascii_case("Playnite.FullscreenApp.exe")
    });
    windows.sort_by_key(|t| !targets::launcher(&t.process));
    let previous = Some(windows[0].identity);
    assert!(targets::launcher(&windows[0].process));
    let game = targets::card_target(&windows, previous).unwrap();
    assert!(game.process.eq_ignore_ascii_case("MonsterHunterWilds.exe"));
    assert!(steam::loaded(game.identity));
    for t in &mut windows {
        if t.game_library {
            t.minimized = true;
        }
    }
    assert!(
        targets::card_target(&windows, previous)
            .unwrap()
            .game_library
    );
    windows.retain(|t| !t.game_library);
    assert_eq!(
        targets::card_target(&windows, previous).map(|t| t.identity),
        previous
    );
}

#[tauri::command]
pub async fn playback_devices() -> Result<outputs::Playback, String> {
    worker(|| outputs::snapshot().map_err(|_| "Windows playback devices unavailable.".to_owned()))
        .await
}
#[tauri::command]
pub async fn change_master(
    id: String,
    change: audio::Change,
    token: u32,
) -> Result<audio::Channel, String> {
    worker(move || {
        outputs::set_master(&id, change, || permitted(token))
            .map_err(|_| "Check the Windows master level.".to_owned())
    })
    .await
}
#[tauri::command]
pub async fn select_output(
    expected: outputs::Defaults,
    id: String,
    token: u32,
) -> Result<(), String> {
    worker(move || outputs::select(expected, &id, || permitted(token)).map_err(String::from)).await
}
