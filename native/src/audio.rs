//! Bind controls to individual Core Audio session instances, never process names.
//! The caller owns cancellation. COM objects stay on the calling worker.
use serde::{Deserialize, Serialize};
use windows::{
    core::{Error, Interface, Result, PWSTR},
    Win32::{
        Foundation::{E_ABORT, E_FAIL, E_INVALIDARG},
        Media::Audio::{
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            *,
        },
        System::{Com::*, WinRT::*},
    },
};

pub(crate) struct Apartment;
impl Apartment {
    pub(crate) fn enter() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

#[derive(Serialize, Debug)]
pub struct Channel {
    pub id: String,
    pub pid: u32,
    pub percent: u8,
    pub muted: bool,
    pub active: bool,
}
#[derive(Serialize)]
pub struct Mixer {
    pub channels: Vec<Channel>,
    pub microphone: Option<Microphone>,
}
#[derive(Serialize)]
pub struct Microphone {
    pub id: String,
    pub muted: bool,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Percent(u8),
    Muted(bool),
}

pub(crate) fn take_string(ptr: PWSTR) -> Result<String> {
    // The audio APIs allocate these strings with CoTaskMemAlloc.
    unsafe {
        let text = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(text?)
    }
}
fn endpoint_role(flow: EDataFlow) -> ERole {
    if flow == eCapture {
        eCommunications
    } else {
        eMultimedia
    }
}
fn endpoint(flow: EDataFlow) -> Result<IMMDevice> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(flow, endpoint_role(flow))
    }
}
// Session identifiers include the endpoint. Keep the COM controls alive only
// within this worker invocation, including for inactive but unexpired sessions.
fn sessions() -> Result<Vec<IAudioSessionControl2>> {
    let mut result = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for n in 0..endpoints.GetCount()? {
            let Ok(list) = endpoints
                .Item(n)
                .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|m| m.GetSessionEnumerator())
            else {
                continue;
            };
            for i in 0..list.GetCount()? {
                let Ok(control) = list
                    .GetSession(i)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                if control
                    .GetState()
                    .is_ok_and(|state| state != AudioSessionStateExpired)
                {
                    result.push(control);
                }
            }
        }
    }
    Ok(result)
}
fn read(session: &IAudioSessionControl2) -> Result<Channel> {
    unsafe {
        let volume: ISimpleAudioVolume = session.cast()?;
        Ok(Channel {
            id: take_string(session.GetSessionInstanceIdentifier()?)?,
            pid: session.GetProcessId()?,
            percent: (volume.GetMasterVolume()? * 100.).round().clamp(0., 100.) as u8,
            muted: volume.GetMute()?.as_bool(),
            active: session
                .cast::<IAudioMeterInformation>()
                .and_then(|m| m.GetPeakValue())
                .unwrap_or_default()
                > 0.001,
        })
    }
}
fn mic() -> Result<(Microphone, IAudioEndpointVolume)> {
    unsafe {
        let device = endpoint(eCapture)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        Ok((
            Microphone {
                id: take_string(device.GetId()?)?,
                muted: volume.GetMute()?.as_bool(),
            },
            volume,
        ))
    }
}
pub fn snapshot() -> Result<Mixer> {
    let _apt = Apartment::enter()?;
    let channels = sessions()
        .unwrap_or_default()
        .iter()
        .filter_map(|s| read(s).ok())
        .collect();
    Ok(Mixer {
        channels,
        microphone: mic().ok().map(|m| m.0),
    })
}
pub fn set_mic(id: &str, muted: bool, allowed: impl Fn() -> bool) -> Result<Microphone> {
    let _apt = Apartment::enter()?;
    let (before, volume) = mic()?;
    if before.id != id || unsafe { take_string(endpoint(eCapture)?.GetId()?)? } != id || !allowed()
    {
        return Err(E_ABORT.into());
    }
    unsafe { volume.SetMute(muted, std::ptr::null())? }
    let (after, _) = mic()?;
    if after.id != id || after.muted != muted {
        return Err(E_FAIL.into());
    }
    Ok(after)
}
/// Apply only to session instances that the user saw. A changed group
/// cancels before dispatch. Never substitute a new session or the master level.
pub fn set(ids: &[String], change: Change, allowed: impl Fn() -> bool) -> Result<Channel> {
    if matches!(change, Change::Percent(101..)) || ids.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    let _apt = Apartment::enter()?;
    let mut targets = Vec::new();
    for control in sessions()? {
        let Ok(before) = read(&control) else { continue };
        if ids.contains(&before.id) {
            targets.push((control, before));
        }
    }
    if !same_group(ids, targets.iter().map(|(_, c)| c)) {
        return Err(E_ABORT.into());
    }
    let mut last = None;
    for (control, before) in targets {
        unsafe {
            let volume: ISimpleAudioVolume = control.cast()?;
            if control.GetState()? == AudioSessionStateExpired
                || control.GetProcessId()? != before.pid
                || !allowed()
            {
                return Err(E_ABORT.into());
            }
            match change {
                Change::Percent(p) => volume.SetMasterVolume(p as f32 / 100., std::ptr::null())?,
                Change::Muted(m) => volume.SetMute(m, std::ptr::null())?,
            }
            let observed = read(&control)?;
            if observed.id != before.id
                || match change {
                    Change::Percent(p) => observed.percent != p,
                    Change::Muted(m) => observed.muted != m,
                }
            {
                return Err(E_FAIL.into());
            }
            last = Some(observed);
        }
    }
    last.ok_or_else(|| Error::from(E_ABORT))
}

fn same_group<'a>(ids: &[String], observed: impl Iterator<Item = &'a Channel>) -> bool {
    let mut remaining = ids.iter().collect::<std::collections::HashSet<_>>();
    if remaining.len() != ids.len() || ids.is_empty() {
        return false;
    }
    let mut pid = None;
    for item in observed {
        if !remaining.remove(&item.id)
            || (ids.len() > 1 && (item.pid == 0 || *pid.get_or_insert(item.pid) != item.pid))
        {
            return false;
        }
    }
    remaining.is_empty()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn microphone_uses_the_communications_default_only() {
        assert_eq!(endpoint_role(eCapture), eCommunications);
        assert_eq!(endpoint_role(eRender), eMultimedia);
    }
    #[test]
    fn a_group_requires_all_observed_instances_from_one_process() {
        let channel = |id: &str, pid| Channel {
            id: id.into(),
            pid,
            active: false,
            muted: false,
            percent: 35,
        };
        let ids = ["one".into(), "two".into()];
        assert!(same_group(
            &ids,
            [channel("two", 4), channel("one", 4)].iter()
        ));
        assert!(!same_group(&ids, [channel("one", 4)].iter()));
        for pid in [0, 7] {
            assert!(!same_group(
                &ids,
                [channel("one", 4), channel("two", pid)].iter()
            ));
        }
        assert!(!same_group(
            &ids,
            [channel("one", 4), channel("new", 4)].iter()
        ));
    }
    #[test]
    fn invalid_level_is_rejected_without_accessing_device() {
        assert_eq!(
            set(&["invalid".into()], Change::Percent(101), || true)
                .unwrap_err()
                .code(),
            E_INVALIDARG
        )
    }
    #[test]
    fn cancellation_prevents_side_effects() {
        let state = snapshot().unwrap();
        for c in state.channels {
            assert!(set(
                std::slice::from_ref(&c.id),
                Change::Percent(c.percent),
                || false
            )
            .is_err());
        }
        if let Some(m) = state.microphone {
            assert!(set_mic(&m.id, m.muted, || false).is_err());
        }
    }
}
