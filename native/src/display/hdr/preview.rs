use super::{connected, header, read_screens, Screen, State};
use std::{
    sync::{atomic::Ordering, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, WebviewWindow};
use windows_sys::Win32::Devices::Display::{
    DisplayConfigSetDeviceInfo, DISPLAYCONFIG_DEVICE_INFO_HEADER,
};

// SDK 26100 wingdi.h, DISPLAYCONFIG_SET_HDR_STATE. Using the older
// SET_ADVANCED_COLOR_STATE here would also target wide-gamut SDR.
#[repr(C)]
struct HdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    enabled: u32,
}
const SET_HDR_STATE: i32 = 16;
const CONFIRMATION: Duration = Duration::from_secs(15);
const CHANGED: &str = "Display or HDR setting changed. Check Display details.";
const CHECK: &str = "Could not confirm HDR recovery. Check Windows display settings.";

// No monitor handle or target ID from the WebView is used for the write.
// Resolve the exact monitor interface and display path on every access.
fn resolve(route: &str) -> Option<Screen> {
    let mut current = read_screens(0, connected())
        .into_iter()
        .filter(|s| s.route.as_deref() == Some(route));
    let screen = current.next()?;
    current.next().is_none().then_some(screen)
}

fn set(screen: &Screen, enabled: bool) -> Result<(), String> {
    let target = screen.target.as_ref().ok_or(CHANGED)?;
    let packet = HdrState {
        header: header::<HdrState>(SET_HDR_STATE, target),
        enabled: u32::from(enabled),
    };
    let status = unsafe { DisplayConfigSetDeviceInfo(&packet.header) };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Windows could not switch HDR (error {status})."))
    }
}

impl Screen {
    pub(super) fn confirmed(&self, enabled: bool) -> bool {
        self.preference == Some(enabled)
            && matches!(
                (&self.hdr, enabled),
                (State::On, true) | (State::Off, false)
            )
    }
}

