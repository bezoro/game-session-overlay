use game_session_overlay::targets::{discover, launcher, Identity};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::GetClientRect,
};

// Run on the Guide reader, never on the UI thread. Discovery is in z-order.
pub fn guide_target(foreground: usize, last_display: &mut Option<usize>) -> Option<Identity> {
    let mut seen = Vec::new();
    let mut candidates = Vec::new();
    for window in discover().ok()? {
        if window.minimized || window.process.eq_ignore_ascii_case("explorer.exe") {
            continue;
        }
        let h = window.identity.handle() as *mut _;
        let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONULL) };
        if monitor.is_null() || seen.contains(&monitor) {
            continue;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut client = RECT::default();
        let mut origin = POINT::default();
        unsafe {
            if GetMonitorInfoW(monitor, &mut info) == 0
                || GetClientRect(h, &mut client) == 0
                || ClientToScreen(h, &mut origin) == 0
            {
                continue;
            }
        }
        let r = info.rcMonitor;
        let full = origin.x == r.left
            && origin.y == r.top
            && client.right == r.right - r.left
            && client.bottom == r.bottom - r.top;
        if full || window.maximized {
            seen.push(monitor);
        }
        if full || window.game_library {
            let launcher = launcher(&window.process);
            let priority = rank(
                window.identity.handle() == foreground,
                window.game_library,
                launcher,
                *last_display == Some(monitor as usize),
                info.dwFlags & 1 != 0,
            );
            candidates.push((priority, window.identity, monitor as usize));
        }
    }
    let (_, id, display) = candidates
        .into_iter()
        .min_by_key(|(priority, _, _)| *priority)?;
    *last_display = Some(display);
    Some(id)
}

// Only eligible windows reach this point. Retain z-order for equal ranks.
fn rank(
    active: bool,
    library: bool,
    launcher: bool,
    previous: bool,
    primary: bool,
) -> (u8, bool, bool) {
    let tier = if active {
        0
    } else if library {
        1
    } else if previous {
        2
    } else if launcher {
        3
    } else {
        4
    };
    (tier, !previous, !primary)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefer_a_new_game_then_keep_the_session_display() {
        let last = rank(false, false, false, true, false);
        let launcher = rank(false, false, true, false, true);
        assert!(rank(true, false, false, false, false) < last);
        assert!(rank(false, true, false, false, false) < launcher);
        assert!(last < launcher);
        assert!(launcher < rank(false, false, false, false, true));
    }
    #[test]
    #[ignore = "Requires a visible fullscreen Playnite session"]
    fn guide_finds_playnite_while_chat_is_active() {
        let id = guide_target(0, &mut None).unwrap();
        let target = game_session_overlay::targets::observe(id.handle()).unwrap();
        assert!(target
            .process
            .eq_ignore_ascii_case("Playnite.FullscreenApp.exe"));
    }
}

// Moving a borderless window changes its bounds, not the game's render settings.
pub fn bring_here(id: Identity, owner: usize, permitted: impl Fn() -> bool) -> Result<(), String> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let h = id.handle() as HWND;
        let dest = MonitorFromWindow(owner as HWND, MONITOR_DEFAULTTONULL);
        let src = MonitorFromWindow(h, MONITOR_DEFAULTTONULL);
        if dest.is_null() || src.is_null() {
            return Err("Display unavailable.".into());
        }
        if src == dest {
            return Ok(());
        }
        if IsIconic(h) != 0 || IsZoomed(h) != 0 {
            return Err("Restore the window before moving it.".into());
        }
        let mut from = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut to = from;
        let mut rect = RECT::default();
        if GetMonitorInfoW(src, &mut from) == 0
            || GetMonitorInfoW(dest, &mut to) == 0
            || GetWindowRect(h, &mut rect) == 0
        {
            return Err("Window bounds unavailable.".into());
        }
        let (x, y, w, height) = placement(rect, from.rcMonitor, to.rcMonitor, to.rcWork);
        if !permitted()
            || !id.current()
            || MonitorFromWindow(owner as HWND, MONITOR_DEFAULTTONULL) != dest
        {
            return Err("Session changed.".into());
        }
        if SetWindowPos(
            h,
            std::ptr::null_mut(),
            x,
            y,
            w,
            height,
            SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER,
        ) == 0
        {
            return Err("Window move denied.".into());
        }
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(25));
            if !permitted() || !id.current() {
                break;
            }
            if MonitorFromWindow(h, MONITOR_DEFAULTTONULL) == dest {
                return Ok(());
            }
        }
    }
    Err("Move not confirmed. Check the application's display settings.".into())
}

fn placement(rect: RECT, from: RECT, to: RECT, work: RECT) -> (i32, i32, i32, i32) {
    if rect.left == from.left
        && rect.top == from.top
        && rect.right == from.right
        && rect.bottom == from.bottom
    {
        return (to.left, to.top, to.right - to.left, to.bottom - to.top);
    }
    let w = (rect.right - rect.left).min(work.right - work.left);
    let h = (rect.bottom - rect.top).min(work.bottom - work.top);
    (
        work.left + (work.right - work.left - w) / 2,
        work.top + (work.bottom - work.top - h) / 2,
        w,
        h,
    )
}

