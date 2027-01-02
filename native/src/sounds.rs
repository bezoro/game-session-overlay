//! Short locally synthesized PCM cues. The audio worker owns all WinMM buffers
//! and releases the output after idle, including when the WebView is suspended.
use super::*;
use std::f32::consts::TAU;
use std::sync::{Condvar, LazyLock};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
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

const CUES: [Cue; 4] = [Cue::Open, Cue::Close, Cue::Selection, Cue::Slider];

#[derive(Default)]
struct Batch {
    starts: [usize; CUES.len()],
    stop: [bool; CUES.len()],
}

impl Batch {
    fn schedule(self, notes: &mut Vec<Note>) {
        notes.retain(|note| !self.stop[note.cue as usize]);
        for cue in CUES {
            schedule(notes, cue, self.starts[cue as usize]);
        }
    }
}

// Only the next block's onset counts cross threads. Neither a slow driver
// nor a stalled device open can build up an unbounded queue of input events.
#[derive(Default)]
struct Feedback {
    settings: Settings,
    pending: Batch,
    reopen: bool,
}

impl Feedback {
    fn configure(&mut self, settings: Settings) {
        for cue in CUES {
            if !settings.allows(cue) {
                // Remember the mute even if re-enabled before the next block.
                self.pending.stop[cue as usize] = true;
                self.pending.starts[cue as usize] = 0;
            }
        }
        self.settings = settings;
    }

    fn enqueue(&mut self, cue: Cue, count: u8) -> bool {
        if count == 0 || !self.settings.allows(cue) {
            return false;
        }
        let starts = &mut self.pending.starts[cue as usize];
        let n = if cue == Cue::Slider {
            count.min(100)
        } else {
            1
        };
        *starts = starts.saturating_add(usize::from(n));
        true
    }

    fn idle(&self) -> bool {
        self.pending.starts == [0; CUES.len()]
    }

    fn change_device(&mut self) {
        self.pending = Batch::default();
        self.reopen = true;
    }

    fn next_block(&mut self) -> Option<Batch> {
        // Leave new requests queued for the replacement output.
        (!self.reopen).then(|| std::mem::take(&mut self.pending))
    }
}

static FEEDBACK: LazyLock<Mutex<Feedback>> = LazyLock::new(Default::default);
static READY: Condvar = Condvar::new();
static WORKER: OnceLock<()> = OnceLock::new();

#[tauri::command]
pub fn configure_sounds(settings: Settings) {
    FEEDBACK.lock().unwrap().configure(settings);
}

