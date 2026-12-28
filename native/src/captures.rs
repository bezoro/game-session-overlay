use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::Ordering,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::RECT;

static RESULT: Mutex<Option<&'static str>> = Mutex::new(None);

#[cfg(test)]
mod viewer_check;
#[cfg(test)]
use viewer_check::folder;

#[cfg(not(test))]
fn folder(window: &WebviewWindow) -> Result<PathBuf, String> {
    Ok(window
        .app_handle()
        .path()
        .picture_dir()
        .map_err(|e| e.to_string())?
        .join("Game Session Overlay"))
}
fn valid_id(id: &str) -> bool {
    id.len() == 13 && id.bytes().all(|b| b.is_ascii_digit())
}
fn list(dir: &std::path::Path) -> Result<Vec<String>, String> {
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let mut ids = Vec::new();
    for f in files.flatten() {
        let name = f.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("gso-"))
            .and_then(|s| s.strip_suffix(".png"))
            .filter(|s| valid_id(s))
        {
            if f.file_type().is_ok_and(|t| t.is_file()) {
                ids.push(id.to_owned());
            }
        }
    }
    ids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(ids)
}

pub mod library;
use crate::documents::pin_folder;
use library::album_on;

fn screenshot_reader<R: std::io::BufRead + std::io::Seek>(
    input: R,
) -> Result<png::Reader<R>, String> {
    let mut decoder = png::Decoder::new(input);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if info.interlaced
        || info.animation_control.is_some()
        || info.color_type != png::ColorType::Rgb
        || info.bit_depth != png::BitDepth::Eight
        || w > 16384
        || h > 16384
        || u64::from(w) * u64::from(h) > 34_000_000
    {
        return Err("Unsupported screenshot".into());
    }
    Ok(reader)
}

// Keep only sampled RGB rows while generating the grid or a reduced preview.
fn thumbnail(input: impl std::io::BufRead + std::io::Seek, limit: u32) -> Result<Vec<u8>, String> {
    let mut reader = screenshot_reader(input)?;
    let (w, h) = (reader.info().width, reader.info().height);
    let step = w.max(h).div_ceil(limit);
    let mut pixels = Vec::with_capacity((w.div_ceil(step) * h.div_ceil(step) * 3) as usize);
    for y in 0..h {
        let row = reader
            .next_row()
            .map_err(|e| e.to_string())?
            .ok_or("Missing image row")?;
        if y % step == 0 {
            for pixel in row.data().as_chunks::<3>().0.iter().step_by(step as usize) {
                pixels.extend_from_slice(pixel);
            }
        }
    }
    let mut bytes = Vec::new();
    encode(&mut bytes, w.div_ceil(step), h.div_ceil(step), &pixels)?;
    Ok(bytes)
}

// The viewer decodes the compressed PNG once in WebView. Bound both the
// transfer and decoded surface, even for an image replaced outside the app.
fn viewer_png(mut input: impl std::io::BufRead + std::io::Seek) -> Result<Vec<u8>, String> {
    use std::io::{Read, SeekFrom};
    let (width, height) = {
        let reader = screenshot_reader(&mut input)?;
        (reader.info().width, reader.info().height)
    };
    let size = input.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    input.rewind().map_err(|e| e.to_string())?;
    let edge = width.max(height);
    if edge > 4096 || u64::from(width) * u64::from(height) > 4096 * 2160 || size > 32 * 1024 * 1024
    {
        // The reader accepts up to 34 million pixels. Sampling at least every
        // other row and column also caps square and ultrawide captures.
        return thumbnail(input, 4096.min(edge.div_ceil(2)));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    input
        .take(size)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != size || !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
        return Err("Incomplete screenshot.".into());
    }
    Ok(bytes)
}

