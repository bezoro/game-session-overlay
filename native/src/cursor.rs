use super::*;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};

type Position = (i32, i32);
struct Tracking {
    original: Option<Position>,
    anchor: Position,
}

static TRACKING: Mutex<Option<Tracking>> = Mutex::new(None);

fn position() -> Option<Position> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

// Windows uses the cursor of the window under the pointer, even when
// the overlay has foreground focus. Park it in the panel's empty gutter.
// Never clip the pointer or change the machine's system cursors.
pub fn park(h: HWND) {
    let mut tracking = TRACKING.lock().unwrap();
    if tracking.is_some() {
        return;
    }
    let Some(original) = position() else { return };
    unsafe {
        let mut rect = RECT::default();
        if GetForegroundWindow() != h || IsWindowVisible(h) == 0 {
            return;
        }
        // Observe movement even if parking would disrupt another display or drag.
        *tracking = Some(Tracking {
            original: None,
            anchor: original,
        });
        if GetWindowRect(h, &mut rect) == 0
            || MonitorFromPoint(
                POINT {
                    x: original.0,
                    y: original.1,
                },
                MONITOR_DEFAULTTONULL,
            ) != MonitorFromWindow(h, MONITOR_DEFAULTTONULL)
            || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .iter()
                .any(|key| GetAsyncKeyState(*key as i32) < 0)
        {
            return;
        }
        let anchor = (
            rect.left + (rect.right - rect.left) / 60,
            rect.top + (rect.bottom - rect.top) / 2,
        );
        if position() == Some(original) && SetCursorPos(anchor.0, anchor.1) != 0 {
            *tracking = Some(Tracking {
                original: Some(original),
                anchor,
            });
        }
    }
}

// Pointer movement transfers ownership back to the user. Do not jump back
// to the saved location after a mouse or touchpad has taken over.
pub fn moved() -> bool {
    take_movement(&mut TRACKING.lock().unwrap(), position)
}

fn take_movement(tracking: &mut Option<Tracking>, read: impl FnOnce() -> Option<Position>) -> bool {
    if tracking
        .as_ref()
        .is_some_and(|p| read().is_some_and(|pos| pos != p.anchor))
    {
        tracking.take();
        return true;
    }
    false
}

pub fn restore() {
    let mut tracking = TRACKING.lock().unwrap();
    let Some(saved) = tracking.take() else { return };
    let Some(original) = saved.original else {
        return;
    };
    if position() == Some(saved.anchor) {
        unsafe {
            SetCursorPos(original.0, original.1);
        }
    }
}

#[test]
fn only_real_motion_takes_over_with_or_without_parking() {
    for original in [None, Some((70, 90))] {
        let mut tracking = Some(Tracking {
            original,
            anchor: (-10, 5),
        });
        assert!(!take_movement(&mut tracking, || Some((-10, 5))));
        assert!(take_movement(&mut tracking, || Some((5, 5))));
        assert!(tracking.is_none());
    }
}

// One move after handoff. Never clip the mouse or fight a game that recenters it.
pub fn move_to_corner(target: Identity, generation: u32) {
    unsafe {
        let h = target.handle() as HWND;
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0
            || IsIconic(h) != 0
            || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .iter()
                .any(|k| GetAsyncKeyState(*k as i32) < 0)
            || !target.current()
            || desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) != generation
            || GetForegroundWindow() != h
        {
            return;
        }
        let r = info.rcMonitor;
        let point = (r.right - 1, r.bottom - 1);
        if SetCursorPos(point.0, point.1) == 0 || position() != Some(point) {
            log("Pointer movement restricted");
        }
    }
}
