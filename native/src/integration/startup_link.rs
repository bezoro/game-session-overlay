//! Windows owns link tracking. Check a shortcut in memory and keep its
//! handle until an explicit opt-out has removed that exact file.
use super::ARGS;
use crate::{documents, installation};
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    core::{Interface, HSTRING},
    Win32::{
        System::Com::*,
        UI::Shell::{
            IShellLinkW, SHCreateMemStream, ShellLink, SLGP_RAWPATH, SLR_NOLINKINFO, SLR_NOSEARCH,
            SLR_NOUPDATE, SLR_NO_UI,
        },
    },
};
use windows_sys::Win32::Storage::FileSystem::*;

const CONFLICT: &str = "Another shortcut uses this name. Check the Startup folder.";
const INVALID: &str = "Could not read the Windows shortcut.";
const LIMIT: u64 = 1024 * 1024;

fn decode(buffer: &[u16]) -> OsString {
    OsString::from_wide(buffer.split(|c| *c == 0).next().unwrap_or_default())
}

fn destination(link: &IShellLinkW) -> windows::core::Result<PathBuf> {
    let mut path = vec![0; 32768];
    unsafe { link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)? };
    Ok(decode(&path).into())
}

fn directory(link: &IShellLinkW) -> windows::core::Result<PathBuf> {
    let mut path = vec![0; 32768];
    unsafe { link.GetWorkingDirectory(&mut path)? };
    Ok(decode(&path).into())
}

fn same_local_drive(old: &Path, exe: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = exe.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    old.is_absolute()
        && old.components().next() == exe.components().next()
        && matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3)
}

// No dialog, name-based search or writeback. Windows persists a tracked
// move when the shell launches the link. Reads must not change user files.
fn matches_target(link: &IShellLinkW, exe: &Path) -> windows::core::Result<bool> {
    let mut args = vec![0; 32768];
    unsafe { link.GetArguments(&mut args)? };
    if decode(&args) != ARGS {
        return Ok(false);
    }
    let target = destination(link)?;
    if target == exe {
        return Ok(true);
    }
    // The Shell expands 8.3 aliases and restores the on-disk spelling.
    // Ask it to format only our own path. Never resolve a foreign link just
    // to compare names or assume directories are case-insensitive.
    let expected = destination(&for_executable(exe)?)?;
    if expected.file_name().is_none() {
        return Ok(false);
    }
    if target == expected {
        return Ok(true);
    }
    if installation::installed()
        || target.file_name() != expected.file_name()
        || !same_local_drive(&target, &expected)
        || target.parent() != Some(directory(link)?.as_path())
        || !target
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    {
        return Ok(false);
    }
    let flags = SLR_NO_UI.0 | SLR_NOSEARCH.0 | SLR_NOUPDATE.0 | SLR_NOLINKINFO.0;
    unsafe { link.Resolve(Default::default(), flags as u32 | (500 << 16))? };
    // Resolve can report success even though the old target disappeared.
    Ok(destination(link)? == expected && expected.parent() == Some(directory(link)?.as_path()))
}

fn load(bytes: &[u8]) -> windows::core::Result<IShellLinkW> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistStream = link.cast()?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::empty)?;
        file.Load(&stream)?;
        Ok(link)
    }
}

fn for_executable(exe: &Path) -> windows::core::Result<IShellLinkW> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        Ok(link)
    }
}

fn encode(exe: &Path) -> windows::core::Result<Vec<u8>> {
    unsafe {
        let link = for_executable(exe)?;
        let target = destination(&link)?;
        let folder = target.parent().ok_or_else(windows::core::Error::empty)?;
        link.SetWorkingDirectory(&HSTRING::from(folder))?;
        link.SetArguments(&HSTRING::from(ARGS))?;
        let file: IPersistStream = link.cast()?;
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::empty)?;
        file.Save(&stream, true)?;
        let mut len = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut len))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        if len == 0 || len > LIMIT {
            return Err(windows::core::Error::empty());
        }
        let mut bytes = vec![0; len as usize];
        let mut count = 0;
        stream
            .Read(bytes.as_mut_ptr().cast(), len as u32, Some(&mut count))
            .ok()?;
        if u64::from(count) != len {
            return Err(windows::core::Error::empty());
        }
        Ok(bytes)
    }
}

fn owned(path: &Path, exe: &Path, remove: bool) -> Result<Option<File>, String> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    if remove {
        options.access_mode(FILE_GENERIC_READ | DELETE);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if documents::file_stamp(&file).is_none() {
        return Err(CONFLICT.into());
    }
    let mut bytes = Vec::new();
    (&file)
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.is_empty()
        || bytes.len() as u64 > LIMIT
        || !load(&bytes)
            .and_then(|link| matches_target(&link, exe))
            .unwrap_or(false)
    {
        return Err(CONFLICT.into());
    }
    Ok(Some(file))
}