#[test]
fn move_borderless_to_tv_and_center_regular_windows() {
    let from = RECT {
        left: 640,
        top: 2160,
        right: 3200,
        bottom: 3600,
    };
    let tv = RECT {
        left: 0,
        top: 0,
        right: 3840,
        bottom: 2160,
    };
    let work = RECT { bottom: 2100, ..tv };
    assert_eq!(placement(from, from, tv, work), (0, 0, 3840, 2160));
    let small = RECT {
        left: 640,
        top: 2160,
        right: 1640,
        bottom: 2660,
    };
    assert_eq!(placement(small, from, tv, work), (1420, 800, 1000, 500));
}

#[derive(serde::Serialize)]
pub struct Display {
    id: String,
    name: String,
    #[serde(skip)]
    handle: usize,
}

fn text(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|v| *v == 0).unwrap_or(value.len())])
}

pub fn connected() -> Vec<Display> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        context: isize,
    ) -> i32 {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo) == 0 {
            return 1;
        }
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // Request the monitor interface path rather than persisting the transient HMONITOR.
        if EnumDisplayDevicesW(info.szDevice.as_ptr(), 0, &mut device, 1) == 0 {
            return 1;
        }
        let id = text(&device.DeviceID);
        if id.is_empty() {
            return 1;
        }
        let displays = &mut *(context as *mut Vec<Display>);
        let r = info.monitorInfo.rcMonitor;
        let name = format!(
            "{} · {}×{}",
            text(&device.DeviceString),
            r.right - r.left,
            r.bottom - r.top
        );
        displays.push(Display {
            id,
            name,
            handle: monitor as usize,
        });
        1
    }
    let mut displays = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut displays as *mut Vec<Display> as isize,
        );
    }
    displays
}

fn launcher_group(process: &str) -> Option<&'static str> {
    match process.to_ascii_lowercase().as_str() {
        "playnite.fullscreenapp.exe" | "playnite.desktopapp.exe" => Some("playnite"),
        "steam.exe" | "steamwebhelper.exe" => Some("steam"),
        "epicgameslauncher.exe" => Some("epic"),
        "galaxyclient.exe" => Some("gog"),
        _ => None,
    }
}

fn resolve(
    order: &[String],
    monitors: &[Display],
    windows: &[(&str, usize)],
    foreground: Option<usize>,
) -> Option<usize> {
    for rule in order {
        let candidate = match rule.as_str() {
            "primary" => return None,
            "active" => foreground,
            _ => monitors
                .iter()
                .find(|d| &d.id == rule)
                .map(|d| d.handle)
                .or_else(|| {
                    windows
                        .iter()
                        .find(|(kind, _)| *kind == rule)
                        .map(|(_, m)| *m)
                }),
        };
        if candidate.is_some() {
            return candidate;
        }
    }
    None
}

pub fn by_priority(order: &[String], foreground: usize) -> Option<usize> {
    let monitor_for = |handle: usize| {
        let monitor = unsafe { MonitorFromWindow(handle as *mut _, MONITOR_DEFAULTTONULL) };
        (!monitor.is_null()).then_some(monitor as usize)
    };
    let monitors = connected();
    let mut windows = Vec::new();
    // Explicit rules retain minimized launchers. MonitorFromWindow uses the
    // pre-minimize rectangle. Within a rule prefer visible windows in z-order.
    let mut candidates = discover().unwrap_or_default();
    candidates.sort_by_key(|w| w.minimized);
    for w in candidates {
        let kind = launcher_group(&w.process).or(w.game_library.then_some("game"));
        if let Some(kind) = kind.filter(|kind| order.iter().any(|rule| rule == kind)) {
            if w.identity.current() {
                if let Some(m) = monitor_for(w.identity.handle()) {
                    windows.push((kind, m));
                }
            }
        }
    }
    resolve(order, &monitors, &windows, monitor_for(foreground))
}

#[test]
fn priorities_skip_disconnected_tv_and_can_prefer_a_launcher_over_a_game() {
    let tv = Display {
        id: "tv".into(),
        name: String::new(),
        handle: 3,
    };
    let order = ["tv", "playnite", "game", "active"].map(String::from);
    let windows = [("game", 1), ("playnite", 2)];
    assert_eq!(resolve(&order, &[tv], &windows, Some(4)), Some(3));
    assert_eq!(resolve(&order, &[], &windows, Some(4)), Some(2));
    assert_eq!(resolve(&order, &[], &windows[..1], Some(4)), Some(1));
    assert_eq!(resolve(&order, &[], &[], Some(4)), Some(4));
    assert_eq!(resolve(&order, &[], &[], None), None);
}

#[test]
fn monitor_interface_paths_are_unique() {
    let monitors = connected();
    eprintln!("Detected {} named monitor paths", monitors.len());
    for (index, monitor) in monitors.iter().enumerate() {
        assert!(monitors[..index].iter().all(|m| m.id != monitor.id));
    }
}

#[test]
#[ignore = "Requires a live Playnite and Monster Hunter Wilds session on the streaming display"]
fn stream_rules_find_game_and_launcher_independently() {
    let windows = discover().unwrap();
    for (name, rule) in [
        ("Playnite.FullscreenApp.exe", "playnite"),
        ("MonsterHunterWilds.exe", "game"),
    ] {
        let t = windows
            .iter()
            .filter(|w| w.process.eq_ignore_ascii_case(name))
            .min_by_key(|w| w.minimized)
            .expect("Required application window");
        let expected =
            unsafe { MonitorFromWindow(t.identity.handle() as *mut _, MONITOR_DEFAULTTONULL) };
        assert!(!expected.is_null());
        assert_eq!(
            by_priority(&[rule.to_owned()], 0),
            Some(expected as usize),
            "{rule}"
        );
    }
}
