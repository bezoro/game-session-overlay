use super::*;

// Each command starts with the controllers that are currently connected.
// Keep the slot set and disconnect count in the same snapshot so reusing a
// slot cannot make an in-flight request valid again.
#[derive(Clone, Copy, Default)]
pub struct Handoff {
    slots: u32,
    losses: u64,
}
static PADS: Mutex<Handoff> = Mutex::new(Handoff {
    slots: 0,
    losses: 0,
});

impl Handoff {
    fn update(&mut self, online: u32) {
        if self.slots & !online != 0 {
            self.losses = self.losses.wrapping_add(1);
        }
        self.slots = online;
    }

    pub fn current(&self) -> bool {
        self.losses == PADS.lock().unwrap().losses
    }

    // Take this copy before scheduling the worker. Any later loss cancels
    // just this handoff, even if Windows has already reused the slot.
    pub fn capture() -> Self {
        *PADS.lock().unwrap()
    }
}

pub fn observe_pads(states: &[Option<XINPUT_GAMEPAD>; 4]) {
    let mut online = 0;
    for (index, pad) in states.iter().enumerate() {
        if pad.is_some() {
            online |= 1 << index;
        }
    }
    PADS.lock().unwrap().update(online);
}

pub fn pause_polling() {
    // Losing foreground with shortcuts off pauses polling. Existing workers
    // still have their own required slots and check them through XInput.
    PADS.lock().unwrap().slots = 0;
}

pub(super) fn neutral(pad: XINPUT_GAMEPAD) -> bool {
    pad.wButtons == 0
        && pad.bLeftTrigger < 30
        && pad.bRightTrigger < 30
        && [pad.sThumbLX, pad.sThumbLY, pad.sThumbRX, pad.sThumbRY]
            .into_iter()
            .all(|v| v.unsigned_abs() < 12000)
}

// A destination can sample the release later than our XInput reader. Keep
// focus through a continuous quiet interval, restarting it on renewed input.
const QUIET: Duration = Duration::from_millis(120);

#[derive(Default)]
struct Release {
    since: Option<Duration>,
}
impl Release {
    fn sample(&mut self, elapsed: Duration, clear: bool) -> bool {
        if !clear {
            self.since = None;
            return false;
        }
        elapsed.saturating_sub(*self.since.get_or_insert(elapsed)) >= QUIET
    }
}

fn quiet_keyboard() -> bool {
    // Include native button activation (Space) and the Steam shortcut (Y).
    [VK_RETURN, VK_ESCAPE, VK_SPACE, VK_X, VK_Y]
        .iter()
        .all(|key| unsafe { GetAsyncKeyState(*key as i32) >= 0 })
}

fn sample_pads(
    required: &mut u32,
    mut read: impl FnMut(u32) -> Result<Option<XINPUT_GAMEPAD>, ()>,
) -> Result<bool, ()> {
    let mut quiet = true;
    for index in 0..4 {
        match read(index)? {
            Some(pad) => {
                *required |= 1 << index;
                quiet &= neutral(pad);
            }
            None if *required & (1 << index) != 0 => return Err(()),
            None => {}
        }
    }
    Ok(quiet)
}

fn read_pad(index: u32) -> Result<Option<XINPUT_GAMEPAD>, ()> {
    let mut state = XINPUT_STATE::default();
    match unsafe { XInputGetState(index, &mut state) } {
        0 => Ok(Some(state.Gamepad)),
        windows_sys::Win32::Foundation::ERROR_DEVICE_NOT_CONNECTED => Ok(None),
        _ => Err(()),
    }
}

#[test]
fn disconnect_cannot_complete_a_handoff() {
    let mut required = 0;
    assert_eq!(sample_pads(&mut required, |_| Ok(None)), Ok(true));
    assert_eq!(
        sample_pads(
            &mut required,
            |i| Ok((i == 2).then(XINPUT_GAMEPAD::default))
        ),
        Ok(true)
    );
    assert_eq!(sample_pads(&mut required, |_| Ok(None)), Err(()));
    assert_eq!(sample_pads(&mut required, |_| Err(())), Err(()));
}

