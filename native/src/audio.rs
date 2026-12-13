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
fn channels() -> Result<IAudioSessionEnumerator> {
    unsafe {
        let manager: IAudioSessionManager2 = endpoint(eRender)?.Activate(CLSCTX_ALL, None)?;
        manager.GetSessionEnumerator()
    }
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
    let mut result = Vec::new();
    if let Ok(list) = channels() {
        unsafe {
            for i in 0..list.GetCount()? {
                let Ok(s) = list
                    .GetSession(i)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                if s.GetState().ok() == Some(AudioSessionStateExpired) {
                    continue;
                }
                if let Ok(channel) = read(&s) {
                    result.push(channel)
                }
            }
        }
    }
    Ok(Mixer {
        channels: result,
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
pub fn set(id: &str, change: Change, allowed: impl Fn() -> bool) -> Result<Channel> {
    if matches!(change, Change::Percent(101..)) {
        return Err(E_INVALIDARG.into());
    }
    let _apt = Apartment::enter()?;
    let list = channels()?;
    unsafe {
        for i in 0..list.GetCount()? {
            let Ok(s) = list
                .GetSession(i)
                .and_then(|s| s.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            if take_string(s.GetSessionInstanceIdentifier()?)? != id {
                continue;
            }
            let volume: ISimpleAudioVolume = s.cast()?;
            if s.GetState()? == AudioSessionStateExpired || !allowed() {
                return Err(E_ABORT.into());
            }
            match change {
                Change::Percent(p) => volume.SetMasterVolume(p as f32 / 100., std::ptr::null())?,
                Change::Muted(m) => volume.SetMute(m, std::ptr::null())?,
            }
            let observed = read(&s)?;
            if observed.id != id
                || match change {
                    Change::Percent(p) => observed.percent != p,
                    Change::Muted(m) => observed.muted != m,
                }
            {
                return Err(E_FAIL.into());
            }
            return Ok(observed);
        }
    }
    Err(Error::from(E_ABORT))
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
    fn invalid_level_is_rejected_without_accessing_device() {
        assert_eq!(
            set("", Change::Percent(101), || true).unwrap_err().code(),
            E_INVALIDARG
        )
    }
    #[test]
    fn cancellation_prevents_side_effects() {
        let state = snapshot().unwrap();
        for c in state.channels {
            assert!(set(&c.id, Change::Percent(c.percent), || false).is_err());
        }
        if let Some(m) = state.microphone {
            assert!(set_mic(&m.id, m.muted, || false).is_err());
        }
    }
}
