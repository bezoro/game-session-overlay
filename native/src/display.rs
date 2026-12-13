use game_session_overlay::targets::{discover, Identity};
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
            let launcher = matches!(
                window.process.to_ascii_lowercase().as_str(),
                "playnite.fullscreenapp.exe"
                    | "steam.exe"
                    | "steamwebhelper.exe"
                    | "epicgameslauncher.exe"
                    | "galaxyclient.exe"
            );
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
