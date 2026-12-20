//! Short locally synthesized PCM cues. The audio worker owns all WinMM buffers
//! and releases the output after idle, including when the WebView is suspended.
use super::*;
use std::f32::consts::TAU;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    Media::Audio::*,
    System::Threading::{CreateEventW, WaitForSingleObject},
};

#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Cue {
    Open,
    Close,
    Selection,
    Slider,
}

#[derive(serde::Deserialize, Clone, Copy, Default)]
pub struct Settings {
    enabled: bool,
    open: bool,
    close: bool,
    selection: bool,
    slider: bool,
}
impl Settings {
    fn allows(self, cue: Cue) -> bool {
        self.enabled
            && match cue {
                Cue::Open => self.open,
                Cue::Close => self.close,
                Cue::Selection => self.selection,
                Cue::Slider => self.slider,
            }
    }
}
static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static AUDIO: OnceLock<Sender<(Cue, u8)>> = OnceLock::new();

#[tauri::command]
pub fn configure_sounds(settings: Settings) {
    *SETTINGS.lock().unwrap() = Some(settings)
}
#[tauri::command]
pub fn navigation_sound(window: WebviewWindow, token: u32, cue: Cue, count: u8) {
    if desktop::GENERATION.load(std::sync::atomic::Ordering::Acquire) == token
        && focus::accepts_input(handle(&window))
    {
        play(cue, count)
    }
}

pub fn play(cue: Cue, count: u8) {
    if count == 0 || !SETTINGS.lock().unwrap().is_some_and(|s| s.allows(cue)) {
        return;
    }
    let tx = AUDIO.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || run(rx));
        tx
    });
    let _ = tx.send((
        cue,
        if cue == Cue::Slider {
            count.min(100)
        } else {
            1
        },
    ));
}

const RATE: usize = 48000;
const BLOCK: usize = 480;
struct Note {
    cue: Cue,
    age: i32,
    duration: i32,
    hz: f32,
    gain: f32,
}

fn schedule(notes: &mut Vec<Note>, cue: Cue, count: u8) {
    let (ms, hz, gain) = match cue {
        Cue::Open => (118, 523., 0.075),
        Cue::Close => (108, 659., 0.065),
        Cue::Selection => (28, 880., 0.042),
        Cue::Slider => (8, 1350., 0.031),
    };
    for i in 0..count {
        // Even a one-event sweep keeps every onset inside one render block.
        let delay = usize::from(i) * (BLOCK / usize::from(count)).min(120);
        notes.push(Note {
            cue,
            age: -(delay as i32),
            duration: ms * 48,
            hz,
            gain,
        });
    }
}

fn render(notes: &mut Vec<Note>, data: &mut [i16; BLOCK], settings: Settings) {
    notes.retain(|n| settings.allows(n.cue));
    let mut mix = [0.0f32; BLOCK];
    for note in notes.iter_mut() {
        for v in &mut mix {
            let t = note.age;
            note.age += 1;
            if t < 0 {
                continue;
            }
            if t >= note.duration {
                break;
            }
            let u = t as f32 / note.duration as f32;
            let phase = TAU * note.hz * t as f32 / RATE as f32;
            let attack = (u * 10.).min(1.);
            let envelope = attack * (1. - u).powi(2);
            let sample = match note.cue {
                Cue::Open => phase.sin() + u * 1.7 * (1.5 * phase).sin(),
                Cue::Close => phase.sin() + u * 1.7 * (0.75 * phase).sin(),
                _ => phase.sin(),
            };
            *v += note.gain * sample * envelope;
        }
    }
    notes.retain(|n| n.age < n.duration);
    for (out, x) in data.iter_mut().zip(mix) {
        *out = (x.tanh() * i16::MAX as f32) as i16;
    }
}

struct Buffer {
    header: WAVEHDR,
    samples: [i16; BLOCK],
    queued: bool,
}
const SIZE: u32 = size_of::<WAVEHDR>() as u32;
impl Buffer {
    fn new() -> Box<Self> {
        let mut b = Box::new(Self {
            header: WAVEHDR::default(),
            samples: [0; BLOCK],
            queued: false,
        });
        b.header.lpData = b.samples.as_mut_ptr().cast();
        b.header.dwBufferLength = (BLOCK * 2) as u32;
        b
    }
    fn reclaim(&mut self, device: HWAVEOUT) -> bool {
        if self.queued && unsafe { waveOutUnprepareHeader(device, &mut self.header, SIZE) } == 0 {
            self.queued = false
        }
        !self.queued
    }
}

