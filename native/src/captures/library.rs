use super::*;
use serde::{Deserialize, Serialize};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::*;

fn album_name(exe: &str) -> String {
    // Stable across caption changes. The suffix separates identical game names.
    let key = exe
        .to_lowercase()
        .bytes()
        .fold(0xcbf29ce484222325u64, |n, b| {
            (n ^ b as u64).wrapping_mul(0x100000001b3)
        });
    let path = Path::new(exe);
    let name = path
        .ancestors()
        .find(|p| {
            p.parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n.eq_ignore_ascii_case("common"))
        })
        .and_then(Path::file_name)
        .or_else(|| path.file_stem())
        .and_then(|n| n.to_str())
        .unwrap_or("Game");
    let mut label = String::new();
    let mut lower = false;
    for c in name.chars().take(54) {
        if c.is_alphanumeric() {
            if lower && c.is_uppercase() {
                label.push(' ');
            }
            label.push(c)
        } else if !label.ends_with(' ') {
            label.push(' ')
        }
        lower = c.is_lowercase();
    }
    let name = label.trim();
    format!(
        "{} [{key:016x}]",
        if name.is_empty() { "Game" } else { name }
    )
}

pub(super) fn album_on(target: Identity, monitor: usize) -> Option<String> {
    let t = observe(target.handle())?;
    (t.identity == target
        && t.game_library
        && !t.minimized
        && !game_session_overlay::targets::launcher(&t.process)
        && unsafe { MonitorFromWindow(target.handle() as _, MONITOR_DEFAULTTONULL) as usize }
            == monitor
        && monitor != 0)
        .then(|| album_name(&t.executable))
}

fn valid_folder(name: &str) -> bool {
    if name == "Desktop" {
        return true;
    }
    let Some((label, key)) = name.strip_suffix(']').and_then(|s| s.rsplit_once(" [")) else {
        return false;
    };
    !label.is_empty()
        && label.chars().all(|c| c.is_alphanumeric() || c == ' ')
        && key.len() == 16
        && key.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Photo {
    folder: String,
    id: String,
    stamp: Option<String>,
}

fn photo(dir: &Path, id: &str) -> Result<(fs::File, String), String> {
    if !valid_id(id) {
        return Err("Invalid screenshot.".into());
    }
    let f = OpenOptions::new()
        .read(true)
        // Protect the bytes being decoded, but let the Shell recycle a selected
        // file while a previous thumbnail read still owns the old handle.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join(format!("gso-{id}.png")))
        .map_err(|e| e.to_string())?;
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0
        || i.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || i.nNumberOfLinks != 1
    {
        return Err("Unsupported screenshot.".into());
    }
    Ok((
        f,
        format!(
            "{:x}-{:x}-{:x}-{:x}-{:x}-{:x}-{:x}",
            i.dwVolumeSerialNumber,
            i.nFileIndexHigh,
            i.nFileIndexLow,
            i.ftLastWriteTime.dwHighDateTime,
            i.ftLastWriteTime.dwLowDateTime,
            i.nFileSizeHigh,
            i.nFileSizeLow
        ),
    ))
}

#[derive(Serialize)]
pub struct Page {
    photos: Vec<Photo>,
    total: usize,
    album: Option<String>,
    status: Option<&'static str>,
}

fn page(root: &Path, album: Option<String>, all: bool, offset: usize) -> Result<Page, String> {
    let mut out = Page {
        photos: vec![],
        total: 0,
        album,
        status: *RESULT.lock().unwrap(),
    };
    if !root.try_exists().map_err(|e| e.to_string())? {
        return Ok(out);
    }
    let _guard = pin_folder(root)?;
    let mut folders = vec![String::new()];
    if let Some(current) = out.album.as_ref().filter(|_| !all) {
        folders = vec![current.clone()];
    } else {
        for entry in fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
            if let Ok(name) = entry.file_name().into_string() {
                if valid_folder(&name) {
                    folders.push(name);
                }
            }
        }
    }
    let mut entries = vec![];
    for folder in folders {
        let dir = root.join(&folder);
        let Ok(_folder) = pin_folder(&dir) else {
            continue;
        };
        entries.extend(list(&dir)?.into_iter().map(|id| (id, folder.clone())));
    }
    entries.sort_unstable_by(|a, b| b.cmp(a));
    out.total = entries.len();
    for (id, folder) in entries.into_iter().skip(offset).take(12) {
        let dir = root.join(&folder);
        // Keep the slot even when a file is locked or disappeared after
        // enumeration. Removing it would shift the following page boundary.
        let stamp = pin_folder(&dir)
            .and_then(|_folder| photo(&dir, &id))
            .ok()
            .map(|(_, stamp)| stamp);
        out.photos.push(Photo { folder, id, stamp });
    }
    Ok(out)
}

