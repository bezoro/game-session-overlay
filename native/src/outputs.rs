//! Windows default game and media endpoints. All COM references stay on the worker.
use crate::audio::{take_string, Apartment, Change, Channel};
use serde::{Deserialize, Serialize};
use windows::{
    core::{Interface, Result, GUID, HSTRING, PCWSTR},
    Win32::{
        Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, PROPERTYKEY},
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        System::Com::{
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
            *,
        },
    },
};

#[derive(Serialize)]
pub struct Output {
    id: String,
    name: String,
}
#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct Defaults {
    game: String,
    media: String,
}
#[derive(Serialize)]
pub struct Playback {
    pub devices: Vec<Output>,
    pub defaults: Defaults,
    pub master: Option<Channel>,
}

fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn default_id(devices: &IMMDeviceEnumerator, role: ERole) -> Result<String> {
    unsafe { take_string(devices.GetDefaultAudioEndpoint(eRender, role)?.GetId()?) }
}
fn defaults(devices: &IMMDeviceEnumerator) -> Result<Defaults> {
    Ok(Defaults {
        game: default_id(devices, eConsole)?,
        media: default_id(devices, eMultimedia)?,
    })
}
fn describe(device: IMMDevice) -> Result<Output> {
    let key = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    unsafe {
        let id = take_string(device.GetId()?)?;
        let mut value = device.OpenPropertyStore(STGM_READ)?.GetValue(&key)?;
        let name = PropVariantToStringAlloc(&value).and_then(take_string);
        PropVariantClear(&mut value)?;
        Ok(Output { id, name: name? })
    }
}

fn outputs(devices: &IMMDeviceEnumerator) -> Result<Vec<Output>> {
    unsafe {
        let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        Ok((0..list.GetCount()?)
            .filter_map(|i| list.Item(i).and_then(describe).ok())
            .collect())
    }
}
fn master(devices: &IMMDeviceEnumerator) -> Result<(Channel, IAudioEndpointVolume)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        Ok((
            Channel {
                id: take_string(device.GetId()?)?,
                pid: 0,
                active: false,
                percent: (volume.GetMasterVolumeLevelScalar()? * 100.)
                    .round()
                    .clamp(0., 100.) as u8,
                muted: volume.GetMute()?.as_bool(),
            },
            volume,
        ))
    }
}

pub fn snapshot() -> Result<Playback> {
    let _apt = Apartment::enter()?;
    let dev = devices()?;
    let before = defaults(&dev)?;
    let state = Playback {
        devices: outputs(&dev)?,
        defaults: before,
        master: master(&dev).ok().map(|m| m.0),
    };
    if defaults(&dev)? != state.defaults {
        return Err(E_ABORT.into());
    }
    Ok(state)
}

#[test]
#[ignore = "Requires stable active playback devices and a communications microphone"]
fn live_session_audio_routes() {
    let playback = snapshot().unwrap();
    for id in [&playback.defaults.game, &playback.defaults.media] {
        assert!(playback.devices.iter().any(|device| &device.id == id));
    }
    let master = playback.master.expect("Console volume unavailable");
    assert_eq!(master.id, playback.defaults.game);
    assert!(master.percent <= 100);

    let mixer = crate::audio::snapshot().unwrap();
    assert!(mixer.channels.iter().all(|channel| channel.percent <= 100));
    let microphone = mixer
        .microphone
        .expect("Communications microphone unavailable");
    let _apt = Apartment::enter().unwrap();
    let devices = devices().unwrap();
    let capture_id =
        |role| unsafe { take_string(devices.GetDefaultAudioEndpoint(eCapture, role)?.GetId()?) };
    assert_eq!(microphone.id, capture_id(eCommunications).unwrap());
    eprintln!(
        "Outputs: {}, sessions: {}, separate capture defaults: {}",
        playback.devices.len(),
        mixer.channels.len(),
        microphone.id != capture_id(eMultimedia).unwrap()
    );
}

pub fn set_master(id: &str, change: Change, allowed: impl Fn() -> bool) -> Result<Channel> {
    if matches!(change, Change::Percent(101..)) {
        return Err(E_INVALIDARG.into());
    }
    let _apt = Apartment::enter()?;
    let dev = devices()?;
    let (before, volume) = master(&dev)?;
    if before.id != id || default_id(&dev, eConsole)? != id || !allowed() {
        return Err(E_ABORT.into());
    }
    unsafe {
        match change {
            Change::Percent(p) => {
                volume.SetMasterVolumeLevelScalar(p as f32 / 100., std::ptr::null())?
            }
            Change::Muted(m) => volume.SetMute(m, std::ptr::null())?,
        }
    }
    let (after, _) = master(&dev)?;
    if after.id != id
        || match change {
            Change::Percent(p) => after.percent != p,
            Change::Muted(m) => after.muted != m,
        }
    {
        return Err(E_FAIL.into());
    }
    Ok(after)
}

// Same Windows policy interface and slot order as Audio/SystemAudioInterop.cs.
// Query the exact IID. Unsupported systems keep the Windows Settings fallback.
windows_core::imp::define_interface!(
    AudioPolicy,
    AudioPolicyVtable,
    0xf8679f50_850a_41cf_9c72_430f290290c8
);
#[repr(C)]
pub struct AudioPolicyVtable {
    base: windows_core::IUnknown_Vtbl,
    // GetMixFormat through SetPropertyValue.
    unused: [usize; 10],
    set_default:
        unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, i32) -> windows_core::HRESULT,
}
pub mod profile;

