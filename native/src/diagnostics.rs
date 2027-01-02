//! The last 128 anonymous events live only in this process. File output is
//! opt-in and runs on a worker. Never include titles, paths, text or raw input.
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs::OpenOptions,
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, SyncSender},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetSystemTime};

const MAX_BYTES: u64 = 1024 * 1024;
const CAPACITY: usize = 128;
const HEADER: &[u8] = b"0 Game Session Overlay diagnostics\n";
static SESSION: OnceLock<Recorder> = OnceLock::new();
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

// Stamp when observed, before an optional write can be queued. Keep a single
// sanitized line per event, including when the last character spans bytes.
fn entry(event: &str) -> String {
    let mut time = SYSTEMTIME::default();
    unsafe { GetSystemTime(&mut time) };
    let text = event[..event.floor_char_boundary(448)].replace(['\n', '\r', '\0'], " ");
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z {text}",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    )
}

fn remember(recent: &mut VecDeque<String>, line: String) {
    if recent.len() == CAPACITY {
        recent.pop_front();
    }
    recent.push_back(line);
}

// Only the focused, current panel can request this copy. Never read an
// existing log, which can include other sessions or unrelated file contents.
#[tauri::command]
pub fn recent_diagnostics(window: tauri::WebviewWindow, token: u32) -> Result<Vec<String>, String> {
    if !super::desktop::owns_dispatch(token, super::handle(&window) as usize) {
        return Err("Session changed.".into());
    }
    Ok(RECENT.lock().unwrap().iter().cloned().collect())
}

#[derive(Default)]
struct Counters {
    dropped: AtomicU64,
    failures: AtomicU64,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Health {
    enabled: bool,
    dropped_events: u64,
    write_failures: u64,
}

enum Event {
    Line(String),
    Drain(mpsc::Sender<()>),
}

struct Recorder {
    start: Instant,
    tx: SyncSender<Event>,
    counters: Arc<Counters>,
}

impl Recorder {
    fn start(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::sync_channel(CAPACITY);
        let counters = Arc::new(Counters::default());
        let worker = counters.clone();
        let start = Instant::now();
        let spawned = std::thread::Builder::new()
            .name("session-log".into())
            .spawn(move || {
                for event in rx {
                    match event {
                        Event::Line(line) => {
                            // Opening each time also recovers from a temporarily
                            // locked file without delaying any other operation.
                            if append(&path, line.as_bytes()).is_err() {
                                worker.failures.fetch_add(1, Relaxed);
                            }
                        }
                        Event::Drain(ack) => {
                            let _ = ack.send(());
                        }
                    }
                }
            });
        if spawned.is_err() {
            counters.failures.fetch_add(1, Relaxed);
        }
        Self {
            start,
            tx,
            counters,
        }
    }

    fn record(&self, text: &str) {
        let line = format!("{} {text}\n", self.start.elapsed().as_millis());
        if self.tx.try_send(Event::Line(line)).is_err() {
            self.counters.dropped.fetch_add(1, Relaxed);
        }
    }

