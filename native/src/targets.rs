use serde::Serialize;
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM},
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
    System::Threading::*,
    UI::WindowsAndMessaging::*,
};

/// Owned process or token handle. Window handles are borrowed and never closed here.
struct Owned(HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    hwnd: usize,
    pid: u32,
    created: u64,
    thread: u32,
}

/// A game may replace every window while retaining its process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessInstance {
    pid: u32,
    created: u64,
}

fn running_since(process: HANDLE) -> Option<u64> {
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
}

impl ProcessInstance {
    pub fn key(self) -> String {
        format!("{}-{:x}", self.pid, self.created)
    }

    /// An inaccessible process is not evidence that the game ended.
    pub fn confirmed_exit(self) -> bool {
        use windows_sys::Win32::Foundation::{
            GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0,
        };
        unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                self.pid,
            );
            if raw.is_null() {
                return GetLastError() == ERROR_INVALID_PARAMETER;
            }
            let process = Owned(raw);
            WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0
                || running_since(process.0).is_some_and(|created| self.created != created)
        }
    }
}

impl Identity {
    pub fn instance(self) -> ProcessInstance {
        ProcessInstance {
            pid: self.pid,
            created: self.created,
        }
    }

    pub fn key(self) -> String {
        format!(
            "{:x}-{}-{:x}-{}",
            self.hwnd, self.pid, self.created, self.thread
        )
    }
    pub fn process_id(self) -> u32 {
        self.pid
    }
    /// Re-read ownership just before use. This cannot detect a same-thread
    /// handle reuse in the same process, so never retry a failed operation.
    pub fn current(self) -> bool {
        observe(self.hwnd).is_some_and(|target| target.identity == self)
    }
    pub fn handle(self) -> usize {
        self.hwnd
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    #[serde(skip)]
    pub identity: Identity,
    pub pid: u32,
    pub id: String,
    pub title: String,
    pub process: String,
    pub game_library: bool,
    #[serde(skip)]
    pub executable: String,
    pub elevated: Option<bool>,
    pub minimized: bool,
    pub maximized: bool,
    pub pinned: bool,
}

fn elevation(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut raw = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut raw) == 0 {
            return None;
        }
        let token = Owned(raw);
        let mut data = TOKEN_ELEVATION::default();
        let mut bytes = 0;
        (GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut data as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut bytes,
        ) != 0)
            .then_some(data.TokenIsElevated != 0)
    }
}
pub fn own_elevation() -> Option<bool> {
    elevation(unsafe { GetCurrentProcess() })
}

pub fn observe(handle: usize) -> Option<Target> {
    let h = handle as HWND;
    unsafe {
        if h.is_null() || IsWindowVisible(h) == 0 || GetAncestor(h, GA_ROOT) != h {
            return None;
        }
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(h, &mut pid);
        if thread == 0 || pid == 0 || pid == std::process::id() {
            return None;
        }
        let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if style & WS_EX_APPWINDOW == 0
            && (style & WS_EX_TOOLWINDOW != 0 || !GetWindow(h, GW_OWNER).is_null())
        {
            return None;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        ) >= 0
            && cloaked != 0
        {
            return None;
        }
        let mut caption = [0u16; 1024];
        let count = GetWindowTextW(h, caption.as_mut_ptr(), caption.len() as i32);
        if count <= 0 {
            return None;
        }
        let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if raw.is_null() {
            return None;
        }
        let process = Owned(raw);
        let created = running_since(process.0)?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len) == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&path[..len as usize]);
        let identity = Identity {
            hwnd: handle,
            pid,
            thread,
            created,
        };
        let mut owner = 0;
        if GetWindowThreadProcessId(h, &mut owner) != thread || owner != pid {
            return None;
        }
        Some(Target {
            identity,
            game_library: in_game_library(&name),
            pid,
            id: identity.key(),
            title: String::from_utf16_lossy(&caption[..count as usize]),
            process: name.rsplit('\\').next()?.to_owned(),
            executable: name,
            elevated: elevation(process.0),
            minimized: IsIconic(h) != 0,
            maximized: IsZoomed(h) != 0,
            pinned: style & WS_EX_TOPMOST != 0,
        })
    }
}