/// Drop feedback from the previous route and reopen the default device
/// lazily, on the worker, when the next sound is requested.
pub fn output_changed() {
    FEEDBACK.lock().unwrap().change_device();
    READY.notify_one();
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
    if FEEDBACK.lock().unwrap().enqueue(cue, count) {
        WORKER.get_or_init(|| {
            if std::thread::Builder::new()
                .name("navigation audio".into())
                .spawn(run)
                .is_err()
            {
                log("Navigation audio worker unavailable");
            }
        });
        READY.notify_one();
    }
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

fn schedule(notes: &mut Vec<Note>, cue: Cue, count: usize) {
    let (ms, hz, gain) = match cue {
        Cue::Open => (118, 523., 0.075),
        Cue::Close => (108, 659., 0.065),
        Cue::Selection => (28, 880., 0.042),
        Cue::Slider => (8, 1350., 0.031),
    };
    for i in 0..count.min(BLOCK) {
        // Spread all slider points, including reversals, across this 10 ms
        // block. Only coincident samples above the sample rate share a voice.
        let delay = i * (BLOCK / count).clamp(1, 120);
        let simultaneous = (count - i).div_ceil(BLOCK);
        notes.push(Note {
            cue,
            age: -(delay as i32),
            duration: ms * 48,
            hz,
            gain: gain * simultaneous as f32,
        });
    }
}

fn render(notes: &mut Vec<Note>, data: &mut [i16; BLOCK]) {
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
    // A reconnect can release many starts at once. Keep even that mix
    // below 16% of full scale without hard clipping quiet cues.
    const CEILING: f32 = 0.16;
    for (out, x) in data.iter_mut().zip(mix) {
        *out = ((x / CEILING).tanh() * CEILING * i16::MAX as f32) as i16;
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
    fn submit(&mut self, device: HWAVEOUT) -> bool {
        unsafe {
            if self.queued || waveOutPrepareHeader(device, &mut self.header, SIZE) != 0 {
                return false;
            }
            // Even a failed write must unprepare this header before freeing it.
            self.queued = true;
            waveOutWrite(device, &mut self.header, SIZE) == 0
        }
    }
    fn reclaim(&mut self, device: HWAVEOUT) -> bool {
        if self.queued && unsafe { waveOutUnprepareHeader(device, &mut self.header, SIZE) } == 0 {
            self.queued = false
        }
        !self.queued
    }
}

fn run() {
    loop {
        {
            let mut feedback = READY
                .wait_while(FEEDBACK.lock().unwrap(), |f| f.idle())
                .unwrap();
            feedback.reopen = false;
        }
        if let Some(output) = Output::open() {
            stream(&output);
        } else {
            // No output available. Wait for new input instead of busy retrying.
            let mut feedback = FEEDBACK.lock().unwrap();
            if !feedback.reopen {
                feedback.pending = Batch::default();
            }
        }
    }
}

// The worker owns both handles for one output session. The callback event
// must stay valid until the device no longer owns any prepared buffers.
struct Output {
    device: HWAVEOUT,
    event: HANDLE,
}

impl Output {
    fn open() -> Option<Self> {
        let event = unsafe { CreateEventW(null_mut(), 0, 0, null_mut()) };
        if event.is_null() {
            return None;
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
        unsafe {
            if waveOutOpen(
                &mut device,
                WAVE_MAPPER,
                &format,
                event as usize,
                0,
                CALLBACK_EVENT,
            ) != 0
            {
                CloseHandle(event);
                return None;
            }
        }
        Some(Self { device, event })
    }

    fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.event, 250) == 0 }
    }

    fn reset(&self, buffers: [Box<Buffer>; 2]) {
        unsafe {
            waveOutReset(self.device);
        }
        for mut b in buffers {
            // Never free a buffer a failing driver still owns.
            if !b.reclaim(self.device) {
                std::mem::forget(b);
            }
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        unsafe {
            if waveOutClose(self.device) == 0 {
                CloseHandle(self.event);
            } else {
                log("Navigation audio output did not close");
            }
        }
    }
}

fn stream(output: &Output) {
    let device = output.device;
    let mut buffers = [Buffer::new(), Buffer::new()];
    let mut notes = Vec::new();
    let mut next = 0;
    loop {
        let b = &mut buffers[next];
        if !b.reclaim(device) {
            if !output.wait() {
                break;
            }
            continue;
        }
        // Release the shared lock before scheduling, mixing or calling WinMM.
        let batch = FEEDBACK.lock().unwrap().next_block();
        let Some(batch) = batch else { break };
        batch.schedule(&mut notes);
        if notes.is_empty() {
            if buffers.iter_mut().all(|b| b.reclaim(device)) {
                let (feedback, _) = READY
                    .wait_timeout_while(FEEDBACK.lock().unwrap(), Duration::from_millis(650), |f| {
                        !f.reopen && f.idle()
                    })
                    .unwrap();
                if feedback.reopen || feedback.idle() {
                    break;
                }
            } else if !output.wait() {
                break;
            }
            continue;
        }
        render(&mut notes, &mut b.samples);
        if !b.submit(device) {
            break;
        }
        next ^= 1;
    }
    output.reset(buffers);
}

#[cfg(test)]
mod tests;