fn run(rx: Receiver<(Cue, u8)>) {
    while let Ok(first) = rx.recv() {
        unsafe {
            let event = CreateEventW(null_mut(), 0, 0, null_mut());
            if event.is_null() {
                continue;
            }
            let mut device = null_mut();
            let format = WAVEFORMATEX {
                wFormatTag: 1,
                nChannels: 1,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: 2 * RATE as u32,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            if waveOutOpen(
                &mut device,
                WAVE_MAPPER,
                &format,
                event as usize,
                0,
                CALLBACK_EVENT,
            ) == 0
            {
                stream(&rx, first, device, event);
                waveOutClose(device);
            }
            CloseHandle(event);
        }
    }
}

fn stream(
    rx: &Receiver<(Cue, u8)>,
    first: (Cue, u8),
    device: HWAVEOUT,
    event: *mut std::ffi::c_void,
) {
    let mut buffers = [Buffer::new(), Buffer::new()];
    let mut notes = Vec::new();
    schedule(&mut notes, first.0, first.1);
    let mut next = 0;
    loop {
        let b = &mut buffers[next];
        if !b.reclaim(device) {
            if unsafe { WaitForSingleObject(event, 250) } != 0 {
                break;
            }
            continue;
        }
        for (cue, n) in rx.try_iter() {
            schedule(&mut notes, cue, n)
        }
        if notes.is_empty() {
            if buffers.iter_mut().all(|b| b.reclaim(device)) {
                let Ok((cue, n)) = rx.recv_timeout(Duration::from_millis(650)) else {
                    break;
                };
                schedule(&mut notes, cue, n);
            } else if unsafe { WaitForSingleObject(event, 250) } != 0 {
                break;
            }
            continue;
        }
        render(
            &mut notes,
            &mut b.samples,
            SETTINGS.lock().unwrap().unwrap_or_default(),
        );
        unsafe {
            if waveOutPrepareHeader(device, &mut b.header, SIZE) != 0 {
                break;
            }
            b.queued = true;
            if waveOutWrite(device, &mut b.header, SIZE) != 0 {
                break;
            }
        }
        next ^= 1;
    }
    unsafe {
        waveOutReset(device);
    }
    for mut b in buffers {
        // Never free a buffer a failing driver still owns.
        if !b.reclaim(device) {
            std::mem::forget(b);
        }
    }
}

#[test]
fn tick_counts_follow_every_point_and_master_preserves_choices() {
    let mut s = Settings {
        enabled: true,
        open: true,
        close: true,
        selection: true,
        slider: false,
    };
    assert!(!s.allows(Cue::Slider));
    assert!(s.allows(Cue::Open));
    s.enabled = false;
    for cue in [Cue::Open, Cue::Close, Cue::Selection, Cue::Slider] {
        assert!(!s.allows(cue))
    }
    s.enabled = true;
    assert!(!s.allows(Cue::Slider));
    let mut notes = vec![];
    schedule(&mut notes, Cue::Slider, 5);
    assert_eq!(notes.len(), 5);
    schedule(&mut notes, Cue::Slider, 2);
    assert_eq!(notes.len(), 7);
}

#[test]
fn rapid_slider_sweep_finishes_in_two_blocks_without_clipping() {
    let settings = Settings {
        enabled: true,
        slider: true,
        ..Settings::default()
    };
    let mut notes = vec![];
    schedule(&mut notes, Cue::Slider, 100);
    assert_eq!(notes.len(), 100);
    let mut data = [0i16; BLOCK];
    for _ in 0..2 {
        render(&mut notes, &mut data, settings);
        assert!(data.iter().any(|&x| x != 0));
        assert!(data.iter().all(|&x| x.unsigned_abs() < 32767));
    }
    assert!(notes.is_empty());
    schedule(&mut notes, Cue::Slider, 1);
    render(&mut notes, &mut data, Settings::default());
    assert_eq!(data, [0i16; BLOCK]);
}