/// Returns a fresh z-ordered list. Inaccessible, hidden and untitled windows are omitted.
pub fn discover() -> Result<Vec<Target>, String> {
    unsafe extern "system" fn collect(h: HWND, ctx: LPARAM) -> i32 {
        // EnumWindows invokes this callback synchronously while handles is borrowed.
        unsafe {
            (*(ctx as *mut Vec<usize>)).push(h as usize);
        }
        1
    }
    let mut handles: Vec<usize> = Vec::new();
    if unsafe { EnumWindows(Some(collect), (&mut handles as *mut Vec<usize>) as LPARAM) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(handles.into_iter().filter_map(observe).collect())
}

pub fn launcher(process: &str) -> bool {
    launcher_group(process).is_some()
}

pub fn launcher_group(process: &str) -> Option<&'static str> {
    match process.to_ascii_lowercase().as_str() {
        "playnite.fullscreenapp.exe" | "playnite.desktopapp.exe" => Some("playnite"),
        "steam.exe" | "steamwebhelper.exe" => Some("steam"),
        "epicgameslauncher.exe" => Some("epic"),
        "galaxyclient.exe" => Some("gog"),
        _ => None,
    }
}

// The session card may represent a game behind its launcher. Keep PREV
// independent so Back still returns to the window that opened the overlay.
// discover() supplies z-order as the tie breaker for multiple games.
pub fn card_target(windows: &[Target], previous: Option<Identity>) -> Option<&Target> {
    windows
        .iter()
        .filter(|t| t.game_library && !launcher(&t.process))
        .min_by_key(|t| (t.minimized, Some(t.identity) != previous))
        .or_else(|| windows.iter().find(|t| Some(t.identity) == previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_prefers_a_running_game_over_a_launcher() {
        let make = |pid, process: &str, game_library, minimized| {
            let identity = Identity {
                hwnd: pid as usize,
                pid,
                created: 1,
                thread: 1,
            };
            Target {
                identity,
                id: identity.key(),
                pid,
                process: process.into(),
                executable: process.into(),
                title: process.into(),
                game_library,
                minimized,
                pinned: false,
                maximized: false,
                elevated: None,
            }
        };
        let mut windows = [
            make(1, "Playnite.FullscreenApp.exe", true, false),
            make(2, "first.exe", true, true),
            make(3, "second.exe", true, false),
        ];
        let previous = Some(windows[0].identity);
        assert_eq!(card_target(&windows, previous).unwrap().pid, 3);
        windows[0].process = "Playnite.DesktopApp.exe".into();
        assert_eq!(card_target(&windows, previous).unwrap().pid, 3);
        windows[1].minimized = false;
        assert_eq!(
            card_target(&windows, Some(windows[2].identity))
                .unwrap()
                .pid,
            3
        );
        assert_eq!(card_target(&windows, previous).unwrap().pid, 2);
        assert_eq!(card_target(&windows[..1], previous).unwrap().pid, 1);
        assert!(card_target(&[], previous).is_none());
    }

    #[test]
    fn rejects_invalid_windows() {
        assert!(observe(0).is_none());
    }
    #[test]
    fn process_lifetime_is_independent_of_windows_and_pid_reuse() {
        let id = Identity {
            hwnd: 1,
            thread: 2,
            pid: std::process::id(),
            created: running_since(unsafe { GetCurrentProcess() }).unwrap(),
        };
        assert!(!id.instance().confirmed_exit());
        let replacement = Identity {
            hwnd: 3,
            thread: 4,
            ..id
        };
        assert_eq!(replacement.instance(), id.instance());
        let reused = Identity {
            created: id.created - 1,
            ..id
        };
        assert_ne!(reused.instance().key(), id.instance().key());
        assert!(reused.instance().confirmed_exit());
    }

    #[test]
    fn stale_identity_is_not_reused() {
        let t = Identity {
            hwnd: 42,
            pid: 2,
            thread: 3,
            created: 4,
        };
        for other in [
            Identity { created: 5, ..t },
            Identity { pid: 5, ..t },
            Identity { thread: 5, ..t },
            Identity { hwnd: 5, ..t },
        ] {
            assert_ne!(t.key(), other.key());
        }
    }
    #[test]
    fn desktop_discovery_has_unique_keys() {
        let items = discover().unwrap();
        let ids: std::collections::HashSet<_> = items.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), items.len());
        assert!(items
            .iter()
            .all(|t| !t.title.is_empty() && !t.process.contains('\\')));
        for t in items {
            assert!(!Identity {
                created: t.identity.created.wrapping_add(1),
                ..t.identity
            }
            .current())
        }
    }
}

fn in_game_library(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        r"\steamapps\common\",
        r"\gog games\",
        r"\xboxgames\",
        r"\epic games\",
    ]
    .iter()
    .any(|folder| lower.contains(folder))
        && !lower.contains(r"\epic games\launcher\")
        && !lower.contains(r"\steamapps\common\steamworks shared\")
}
