use super::*;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

const UPDATE: u32 = WM_APP + 11;
const RELEASE: u32 = WM_APP + 12;
static THREAD: AtomicU32 = AtomicU32::new(0);
static ENABLED: AtomicBool = AtomicBool::new(true);
static VISIBLE: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PANEL:Cell<HWND>=const{Cell::new(null_mut())};
    static PRESSED:Cell<Option<(u32,u32)>>=const{Cell::new(None)};
}

pub fn update() {
    let id = THREAD.load(Acquire);
    if id != 0 {
        unsafe {
            PostThreadMessageW(id, UPDATE, 0, 0);
        }
    }
}
pub fn visible(value: bool) {
    VISIBLE.store(value, Release);
    update();
}
#[tauri::command]
pub fn dismiss_on_click(enabled: bool) {
    ENABLED.store(enabled, Release);
    update();
}
pub fn panel_visible() -> bool {
    VISIBLE.load(Acquire)
}
fn watching() -> bool {
    panel_visible() && ENABLED.load(Acquire)
}

pub struct Listener {
    hook: HHOOK,
    escape: bool,
}
impl Listener {
    pub unsafe fn start(panel: HWND) -> Self {
        PANEL.set(panel);
        let mut msg = MSG::default();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Release);
        update();
        Self {
            hook: null_mut(),
            escape: false,
        }
    }
    pub fn process(&mut self, msg: &MSG, w: &WebviewWindow) -> bool {
        if msg.message == WM_HOTKEY && msg.wParam == 3 {
            if self.escape && VISIBLE.load(Acquire) && !focus::closing() {
                let token = desktop::GENERATION.load(Acquire);
                let _ = w.eval(format!("window.nativeOutside?.({token},true)"));
            }
            return true;
        }
        if msg.message != UPDATE && msg.message != RELEASE {
            return false;
        }
        unsafe {
            let need_escape = VISIBLE.load(Acquire) && GetForegroundWindow() != PANEL.get();
            if need_escape && !self.escape {
                self.escape = RegisterHotKey(null_mut(), 3, MOD_NOREPEAT, VK_ESCAPE as u32) != 0;
                log(if self.escape {
                    "Background Escape registered"
                } else {
                    "Background Escape unavailable"
                });
            } else if !need_escape && self.escape {
                UnregisterHotKey(null_mut(), 3);
                self.escape = false;
            }
            if watching() && self.hook.is_null() {
                self.hook = SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(mouse),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                );
                log(if self.hook.is_null() {
                    "Outside click unavailable"
                } else {
                    "Outside click ready"
                });
            } else if !watching()
                && PRESSED.get().is_none()
                && !self.hook.is_null()
                && UnhookWindowsHookEx(self.hook) != 0
            {
                self.hook = null_mut();
            }
        }
        if msg.message == RELEASE
            && watching()
            && msg.wParam as u32 == desktop::GENERATION.load(Acquire)
            && focus::accepts_input(PANEL.get())
        {
            let _ = w.eval(format!("window.nativeOutside?.({})", msg.wParam));
        }
        true
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        THREAD.store(0, Release);
        if !self.hook.is_null() {
            unsafe {
                UnhookWindowsHookEx(self.hook);
            }
        }
    }
}

fn outside_rect(r: RECT, x: i32, y: i32) -> bool {
    x < r.left || x >= r.right || y < r.top || y >= r.bottom
}

// Never block the mouse hook on WebView IPC. Swallow the matching up even
// if Guide closed the window while the pointer button was down.
unsafe extern "system" fn mouse(code: i32, msg: usize, data: isize) -> isize {
    let pass = || CallNextHookEx(null_mut(), code, msg, data);
    if code < 0 {
        return pass();
    }
    let event = msg as u32;
    if let Some((up, token)) = PRESSED.get() {
        if event == up {
            PRESSED.set(None);
            PostThreadMessageW(GetCurrentThreadId(), RELEASE, token as usize, 0);
            return 1;
        }
        return pass();
    }
    if !matches!(event, WM_LBUTTONDOWN | WM_RBUTTONDOWN) || !watching() {
        return pass();
    }
    let (down, up) = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
        (WM_RBUTTONDOWN, WM_RBUTTONUP)
    } else {
        (WM_LBUTTONDOWN, WM_LBUTTONUP)
    };
    let panel = PANEL.get();
    let mut r = RECT::default();
    if event != down || GetForegroundWindow() != panel || GetWindowRect(panel, &mut r) == 0 {
        return pass();
    }
    let point = (*(data as *const MSLLHOOKSTRUCT)).pt;
    if !outside_rect(r, point.x, point.y) {
        return pass();
    }
    PRESSED.set(Some((up, desktop::GENERATION.load(Acquire))));
    1
}

#[test]
fn outside_click_uses_physical_edges_on_negative_monitors() {
    let r = RECT {
        left: -500,
        top: 5,
        right: -100,
        bottom: 800,
    };
    assert!(!outside_rect(r, -500, 5));
    assert!(!outside_rect(r, -101, 799));
    for (x, y) in [(-501, 6), (-100, 6), (-200, 4), (-200, 800)] {
        assert!(outside_rect(r, x, y));
    }
}
