//! A standard host can inherit a running WebView2 browser from the outgoing
//! elevated window. Windows can then focus the host's child while leaving the
//! embedded browser on an inactive input queue. MoveFocus alone succeeds in
//! that state without delivering keyboard focus to the document.
use super::*;
use std::cell::Cell;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
};

struct BrowserWindow {
    hwnd: HWND,
    process: u32,
    thread: u32,
}

impl BrowserWindow {
    // Use the controller's actual browser process and parent. Never depend
    // on Chromium class names, child order or a foreground application's PID.
    fn find(controller: &ICoreWebView2Controller, panel: HWND) -> Option<Self> {
        unsafe extern "system" fn visit(hwnd: HWND, data: isize) -> i32 {
            let browser = &mut *(data as *mut BrowserWindow);
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == browser.process && thread != 0 && IsWindowVisible(hwnd) != 0 {
                browser.hwnd = hwnd;
                browser.thread = thread;
                return 0;
            }
            1
        }
        unsafe {
            let mut parent = windows::Win32::Foundation::HWND::default();
            controller.ParentWindow(&mut parent).ok()?;
            if GetWindowThreadProcessId(parent.0, null_mut()) != GetCurrentThreadId()
                || (panel != parent.0 && IsChild(panel, parent.0) == 0)
            {
                return None;
            }
            let mut browser = Self {
                hwnd: null_mut(),
                process: 0,
                thread: 0,
            };
            controller
                .CoreWebView2()
                .ok()?
                .BrowserProcessId(&mut browser.process)
                .ok()?;
            if browser.process == 0 || browser.process == std::process::id() {
                return None;
            }
            EnumChildWindows(parent.0, Some(visit), (&mut browser as *mut Self) as isize);
            (!browser.hwnd.is_null()).then_some(browser)
        }
    }

    fn current(&self) -> bool {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.hwnd, &mut pid) == self.thread && pid == self.process
        }
    }
}

// Only the window thread can own this link. Keep it for the lifetime of
// the controller, just like the normal implicit parent-child association.
// Detaching while the document is focused takes focus away from the host.
thread_local! {
    static LINK: Cell<Option<BrowserWindow>> = const { Cell::new(None) };
}

pub(crate) fn disconnect() {
    if let Some(browser) = LINK.take() {
        if browser.current() {
            unsafe {
                AttachThreadInput(GetCurrentThreadId(), browser.thread, 0);
            }
        }
    }
}

fn reconnect(panel: HWND, browser: BrowserWindow, current: &impl Fn() -> bool) -> bool {
    let Some(other) = queue(browser.hwnd) else {
        return false;
    };
    if !other.hwndActive.is_null() || !other.hwndFocus.is_null() {
        return false;
    }
    unsafe {
        let own = GetCurrentThreadId();
        if !current()
            || !browser.current()
            || IsChild(panel, browser.hwnd) == 0
            || GetWindowThreadProcessId(panel, null_mut()) != own
            || GetActiveWindow() != panel
        {
            return false;
        }
        if AttachThreadInput(own, browser.thread, 1) == 0 {
            log("webview input link unavailable");
            return false;
        }
        // Both active windows would match if these threads were still
        // linked. Only the verified, disconnected browser can reach here.
        LINK.set(Some(browser));
        log("restored webview input link");
        true
    }
}

pub(super) fn request(
    controller: &ICoreWebView2Controller,
    panel: HWND,
    after_return: bool,
    current: impl Fn() -> bool,
) {
    let restored = after_return
        && BrowserWindow::find(controller, panel)
            .is_some_and(|browser| reconnect(panel, browser, &current));
    if restored {
        // MoveFocus on the already focused wrapper is a no-op. Give the
        // active host focus first so WebView2 can move it into the document.
        unsafe {
            if !current() || GetActiveWindow() != panel {
                return;
            }
            SetFocus(panel);
        }
    }
    if !current() {
        return;
    }
    match unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) } {
        Ok(()) => log("webview focus requested for active panel"),
        Err(error) => log(&format!(
            "webview focus request failed hr={:?}",
            error.code()
        )),
    }
}

#[cfg(test)]
mod tests;