    fn drain(&self) -> bool {
        let (tx, rx) = mpsc::channel();
        self.tx.try_send(Event::Drain(tx)).is_ok()
            && rx.recv_timeout(Duration::from_millis(200)).is_ok()
    }
}

pub fn start() {
    if super::flag("--verify") || super::flag("--diagnostics") {
        if let Ok(exe) = std::env::current_exe() {
            SESSION.get_or_init(|| Recorder::start(exe.with_file_name("session.log")));
        }
    }
}

pub fn log(event: &str) {
    let line = entry(event);
    if let Some(recorder) = SESSION.get() {
        recorder.record(&line);
    }
    remember(&mut RECENT.lock().unwrap(), line);
}

pub fn health() -> Health {
    let stats = SESSION.get().map(|r| &r.counters);
    Health {
        enabled: stats.is_some(),
        dropped_events: stats.map_or(0, |s| s.dropped.load(Relaxed)),
        write_failures: stats.map_or(0, |s| s.failures.load(Relaxed)),
    }
}

// Only at process exit. A blocked volume must not hold up shutdown or UAC.
pub fn finish() {
    if let Some(recorder) = SESSION.get() {
        let _ = recorder.drain();
    }
}

// Recognize the first event of older portable builds, too.
fn recognized(head: &[u8]) -> bool {
    let first = head.split(|b| *b == b'\n').next().unwrap_or_default();
    head.starts_with(HEADER)
        || std::str::from_utf8(first).is_ok_and(|s| {
            s.split_once(' ').is_some_and(|(time, event)| {
                time.parse::<u64>().is_ok()
                    && matches!(event, "starting" | "existing native instance")
            })
        })
}

// Compact only our own log and only through the verified file handle.
// A hard link, reparse point or unexpected file must never be truncated.
fn append(path: &Path, line: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file owns the handle and is kept open without write/delete sharing.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.nNumberOfLinks != 1 || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let length = file.metadata()?.len();
    if length == 0 {
        file.write_all(HEADER)?;
    } else {
        let mut head = [0; 128];
        let prefix = &mut head[..length.min(128) as usize];
        file.read_exact(prefix)?;
        if !recognized(prefix) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if length + line.len() as u64 > MAX_BYTES {
        file.seek(SeekFrom::End(-((MAX_BYTES / 2) as i64)))?;
        let mut tail = Vec::with_capacity((MAX_BYTES / 2) as usize);
        Read::by_ref(&mut file)
            .take(MAX_BYTES / 2)
            .read_to_end(&mut tail)?;
        let complete = tail
            .iter()
            .position(|c| *c == b'\n')
            .map_or(tail.len(), |i| i + 1);
        file.rewind()?;
        file.write_all(HEADER)?;
        file.write_all(&tail[complete..])?;
        let retained = file.stream_position()?;
        file.set_len(retained)?;
    }
    file.seek(SeekFrom::End(0))?;
    file.write_all(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicU32;
    fn temporary() -> PathBuf {
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "gso-diagnostic-{}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir(&root).unwrap();
        root.join("session.log")
    }

    #[test]
    fn timeline_retains_only_the_latest_events_in_capture_order() {
        let mut recent = VecDeque::new();
        for index in 0..CAPACITY + 9 {
            remember(&mut recent, entry(&format!("observation {index}")));
        }
        assert_eq!(recent.len(), 128);
        assert!(recent.front().unwrap().ends_with(" observation 9"));
        assert!(recent.back().unwrap().ends_with(" observation 136"));
    }

    #[test]
    fn events_have_a_utc_timestamp_and_one_bounded_utf8_line() {
        let line = entry(&format!("a\nb\r\0{}", "🎮".repeat(200)));
        assert!(line.len() <= 25 + 448);
        assert_eq!(&line[23..30], "Z a b  ");
        for (index, separator) in [
            (4, '-'),
            (7, '-'),
            (10, 'T'),
            (13, ':'),
            (16, ':'),
            (19, '.'),
        ] {
            assert_eq!(line.as_bytes()[index], separator as u8);
        }
        assert!(!line.contains(['\n', '\r', '\0']));
    }

    #[test]
    fn locked_file_does_not_block_input_and_the_next_write_recovers() {
        let path = temporary();
        let lock = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let log = Recorder::start(path.clone());
        log.record("locked");
        assert!(log.drain());
        assert_eq!(log.counters.failures.load(Relaxed), 1);
        drop(lock);
        log.record("starting");
        log.record(&entry(&format!("ready\r\nextra\0{}", "🎮".repeat(200))));
        assert!(log.drain());
        let content = fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 3);
        assert!(content.contains("ready  extra "));
        assert!(content.len() < 600);
        assert_eq!(log.counters.failures.load(Relaxed), 1);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn saturated_queue_drops_only_the_new_event() {
        let (tx, rx) = mpsc::sync_channel(1);
        let log = Recorder {
            tx,
            counters: Arc::default(),
            start: Instant::now(),
        };
        log.record("starting");
        log.record("dropped");
        assert_eq!(log.counters.dropped.load(Relaxed), 1);
        assert!(matches!(rx.recv().unwrap(), Event::Line(s) if s.ends_with(" starting\n")));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn bounds_history_and_preserves_a_locked_or_unrecognized_destination() {
        let path = temporary();
        fs::write(&path, b"other application").unwrap();
        assert!(append(&path, b"1 ignored\n").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"other application");
        let unrelated = vec![42; MAX_BYTES as usize];
        fs::write(&path, &unrelated).unwrap();
        assert!(append(&path, b"2 ignored\n").is_err());
        assert_eq!(fs::read(&path).unwrap(), unrelated);
        let mut original = String::from("0 starting\n");
        original.push_str(&"1 panel hidden\n".repeat(MAX_BYTES as usize / 15));
        original.push_str("2 most recent\n");
        fs::write(&path, &original).unwrap();
        append(&path, b"3 ready\n").unwrap();
        let retained = fs::read_to_string(&path).unwrap();
        assert!(retained.starts_with("0 Game Session Overlay diagnostics\n1 panel hidden\n"));
        assert!(retained.ends_with("2 most recent\n3 ready\n"));
        assert!(retained.len() < MAX_BYTES as usize);
        let alias = path.with_extension("other");
        fs::hard_link(&path, &alias).unwrap();
        assert!(append(&path, b"4 ignored\n").is_err());
        assert_eq!(fs::read_to_string(&alias).unwrap(), retained);
        fs::remove_file(alias).unwrap();
        fs::remove_file(&path).unwrap();
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }
}