fn observed(read: &impl Fn() -> Option<Screen>, enabled: bool, timeout: Duration) -> bool {
    let until = Instant::now() + timeout;
    loop {
        if read().is_some_and(|s| s.confirmed(enabled)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// read() is bound to one route throughout. Never pick another display as
// fallback, including when the original disappears during confirmation.
fn preview(
    enabled: bool,
    read: impl Fn() -> Option<Screen>,
    write: impl Fn(&Screen, bool) -> Result<(), String>,
    permitted: impl Fn() -> bool,
    confirm: impl FnOnce() -> bool,
    settle: Duration,
) -> Result<bool, String> {
    let before = read().filter(|s| s.confirmed(!enabled)).ok_or(CHANGED)?;
    if !permitted() {
        return Err("Session changed.".into());
    }
    write(&before, enabled)?;
    let changed = observed(&read, enabled, settle);
    if changed
        && permitted()
        && confirm()
        && read().is_some_and(|s| s.confirmed(enabled))
        && permitted()
    {
        return Ok(true);
    }
    // Restore only our own change. Another Windows client may already have
    // restored the original preference while the prompt was visible.
    let current = read().ok_or(CHECK)?;
    match current.preference {
        Some(value) if value == enabled => write(&current, !enabled).map_err(|_| CHECK)?,
        Some(_) => (),
        None => return Err(CHECK.into()),
    }
    if !observed(&read, !enabled, settle) {
        return Err(CHECK.into());
    }
    if !changed {
        return Err("Windows did not activate the requested HDR mode.".into());
    }
    Ok(false)
}

fn wait_for_answer(
    deadline: Instant,
    current: impl Fn() -> bool,
    answer: impl Fn() -> Option<bool>,
    unchanged: impl Fn() -> bool,
) -> bool {
    let mut next_check = Instant::now();
    while current() && Instant::now() < deadline {
        if let Some(keep) = answer() {
            return keep;
        }
        if Instant::now() >= next_check {
            if !unchanged() {
                return false;
            }
            next_check = Instant::now() + Duration::from_millis(500);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[derive(Default)]
struct Pending {
    token: u32,
    request: u32,
    answer: Option<bool>,
    exit: Option<i32>,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

// App exit is deferred only until the native worker finishes restoration.
// A suspended WebView cannot prevent timeout or keep an unconfirmed mode.
pub fn defer_exit(code: Option<i32>) -> bool {
    let mut slot = PENDING.lock().unwrap();
    if let Some(active) = slot.as_mut() {
        active.exit = Some(code.unwrap_or(0));
        active.answer = Some(false);
        return true;
    }
    false
}

#[tauri::command]
pub fn answer_hdr(token: u32, request: u32, keep: bool) {
    let mut slot = PENDING.lock().unwrap();
    if let Some(p) = slot
        .as_mut()
        .filter(|p| p.token == token && p.request == request && p.answer.is_none())
    {
        p.answer = Some(keep);
    }
}

#[tauri::command]
pub async fn preview_hdr(
    window: WebviewWindow,
    token: u32,
    route: String,
    enabled: bool,
    ready: Channel<u32>,
) -> Result<bool, String> {
    use crate::{desktop::GENERATION, flag, focus, handle};
    let owner = handle(&window) as usize;
    if flag("--demo")
        || !focus::accepts_input(owner as _)
        || token != GENERATION.load(Ordering::Acquire)
    {
        return Err("Session changed.".into());
    }
    {
        let mut slot = PENDING.lock().unwrap();
        if slot.is_some() {
            return Err("An HDR change is already in progress.".into());
        }
        *slot = Some(Pending {
            token,
            request: ready.id(),
            ..Default::default()
        });
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let current = || token == GENERATION.load(Ordering::Acquire) && !focus::closing();
        let answer = || PENDING.lock().unwrap().as_ref().and_then(|p| p.answer);
        let permitted = || current() && focus::accepts_input(owner as _) && answer() != Some(false);
        preview(
            enabled,
            || resolve(&route),
            set,
            permitted,
            || {
                let start = Instant::now();
                if ready.send(CONFIRMATION.as_secs() as u32).is_err() {
                    return false;
                }
                wait_for_answer(start + CONFIRMATION, current, answer, || {
                    resolve(&route).is_some_and(|s| s.confirmed(enabled))
                })
            },
            Duration::from_secs(3),
        )
    })
    .await;
    let exit = PENDING.lock().unwrap().take().and_then(|p| p.exit);
    if let Some(code) = exit {
        use tauri::Manager;
        window.app_handle().exit(code);
    }
    result.map_err(|_| CHECK.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn display(on: bool) -> Screen {
        Screen {
            id: "tv".into(),
            name: "TV".into(),
            resolution: None,
            host: false,
            hz: Some(120.),
            hdr: if on { State::On } else { State::Off },
            route: Some("tv:1".into()),
            target: None,
            preference: Some(on),
            writable: true,
        }
    }

    #[test]
    fn switch_both_directions_and_revert_on_cancel_or_lost_session() {
        assert_eq!(size_of::<HdrState>(), 24);
        for start in [true, false] {
            for (accept, lost) in [(true, false), (false, false), (true, true)] {
                let mode = Cell::new(start);
                let current = Cell::new(true);
                let history = RefCell::new(Vec::new());
                let result = preview(
                    !start,
                    || Some(display(mode.get())),
                    |s, next| {
                        assert_eq!(s.id, "tv");
                        assert!(s.confirmed(!next));
                        history.borrow_mut().push(next);
                        mode.set(next);
                        Ok(())
                    },
                    || current.get(),
                    || {
                        assert_ne!(mode.get(), start);
                        current.set(!lost);
                        accept
                    },
                    Duration::ZERO,
                );
                let keep = accept && !lost;
                assert_eq!(result, Ok(keep));
                assert_eq!(mode.get(), if keep { !start } else { start });
                assert_eq!(
                    history.into_inner(),
                    if keep {
                        vec![!start]
                    } else {
                        vec![!start, start]
                    }
                );
            }
        }
    }

    #[test]
    fn no_write_on_stale_state_or_lost_target() {
        for screen in [None, Some(true), Some(false)] {
            let result = preview(
                true,
                || screen.map(display),
                |_, _| panic!("unexpected write"),
                || false,
                || panic!("unexpected confirmation"),
                Duration::ZERO,
            );
            assert!(result.is_err());
        }
        let mode = Cell::new(Some(false));
        let result = preview(
            true,
            || mode.get().map(display),
            |_, enabled| {
                assert!(enabled, "do not choose a fallback display");
                mode.set(Some(true));
                Ok(())
            },
            || true,
            || {
                mode.set(None);
                true
            },
            Duration::ZERO,
        );
        assert_eq!(result, Err(CHECK.to_owned()));
    }

    #[test]
    fn user_preference_without_active_hdr_is_not_success() {
        let preference = Cell::new(false);
        let result = preview(
            true,
            || {
                let mut s = display(false);
                s.preference = Some(preference.get());
                Some(s)
            },
            |_, enabled| {
                preference.set(enabled);
                Ok(())
            },
            || true,
            || panic!("no active mode"),
            Duration::ZERO,
        );
        assert!(result.is_err());
        assert!(!preference.get());
    }

    #[test]
    fn external_restore_does_not_trigger_a_second_write() {
        let mode = Cell::new(true);
        let result = preview(
            false,
            || Some(display(mode.get())),
            |_, enabled| {
                assert!(!enabled);
                mode.set(enabled);
                Ok(())
            },
            || true,
            || {
                mode.set(true);
                true
            },
            Duration::ZERO,
        );
        assert_eq!(result, Ok(false));
    }

    #[test]
    fn timeout_disconnect_and_exit_override_confirmation() {
        assert!(!wait_for_answer(
            Instant::now(),
            || true,
            || Some(true),
            || true
        ));
        assert!(!wait_for_answer(
            Instant::now() + CONFIRMATION,
            || true,
            || None,
            || false
        ));
        *PENDING.lock().unwrap() = Some(Pending {
            token: 1,
            request: 7,
            ..Default::default()
        });
        answer_hdr(1, 8, true);
        answer_hdr(0, 7, true);
        assert!(PENDING.lock().unwrap().as_ref().unwrap().answer.is_none());
        answer_hdr(1, 7, true);
        assert!(defer_exit(Some(42)));
        let pending = PENDING.lock().unwrap().take().unwrap();
        assert_eq!(pending.answer, Some(false));
        assert_eq!(pending.exit, Some(42));
        assert!(!defer_exit(None));
    }
}