impl Defaults {
    fn both(id: &str) -> Self {
        Self {
            game: id.into(),
            media: id.into(),
        }
    }
}

fn apply_roles(
    expected: &Defaults,
    desired: &Defaults,
    mut observe: impl FnMut() -> Option<Defaults>,
    allowed: impl Fn() -> bool,
    mut send: impl FnMut(ERole, &str) -> bool,
) -> std::result::Result<(), &'static str> {
    let mut current = expected.clone();
    for (role, id) in [(eConsole, &desired.game), (eMultimedia, &desired.media)] {
        let actual = if role == eConsole {
            &current.game
        } else {
            &current.media
        };
        if actual == id {
            continue;
        }
        let observed = observe();
        // Some drivers move both roles on the first switch. Accept a verified
        // pair without sending another request or treating it as stale input.
        if current != *expected && observed.as_ref() == Some(desired) {
            return Ok(());
        }
        if observed.as_ref() != Some(&current) || !allowed() {
            return Err(if current != *expected {
                "Output changed partially. Check both defaults."
            } else {
                "Output changed or session ended."
            });
        }
        if !send(role, id) {
            return Err("Windows could not confirm the switch. Check both defaults.");
        }
        if role == eConsole {
            current.game.clone_from(id);
        } else {
            current.media.clone_from(id);
        }
    }
    if observe() != Some(current) {
        return Err("Check your current Windows outputs.");
    }
    Ok(())
}

const UNAVAILABLE: &str = "Output switching unavailable. Try Windows sound settings.";

fn require_outputs(
    dev: &IMMDeviceEnumerator,
    desired: &Defaults,
) -> std::result::Result<(), &'static str> {
    let active = outputs(dev).map_err(|_| UNAVAILABLE)?;
    if [&desired.game, &desired.media]
        .into_iter()
        .all(|id| active.iter().any(|device| &device.id == id))
    {
        Ok(())
    } else {
        Err("Output disconnected. Reconnect it and try again.")
    }
}

fn change_roles(
    dev: &IMMDeviceEnumerator,
    expected: &Defaults,
    desired: &Defaults,
    allowed: impl Fn() -> bool,
) -> std::result::Result<(), &'static str> {
    if defaults(dev).as_ref().ok() != Some(expected) || !allowed() {
        return Err("Output changed or session ended.");
    }
    if expected == desired {
        return Ok(());
    }
    require_outputs(dev, desired)?;
    let clsid = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    let policy: AudioPolicy =
        unsafe { CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER) }.map_err(|_| UNAVAILABLE)?;
    apply_roles(
        expected,
        desired,
        || defaults(dev).ok(),
        allowed,
        |role, id| {
            let name = HSTRING::from(id);
            unsafe {
                (policy.vtable().set_default)(policy.as_raw(), PCWSTR(name.as_ptr()), role.0)
                    .is_ok()
            }
        },
    )
}

pub fn select(
    expected: Defaults,
    id: &str,
    allowed: impl Fn() -> bool,
) -> std::result::Result<(), &'static str> {
    let _apt = Apartment::enter().map_err(|_| UNAVAILABLE)?;
    let dev = devices().map_err(|_| UNAVAILABLE)?;
    change_roles(&dev, &expected, &Defaults::both(id), allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    fn initial() -> Defaults {
        Defaults {
            game: "a".into(),
            media: "b".into(),
        }
    }
    #[test]
    fn readback_and_cancellation_protect_output_changes() {
        let state = RefCell::new(initial());
        let get = || Some(state.borrow().clone());
        let desired = Defaults::both("tv");
        let send = |role, id: &str| {
            if role == eConsole {
                state.borrow_mut().game = id.into();
            } else {
                assert_eq!(role, eMultimedia);
                state.borrow_mut().media = id.into();
            }
            true
        };
        assert!(apply_roles(&initial(), &desired, get, || false, |_, _| panic!()).is_err());
        assert!(apply_roles(&initial(), &desired, get, || true, |_, _| true).is_err());
        assert!(apply_roles(
            &initial(),
            &desired,
            get,
            || state.borrow().game == "a",
            send
        )
        .is_err());
        assert_eq!(state.borrow().media, "b");
        assert!(apply_roles(&initial(), &desired, get, || true, |_, _| panic!()).is_err());
        let current = get().unwrap();
        apply_roles(&current, &desired, get, || true, send).unwrap();
        assert_eq!(state.borrow().media, "tv");
        apply_roles(&desired, &initial(), get, || true, send).unwrap();
        assert_eq!(*state.borrow(), initial());
    }

    #[test]
    fn linked_defaults_require_only_one_verified_change() {
        let current = RefCell::new(initial());
        let desired = Defaults::both("tv");
        apply_roles(
            &initial(),
            &desired,
            || Some(current.borrow().clone()),
            || true,
            |role, id| {
                assert_eq!(role, eConsole);
                *current.borrow_mut() = Defaults::both(id);
                true
            },
        )
        .unwrap();
        assert_eq!(*current.borrow(), desired);
    }

    #[test]
    fn active_outputs_are_read_without_changing_defaults() {
        if let Ok(playback) = snapshot() {
            eprintln!(
                "{} active playback endpoints, master available: {}",
                playback.devices.len(),
                playback.master.is_some()
            );
            assert!(playback
                .devices
                .iter()
                .all(|d| !d.id.is_empty() && !d.name.is_empty()));
            if let Some(master) = playback.master {
                assert_eq!(master.id, playback.defaults.game);
                assert!(set_master(&master.id, Change::Muted(!master.muted), || false).is_err());
            }
        }
    }
}