fn delete(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn registered(path: &Path, exe: &Path) -> Result<bool, String> {
    Ok(owned(path, exe, false)?.is_some())
}

pub(super) fn apply(path: &Path, exe: &Path, desired: Option<bool>) -> Result<bool, String> {
    let _parent = documents::pin_folder(path.parent().ok_or(CONFLICT)?)?;
    match (owned(path, exe, desired == Some(false))?, desired) {
        (None, Some(true)) => {
            let data = encode(exe).map_err(|e| e.to_string())?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .access_mode(FILE_GENERIC_WRITE | DELETE)
                .share_mode(0)
                .open(path)
                .map_err(|e| e.to_string())?;
            if let Err(err) = file.write_all(&data).and_then(|_| file.sync_all()) {
                let _ = delete(&file);
                return Err(err.to_string());
            }
        }
        (Some(file), Some(false)) => delete(&file).map_err(|e| e.to_string())?,
        (link, _) => return Ok(link.is_some()),
    }
    let actual = registered(path, exe)?;
    if Some(actual) != desired {
        return Err("Startup change was not confirmed.".into());
    }
    Ok(actual)
}

#[cfg(test)]
pub(super) fn test_target(path: &Path) -> PathBuf {
    destination(&load(&std::fs::read(path).unwrap()).unwrap()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture {
        root: PathBuf,
        shortcut: PathBuf,
        exe: PathBuf,
    }

    impl Fixture {
        fn create(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("gso-startup-{}-{name}", std::process::id()));
            fs::create_dir(&root).unwrap();
            let folder = root.join("Old folder");
            fs::create_dir(&folder).unwrap();
            let exe = folder.join("Overlay.exe");
            fs::write(&exe, b"fixture only").unwrap();
            let shortcut = root.join("Test.lnk");
            assert!(apply(&shortcut, &exe, Some(true)).unwrap());
            Self {
                root,
                shortcut,
                exe,
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            // Each fixture owns only the unique folder it created above.
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn startup_round_trip_accepts_shell_expansion_of_the_executable_folder() {
        use std::os::windows::ffi::OsStrExt;
        let _com = super::super::apartment().unwrap();
        let fixture = Fixture::create("alias");
        let path = &fixture.shortcut;
        let folder = fixture.exe.parent().unwrap();
        let alternate = fixture.root.join("OLD FOLDER").join("Overlay.exe");
        let input: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut output = vec![0; 32768];
        let count =
            unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) }
                as usize;
        // Windows can return the original path when 8.3 names are disabled.
        assert!(count > 0 && count < output.len());
        let short = PathBuf::from(decode(&output)).join("Overlay.exe");
        for alias in [short, alternate] {
            if !alias.is_file() {
                // This directory may be case-sensitive.
                assert!(apply(path, &alias, Some(false)).is_err());
                continue;
            }
            let original = fs::read(path).unwrap();
            assert!(registered(path, &alias).unwrap());
            assert!(apply(path, &alias, Some(true)).unwrap());
            assert_eq!(fs::read(path).unwrap(), original);
            assert!(!apply(path, &alias, Some(false)).unwrap());
            assert!(apply(path, &alias, Some(true)).unwrap());
            assert!(registered(path, &fixture.exe).unwrap());
        }
    }

    #[test]
    fn cannot_redirect_or_delete_a_copied_or_replaced_shortcut() {
        let _com = super::super::apartment().unwrap();
        let fixture = Fixture::create("copy");
        let new = fixture.root.join("Overlay.exe");
        let path = &fixture.shortcut;
        let original = fs::read(path).unwrap();
        fs::copy(&fixture.exe, &new).unwrap();
        for existing in [true, false] {
            if !existing {
                fs::remove_file(&fixture.exe).unwrap();
            }
            for desired in [None, Some(false), Some(true)] {
                assert!(apply(path, &new, desired).is_err());
                assert_eq!(fs::read(path).unwrap(), original);
            }
        }
        fs::write(path, b"unrelated file").unwrap();
        assert!(apply(path, &new, Some(true)).is_err());
        assert!(apply(path, &new, Some(false)).is_err());
        assert_eq!(fs::read(path).unwrap(), b"unrelated file");
    }

    #[test]
    fn opt_out_requires_the_same_unredirected_file_through_deletion() {
        let _com = super::super::apartment().unwrap();
        let fixture = Fixture::create("replace");
        let path = &fixture.shortcut;
        let duplicate = fixture.root.join("Backup.lnk");
        fs::hard_link(path, &duplicate).unwrap();
        assert!(apply(path, &fixture.exe, Some(false)).is_err());
        assert!(path.is_file() && duplicate.is_file());
        fs::remove_file(&duplicate).unwrap();

        let handle = owned(path, &fixture.exe, true).unwrap().unwrap();
        assert!(fs::rename(path, &duplicate).is_err());
        assert!(fs::write(path, b"unexpected").is_err());
        delete(&handle).unwrap();
        drop(handle);
        assert!(!path.exists());
    }

    #[test]
    #[ignore = "Requires local NTFS link tracking. Uses a temporary shortcut only."]
    fn tracked_move_recognizes_the_same_portable_target_without_writing_on_read() {
        let _com = super::super::apartment().unwrap();
        let fixture = Fixture::create("move");
        let path = &fixture.shortcut;
        let original = fs::read(path).unwrap();
        let folder = fixture.root.join("New folder");
        fs::rename(fixture.exe.parent().unwrap(), &folder).unwrap();
        let moved = folder.join("Overlay.exe");
        assert!(apply(path, &moved, None).unwrap());
        assert!(apply(path, &moved, Some(true)).unwrap());
        assert_eq!(fs::read(path).unwrap(), original);
        assert!(!apply(path, &moved, Some(false)).unwrap());
        assert!(!path.exists() && moved.is_file());
    }
}