pub struct Request {
    owner: usize,
    target: Identity,
    monitor: usize,
    bounds: RECT,
    dir: PathBuf,
}
fn bounds(monitor: usize) -> Result<RECT, String> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor as _, &mut info) } == 0 {
        return Err("Display unavailable.".into());
    }
    Ok(info.rcMonitor)
}
impl Request {
    pub fn prepare(window: &WebviewWindow) -> Result<Self, String> {
        let owner = handle(window);
        let monitor = unsafe { MonitorFromWindow(owner, MONITOR_DEFAULTTONULL) } as usize;
        let target = PREV.lock().unwrap().ok_or("No previous window.")?;
        Ok(Self {
            owner: owner as usize,
            target,
            monitor,
            bounds: bounds(monitor)?,
            dir: folder(window)?,
        })
    }
    pub fn finish(self, token: u32, released: bool) {
        *RESULT.lock().unwrap() = Some("Saving screenshot…");
        std::thread::spawn(move || {
            let result = if released {
                self.save(token)
            } else {
                Err("Input timeout".into())
            };
            *RESULT.lock().unwrap() = Some(if result.is_ok() {
                "Screenshot saved"
            } else {
                "Capture failed · Check display and window focus"
            });
        });
    }
    fn ready(&self, token: u32) -> bool {
        let r = self.bounds;
        desktop::GENERATION.load(Ordering::Acquire) == token
            && self.target.current()
            && unsafe {
                IsWindowVisible(self.owner as _) == 0
                    && GetForegroundWindow() as usize == self.target.handle()
            }
            && bounds(self.monitor).is_ok_and(|now| {
                (now.left, now.top, now.right, now.bottom) == (r.left, r.top, r.right, r.bottom)
            })
    }
    fn save(&self, token: u32) -> Result<(), String> {
        for _ in 0..20 {
            if self.ready(token) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if unsafe { DwmFlush() } < 0 || !self.ready(token) {
            return Err("Session changed".into());
        }
        let r = self.bounds;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let album = album_on(self.target, self.monitor);
        let pixels = read_pixels(r, w, h)?;
        if !self.ready(token) {
            return Err("Session changed".into());
        }
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let album = if album_on(self.target, self.monitor) == album {
            album
        } else {
            None
        };
        let name = album.as_deref().unwrap_or("Desktop");
        let dir = self.dir.join(name);
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let _root = pin_folder(&self.dir)?;
        if let Err(e) = fs::create_dir(&dir) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.to_string());
            }
        }
        let _folder = pin_folder(&dir)?;
        let temp = dir.join(format!("gso-{id}.tmp"));
        let file = fs::File::create_new(&temp).map_err(|e| e.to_string())?;
        let result = encode(file, w as u32, h as u32, &pixels).and_then(|_| {
            let final_path = dir.join(format!("gso-{id}.png"));
            use std::os::windows::ffi::OsStrExt;
            let wide = |p: &PathBuf| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
            if unsafe {
                windows_sys::Win32::Storage::FileSystem::MoveFileW(
                    wide(&temp).as_ptr(),
                    wide(&final_path).as_ptr(),
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(())
        });
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

pub(super) fn encode(
    file: impl std::io::Write,
    w: u32,
    h: u32,
    pixels: &[u8],
) -> Result<(), String> {
    let mut encoder = png::Encoder::new(file, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

fn read_pixels(r: RECT, w: i32, h: i32) -> Result<Vec<u8>, String> {
    render_rgb(w, h, |screen, dc| unsafe {
        BitBlt(dc, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT) != 0
    })
}

pub(super) fn render_rgb(
    w: i32,
    h: i32,
    draw: impl FnOnce(HDC, HDC) -> bool,
) -> Result<Vec<u8>, String> {
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 34_000_000 {
        return Err("Invalid display size".into());
    }
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err("Desktop unavailable".into());
        }
        let dc = CreateCompatibleDC(screen);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
        let mut pixels = Vec::new();
        if !dc.is_null() && !bitmap.is_null() && !data.is_null() {
            let old = SelectObject(dc, bitmap);
            if !old.is_null() {
                if draw(screen, dc) && GdiFlush() != 0 {
                    // The top-down DIB owns the BGRA bytes until DeleteObject.
                    let bytes = std::slice::from_raw_parts(data.cast::<u8>(), (w * h * 4) as usize);
                    pixels.reserve((w * h * 3) as usize);
                    for [blue, green, red, _] in bytes.as_chunks::<4>().0 {
                        pixels.extend_from_slice(&[*red, *green, *blue]);
                    }
                }
                SelectObject(dc, old);
            }
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        ReleaseDC(null_mut(), screen);
        if pixels.is_empty() {
            Err("Desktop copy failed".into())
        } else {
            Ok(pixels)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gallery_only_accepts_capture_names() {
        for invalid in [
            "../1234567890",
            "1234567890123.png",
            "123456789012",
            "12345678901:2",
        ] {
            assert!(!valid_id(invalid));
        }
        let dir = env::temp_dir().join(format!("gso-gallery-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for name in [
            "gso-1700000000000.png",
            "gso-1700000000001.png",
            "gso-1700000000002.tmp",
            "other.png",
        ] {
            fs::File::create_new(dir.join(name)).unwrap();
        }
        assert_eq!(list(&dir).unwrap(), ["1700000000001", "1700000000000"]);
        for file in fs::read_dir(&dir).unwrap() {
            fs::remove_file(file.unwrap().path()).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn viewer_preserves_original_and_rejects_truncated_or_unrecognized_pngs() {
        use std::io::Cursor;
        let mut png = Vec::new();
        encode(&mut png, 16, 9, &[123; 16 * 9 * 3]).unwrap();
        assert_eq!(viewer_png(Cursor::new(&png)).unwrap(), png);
        png.pop();
        assert!(viewer_png(Cursor::new(&png)).is_err());
        assert!(viewer_png(Cursor::new(b"not a PNG")).is_err());
    }

    #[test]
    fn viewer_limits_oversized_images_in_both_orientations() {
        use std::io::Cursor;
        for (w, h) in [(4608, 4), (4, 4608)] {
            let mut png = Vec::new();
            encode(&mut png, w, h, &vec![33; (w * h * 3) as usize]).unwrap();
            let shown = viewer_png(Cursor::new(&png)).unwrap();
            let reader = screenshot_reader(Cursor::new(shown)).unwrap();
            assert_eq!((reader.info().width, reader.info().height), (w / 2, h / 2));
        }
    }

    #[test]
    #[ignore = "Generates and compares a full 4K screenshot in memory"]
    fn full_resolution_gallery_fixture() {
        use std::{io::Cursor, time::Instant};
        let mut png = Vec::new();
        viewer_check::write_chart(&mut png);
        let start = Instant::now();
        let half = thumbnail(Cursor::new(&png), 1920).unwrap();
        let sampled = start.elapsed();
        let start = Instant::now();
        let shown = viewer_png(Cursor::new(&png)).unwrap();
        let original = start.elapsed();
        assert_eq!(shown, png);
        let preview = thumbnail(Cursor::new(&png), 320).unwrap();
        for (bytes, dims) in [
            (half, (1920, 1080)),
            (shown, (3840, 2160)),
            (preview, (320, 180)),
        ] {
            let reader = screenshot_reader(Cursor::new(bytes)).unwrap();
            assert_eq!((reader.info().width, reader.info().height), dims);
        }
        eprintln!(
            "{}-byte in-memory PNG: 1920 resample {sampled:?}, 3840 original {original:?}",
            png.len()
        );
    }

    #[test]
    fn preview_preserves_rgb_and_samples_odd_dimensions() {
        let mut png = Vec::new();
        let pixels = [255, 30, 15].repeat(2561 * 3);
        encode(&mut png, 2561, 3, &pixels).unwrap();
        let small = thumbnail(std::io::Cursor::new(png), 1280).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(small))
            .read_info()
            .unwrap();
        assert_eq!((reader.info().width, reader.info().height), (854, 1));
        assert_eq!(
            reader.next_row().unwrap().unwrap().data(),
            [255, 30, 15].repeat(854)
        );
        assert!(thumbnail(std::io::Cursor::new([0; 10]), 1280).is_err());
    }
}
