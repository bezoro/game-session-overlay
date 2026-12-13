use super::*;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};

type Position = (i32, i32);
struct Parked {
    original: Position,
    anchor: Position,
}

static PARKED: Mutex<Option<Parked>> = Mutex::new(None);

fn position() -> Option<Position> {
    let mut point = POINT::default();
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

// Windows uses the cursor of the window under the pointer, even when
// the overlay has foreground focus. Park it in the panel's empty gutter.
// Never clip the pointer or change the machine's system cursors.
pub fn park(h: HWND) {
    let mut parked = PARKED.lock().unwrap();
    if parked.is_some() {
        return;
    }
    let Some(original) = position() else { return };
    unsafe {
        let mut rect = RECT::default();
        if GetForegroundWindow() != h
            || IsWindowVisible(h) == 0
            || GetWindowRect(h, &mut rect) == 0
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
            *parked = Some(Parked { original, anchor });
        }
    }
}

// Pointer movement transfers ownership back to the user. Do not jump back
// to the saved location after a mouse or touchpad has taken over.
pub fn moved() -> bool {
    let mut parked = PARKED.lock().unwrap();
    if parked
        .as_ref()
        .is_some_and(|p| position().is_some_and(|pos| pos != p.anchor))
    {
        parked.take();
        return true;
    }
    false
}

pub fn restore() {
    if let Some(p) = PARKED.lock().unwrap().take() {
        if position() == Some(p.anchor) {
            unsafe {
                SetCursorPos(p.original.0, p.original.1);
            }
        }
    }
}