impl Handoff {
    // Workers only. Never launch or restore an application before this completes.
    pub(super) fn wait_for_release(&mut self, token: u32, owner: Option<usize>) -> bool {
        let start = Instant::now();
        let mut release = Release::default();
        while start.elapsed() < Duration::from_secs(3) {
            if !self.current() || desktop::GENERATION.load(Ordering::Acquire) != token {
                log("handoff cancelled: controller connection or session changed");
                return false;
            }
            if owner.is_some_and(|h| !focused(h as HWND)) {
                log("handoff cancelled: input owner lost focus");
                return false;
            }
            let Ok(quiet) = sample_pads(&mut self.slots, read_pad) else {
                log("handoff cancelled: controller unavailable");
                return false;
            };
            if release.sample(start.elapsed(), quiet_keyboard() && quiet) {
                log(&format!(
                    "input neutral before handoff wait_ms={}",
                    start.elapsed().as_millis()
                ));
                return self.current();
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        log("handoff timed out waiting for neutral input");
        false
    }

    // A shortcut or text entry may wait for the game after the panel hides.
    // Check even when Guide polling is off. Workers only.
    pub fn still_released(mut self) -> bool {
        sample_pads(&mut self.slots, read_pad) == Ok(true) && self.current()
    }

    pub fn before_switch(mut self, token: u32, owner: usize) -> Result<(), String> {
        if self.wait_for_release(token, Some(owner)) {
            Ok(())
        } else {
            Err("Switch cancelled. Release the keys and controller buttons and try again.".into())
        }
    }
}

#[test]
fn requires_released_buttons_triggers_and_sticks() {
    let mut pad = XINPUT_GAMEPAD::default();
    assert!(neutral(pad));
    pad.wButtons = 8192;
    assert!(!neutral(pad));
    pad.wButtons = 0;
    pad.sThumbLX = i16::MIN;
    assert!(!neutral(pad));
    pad.sThumbLX = 0;
    pad.bLeftTrigger = 180;
    assert!(!neutral(pad));
}

#[test]
fn shortcut_handoff_requires_continuous_release() {
    let mut release = Release::default();
    for ms in [0, 16, 120, 500] {
        assert!(!release.sample(Duration::from_millis(ms), false));
    }
    for ms in [510, 526, 600] {
        assert!(!release.sample(Duration::from_millis(ms), true));
    }
    assert!(!release.sample(Duration::from_millis(610), false));
    assert!(!release.sample(Duration::from_millis(620), true));
    assert!(!release.sample(Duration::from_millis(739), true));
    assert!(release.sample(Duration::from_millis(740), true));
}

#[test]
fn changing_controllers_only_cancels_the_interrupted_request() {
    let pad = XINPUT_GAMEPAD::default();
    observe_pads(&[Some(pad), None, None, None]);
    let first = Handoff::capture();
    observe_pads(&[Some(pad), Some(pad), None, None]);
    assert!(first.current());
    observe_pads(&[None, Some(pad), None, None]);
    assert!(!first.current());

    // Slot zero no longer belongs to a new request from the second pad.
    let second = Handoff::capture();
    let mut required = second.slots;
    assert_eq!(required, 0b0010);
    assert_eq!(
        sample_pads(&mut required, |i| Ok((i == 1).then_some(pad))),
        Ok(true)
    );
    assert!(second.current());
    observe_pads(&[None; 4]);
    observe_pads(&[None, Some(pad), None, None]);
    assert!(!second.current());
    let reconnected = Handoff::capture();
    assert_eq!(reconnected.slots, second.slots);
    assert!(reconnected.current());

    // Pausing discovery is not evidence of disconnection. A worker that
    // already started still checks its original slot directly.
    pause_polling();
    assert!(reconnected.current());
    assert_eq!(sample_pads(&mut required, |_| Ok(None)), Err(()));
    let mut keyboard = Handoff::capture();
    assert_eq!(sample_pads(&mut keyboard.slots, |_| Ok(None)), Ok(true));
}

#[test]
fn joining_during_a_handoff_still_requires_release_and_continuity() {
    let mut required = 0b0010;
    let held = XINPUT_GAMEPAD {
        wButtons: 0x1000,
        ..Default::default()
    };
    let neutral_pad = XINPUT_GAMEPAD::default();
    assert_eq!(
        sample_pads(&mut required, |i| Ok(match i {
            1 => Some(neutral_pad),
            2 => Some(held),
            _ => None,
        })),
        Ok(false),
    );
    assert_eq!(required, 0b0110);
    assert_eq!(
        sample_pads(&mut required, |i| Ok((i == 1).then_some(neutral_pad))),
        Err(())
    );
}
