//! WinRT media operations run on MTA workers. The opaque keys last only for
//! the life of a session. Never hold the registry lock across an async wait.
use crate::audio::Apartment;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use windows::{
    core::Result,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::Foundation::{E_ABORT, E_FAIL},
};

struct Registry {
    manager: Manager,
    live: Vec<(String, Session)>,
    sequence: u64,
}

static OBSERVED: Mutex<Option<Registry>> = Mutex::new(None);

fn manager() -> Result<Manager> {
    if let Some(r) = OBSERVED.lock().unwrap().as_ref() {
        return Ok(r.manager.clone());
    }
    let manager = Manager::RequestAsync()?.join()?;
    let mut registry = OBSERVED.lock().unwrap();
    Ok(registry
        .get_or_insert_with(|| Registry {
            manager,
            live: Vec::new(),
            sequence: 0,
        })
        .manager
        .clone())
}

fn available(manager: &Manager) -> Result<Vec<(String, Session)>> {
    let sessions = manager.GetSessions()?;
    let current = (0..sessions.Size()?)
        .map(|i| sessions.GetAt(i))
        .collect::<Result<Vec<_>>>()?;
    let mut lock = OBSERVED.lock().unwrap();
    let registry = lock.as_mut().ok_or(E_ABORT)?;
    registry.live.retain(|(_, s)| current.contains(s));
    for s in current {
        if !registry.live.iter().any(|(_, seen)| seen == &s) {
            registry.sequence += 1;
            registry.live.push((registry.sequence.to_string(), s));
        }
    }
    Ok(registry.live.clone())
}

#[derive(Serialize)]
pub struct Media {
    session_id: String,
    title: String,
    artist: String,
    playing: bool,
    can_toggle: bool,
    can_previous: bool,
    can_next: bool,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Play,
    Pause,
    Previous,
    Next,
}

fn observe(id: String, session: &Session) -> Result<Media> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let info = session.GetPlaybackInfo()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let controls = info.Controls()?;
    let mut title = properties.Title()?.to_string();
    if title.trim().is_empty() {
        title = session.SourceAppUserModelId()?.to_string();
    }
    Ok(Media {
        session_id: id,
        title,
        artist: properties.Artist()?.to_string(),
        playing,
        can_toggle: if playing {
            controls.IsPauseEnabled()?
        } else {
            controls.IsPlayEnabled()?
        },
        can_previous: controls.IsPreviousEnabled()?,
        can_next: controls.IsNextEnabled()?,
    })
}

pub fn sources(allowed: impl Fn() -> bool) -> Result<Vec<Media>> {
    let _apt = Apartment::enter()?;
    let mut result = Vec::new();
    for (id, source) in available(&manager()?)? {
        if !allowed() {
            return Err(E_ABORT.into());
        }
        if let Ok(item) = observe(id, &source) {
            result.push(item)
        }
    }
    Ok(result)
}

fn still_selected(manager: &Manager, session: &Session, pinned: bool) -> Result<bool> {
    if !pinned {
        return Ok(manager.GetCurrentSession()? == *session);
    }
    let sessions = manager.GetSessions()?;
    Ok((0..sessions.Size()?).any(|i| sessions.GetAt(i).is_ok_and(|current| current == *session)))
}

pub fn session(
    selected: Option<String>,
    request: Option<(String, Transport)>,
    allowed: impl Fn() -> bool,
) -> Result<Media> {
    let _apt = Apartment::enter()?;
    let manager = manager()?;
    let live = available(&manager)?;
    let pinned = selected.is_some();
    let (id, session) = if let Some(selected) = selected {
        live.into_iter().find(|(id, _)| *id == selected)
    } else {
        let current = manager.GetCurrentSession()?;
        live.into_iter().find(|(_, s)| *s == current)
    }
    .ok_or(E_ABORT)?;
    if let Some((expected, command)) = request {
        if expected != id {
            return Err(E_ABORT.into());
        }
        let controls = session.GetPlaybackInfo()?.Controls()?;
        let supported = match command {
            Transport::Play => controls.IsPlayEnabled()?,
            Transport::Pause => controls.IsPauseEnabled()?,
            Transport::Previous => controls.IsPreviousEnabled()?,
            Transport::Next => controls.IsNextEnabled()?,
        };
        if !supported || !still_selected(&manager, &session, pinned)? || !allowed() {
            return Err(E_ABORT.into());
        }
        let accepted = match command {
            Transport::Play => session.TryPlayAsync()?,
            Transport::Pause => session.TryPauseAsync()?,
            Transport::Previous => session.TrySkipPreviousAsync()?,
            Transport::Next => session.TrySkipNextAsync()?,
        }
        .join()?;
        if !accepted {
            return Err(E_FAIL.into());
        }
    }
    let item = observe(id, &session)?;
    if !still_selected(&manager, &session, pinned)? || !allowed() {
        return Err(E_ABORT.into());
    }
    Ok(item)
}

#[test]
#[ignore = "Requires interactive Windows media sessions"]
fn verify_media_sources_read_only() {
    let options = sources(|| true).unwrap();
    eprintln!("Media sessions observed: {}", options.len());
    for item in options {
        let current = session(Some(item.session_id.clone()), None, || true).unwrap();
        assert_eq!(current.session_id, item.session_id);
    }
}

#[test]
fn missing_or_stale_selection_never_defaults_to_another_source() {
    assert!(session(Some("nonexistent".to_owned()), None, || true).is_err());
}
