//! WinRT media operations run on a worker. A successful request is followed by a
//! new observation, which may still show the previous track or transport state.
use crate::audio::Apartment;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

// Keep the same WinRT manager across MTA workers so session identity is stable.
// Never hold the lock while waiting for a WinRT operation.
static OBSERVED: Mutex<Option<(Manager, Session, u64)>> = Mutex::new(None);

#[derive(Serialize)]
pub struct Media {
    session_id: String,
    title: String,
    artist: String,
    playing: bool,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Play,
    Pause,
    Previous,
    Next,
}

pub fn session(
    request: Option<(String, Transport)>,
    allowed: impl Fn() -> bool,
) -> windows::core::Result<Media> {
    let _apt = Apartment::enter()?;
    let previous = OBSERVED.lock().unwrap().clone();
    let manager = match &previous {
        Some((manager, _, _)) => manager.clone(),
        None => Manager::RequestAsync()?.join()?,
    };
    let session = manager.GetCurrentSession()?;
    if let Some((expected, command)) = request {
        if !previous
            .as_ref()
            .is_some_and(|(_, observed, id)| observed == &session && expected == id.to_string())
            || manager.GetCurrentSession()? != session
            || !allowed()
        {
            return Err(windows::Win32::Foundation::E_ABORT.into());
        }
        let accepted = match command {
            Transport::Play => session.TryPlayAsync()?,
            Transport::Pause => session.TryPauseAsync()?,
            Transport::Previous => session.TrySkipPreviousAsync()?,
            Transport::Next => session.TrySkipNextAsync()?,
        }
        .join()?;
        if !accepted {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
    }
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    if manager.GetCurrentSession()? != session || !allowed() {
        return Err(windows::Win32::Foundation::E_ABORT.into());
    }
    let session_id = {
        let mut observed = OBSERVED.lock().unwrap();
        let id = match observed.as_ref() {
            Some((_, current, id)) if current == &session => *id,
            Some((_, _, id)) => id + 1,
            None => 1,
        };
        *observed = Some((manager, session.clone(), id));
        id.to_string()
    };
    Ok(Media {
        session_id,
        title: properties.Title()?.to_string(),
        artist: properties.Artist()?.to_string(),
        playing: session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing,
    })
}