/// Expand the existing panel on its own monitor without creating another input owner.
#[tauri::command]
pub fn viewer_bounds(
    window: WebviewWindow,
    token: u32,
    expanded: bool,
    right: bool,
) -> Result<(), String> {
    let panel = handle(&window);
    if desktop::GENERATION.load(Ordering::Acquire) != token
        || focus::closing()
        || unsafe { IsWindowVisible(panel) == 0 }
    {
        return Err("Session changed.".into());
    }
    if !expanded {
        return desktop::set_side(window, right);
    }
    let r = bounds(unsafe { MonitorFromWindow(panel, MONITOR_DEFAULTTONULL) } as usize)?;
    let ok = unsafe {
        SetWindowPos(
            panel,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        )
    };
    if ok == 0 {
        return Err("Display unavailable.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn gallery(window: WebviewWindow, all: bool, offset: usize) -> Result<Page, String> {
    let root = folder(&window)?;
    let target = *PREV.lock().unwrap();
    let monitor = unsafe { MonitorFromWindow(handle(&window), MONITOR_DEFAULTTONULL) } as usize;
    tauri::async_runtime::spawn_blocking(move || {
        page(
            &root,
            target.and_then(|id| album_on(id, monitor)),
            all,
            offset,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

impl Photo {
    fn open(&self, root: &Path) -> Result<(fs::File, fs::File, fs::File), String> {
        if !self.folder.is_empty() && !valid_folder(&self.folder) {
            return Err("Invalid album.".into());
        }
        let base = pin_folder(root)?;
        let dir = root.join(&self.folder);
        let album = pin_folder(&dir)?;
        let (file, stamp) = photo(&dir, &self.id)?;
        if self.stamp.as_ref() != Some(&stamp) {
            return Err("Screenshot changed.".into());
        }
        Ok((base, album, file))
    }
}

async fn read_image(
    window: WebviewWindow,
    item: Photo,
    token: u32,
    decode: fn(std::io::BufReader<fs::File>) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let dir = folder(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let current = || desktop::GENERATION.load(Ordering::Acquire) == token;
        if !current() {
            return Err("Session changed.".into());
        }
        let (_base, _album, file) = item.open(&dir)?;
        let bytes = decode(std::io::BufReader::new(file))?;
        if !current() {
            return Err("Session changed.".into());
        }
        Ok(bytes)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn preview(window: WebviewWindow, item: Photo, token: u32) -> Result<String, String> {
    let bytes = read_image(window, item, token, |input| thumbnail(input, 320)).await?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[tauri::command]
pub async fn view_screenshot(
    window: WebviewWindow,
    item: Photo,
    token: u32,
) -> Result<tauri::ipc::Response, String> {
    let bytes = read_image(window, item, token, viewer_png).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

// Only the Shell may dispose of a confirmed screenshot. No unlink fallback.
#[tauri::command]
pub async fn recycle(window: WebviewWindow, item: Photo, token: u32) -> Result<(), String> {
    let root = folder(&window)?;
    let panel = handle(&window) as usize;
    let current = move || {
        desktop::GENERATION.load(Ordering::Acquire) == token && focus::accepts_input(panel as _)
    };
    if !current() || flag("--demo") {
        return Err("Session changed.".into());
    }
    let (sender, receiver) = tauri::async_runtime::channel(1);
    std::thread::spawn(move || {
        let _ = sender.blocking_send(recycle_one(&root, &item, current));
    });
    let mut receiver = receiver;
    receiver.recv().await.ok_or("Recycle Bin unavailable.")?
}

fn recycle_one(root: &Path, item: &Photo, current: impl Fn() -> bool) -> Result<(), String> {
    use windows::Win32::{System::Com::*, UI::Shell::*};
    use windows_core::HSTRING;
    let (_root, _album, file) = item.open(root)?;
    let path = root.join(&item.folder).join(format!("gso-{}.png", item.id));
    let unavailable = "Cannot move this screenshot to the Recycle Bin.";
    // Do not recycle unrecognized images or files on removable/network storage.
    let mut input = std::io::BufReader::new(file);
    let _ = thumbnail(&mut input, 64)?;
    drop(input);
    let wide = HSTRING::from(path.as_os_str());
    unsafe {
        let mut drive = [0u16; 260];
        if GetVolumePathNameW(wide.as_ptr(), drive.as_mut_ptr(), drive.len() as u32) == 0
            || GetDriveTypeW(drive.as_ptr()) != 3
        {
            return Err(unavailable.into());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| unavailable)?;
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _apt = Apartment;
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| unavailable)?;
        let shell: IShellItem =
            SHCreateItemFromParsingName(&wide, None).map_err(|_| unavailable)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE
                | FOF_WANTNUKEWARNING
                | FOF_NOCONFIRMATION
                | FOF_SILENT
                | FOF_NOERRORUI,
        )
        .map_err(|_| unavailable)?;
        op.DeleteItem(&shell, None).map_err(|_| unavailable)?;
        drop(item.open(root)?);
        if !current() {
            return Err("Session changed.".into());
        }
        op.PerformOperations().map_err(|_| unavailable)?;
        if op
            .GetAnyOperationsAborted()
            .map_err(|_| unavailable)?
            .as_bool()
            || path.try_exists().unwrap_or(true)
        {
            return Err(unavailable.into());
        }
    }
    Ok(())
}

#[test]
fn albums_separate_games_and_reject_changed_images() {
    let root = env::temp_dir().join(format!(
        "gso-albums-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    let game = album_name(r"C:\Steam\steamapps\common\MonsterHunterWilds\game.exe");
    let other = album_name(r"D:\Steam\steamapps\common\MonsterHunterWilds\game.exe");
    assert!(game.starts_with("Monster Hunter Wilds ["));
    assert_ne!(game, other);
    assert!(!valid_folder("../Desktop"));
    assert!(!valid_folder(r"C:\Windows"));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join(&game)).unwrap();
    let mut files = Vec::new();
    for n in 0..101 {
        let path = root
            .join(&game)
            .join(format!("gso-{}.png", 1700000000000u64 + n));
        fs::File::create_new(&path).unwrap();
        files.push(path);
    }
    let old = root.join("gso-1700000000300.png");
    fs::File::create_new(&old).unwrap();
    let all = page(&root, None, true, 0).unwrap();
    assert_eq!(all.total, 102);
    assert_eq!(all.photos[0].folder, "");
    assert_eq!(page(&root, Some(other), false, 0).unwrap().total, 0);
    let locked = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&files[99])
        .unwrap();
    let first = page(&root, Some(game.clone()), false, 0).unwrap();
    assert_eq!(first.photos.len(), 12);
    assert_eq!(first.photos[1].id, "1700000000099");
    assert!(first.photos[1].stamp.is_none());
    assert!(first.photos[2].stamp.is_some());
    drop(locked);
    assert!(first.photos[1].open(&root).is_err());
    let last = page(&root, Some(game.clone()), false, 96).unwrap();
    assert_eq!(last.total, 101);
    assert_eq!(last.photos.len(), 5);
    let item = last.photos.last().unwrap();
    let read = item.open(&root).unwrap();
    assert!(item.open(&root).is_ok());
    assert!(OpenOptions::new().write(true).open(&files[0]).is_err());
    drop(read);
    fs::write(&files[0], b"replaced").unwrap();
    assert!(item.open(&root).is_err());
    assert!(recycle_one(&root, item, || panic!()).is_err());
    assert_eq!(fs::read(&files[0]).unwrap(), b"replaced");
    for file in files {
        fs::remove_file(file).unwrap()
    }
    fs::remove_file(old).unwrap();
    fs::remove_dir(root.join(game)).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
#[ignore = "Creates a disposable PNG and verifies a Windows Recycle Bin count increase"]
fn live_recycle_fixture() {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    fn count() -> i64 {
        let mut info = SHQUERYRBINFO {
            cbSize: size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        assert_eq!(
            unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) },
            0
        );
        info.i64NumItems
    }
    let root = env::temp_dir().join(format!(
        "gso-recycle-{}",
        windows_core::GUID::new().unwrap().to_u128()
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join("gso-1700000000100.png");
    encode(fs::File::create_new(&path).unwrap(), 2, 2, &[0; 12]).unwrap();
    let entry = page(&root, None, true, 0).unwrap().photos.remove(0);
    assert!(recycle_one(&root, &entry, || false).is_err());
    assert!(path.exists());
    let before = count();
    let active_thumbnail = entry.open(&root).unwrap();
    recycle_one(&root, &entry, || true).unwrap();
    drop(active_thumbnail);
    assert!(!path.exists());
    fs::remove_dir(&root).unwrap();
    assert!(count() > before, "Missing Recycle Bin receipt");
}
