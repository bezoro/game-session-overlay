//! Privilege suggestions are derived from a fresh session snapshot. No background
//! polling or automatic restart is needed while the panel is hidden.
use super::*;
use game_session_overlay::targets::{self, ProcessInstance, Target};
use serde::Serialize;
use std::sync::atomic::Ordering;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Offer {
    Elevate { instance: String, window: String },
    Return { instance: String },
}

static TRACKED: Mutex<Vec<ProcessInstance>> = Mutex::new(Vec::new());

pub(crate) fn game(t: &Target) -> bool {
    !targets::launcher(&t.process) && !t.process.eq_ignore_ascii_case("explorer.exe")
}

pub fn offer(
    generation: u32,
    elevated: Option<bool>,
    windows: &[Target],
    card: Option<&Target>,
) -> Option<Offer> {
    if !elevated? {
        let target = card.filter(|t| game(t) && t.elevated == Some(true))?;
        return Some(Offer::Elevate {
            instance: target.identity.instance().key(),
            window: target.id.clone(),
        });
    }

    let mut tracked = TRACKED.lock().unwrap();
    if desktop::GENERATION.load(Ordering::Acquire) != generation {
        return None;
    }
    let known = windows
        .iter()
        .filter(|t| {
            game(t)
                && t.elevated == Some(true)
                && (t.game_library || card.is_some_and(|c| c.identity == t.identity))
        })
        .map(|t| t.identity.instance());
    let last = update(&mut tracked, known, ProcessInstance::confirmed_exit)?;
    Some(Offer::Return {
        instance: last.key(),
    })
}

// Retain a completed session until the UI has had a chance to see the offer.
// New windows and PID reuse must not erase another live game's ownership.
fn update<T: Copy + Eq>(
    tracked: &mut Vec<T>,
    known: impl Iterator<Item = T>,
    ended: impl Fn(T) -> bool,
) -> Option<T> {
    for game in known {
        if !tracked.contains(&game) {
            tracked.push(game);
        }
    }
    let last = tracked.last().copied()?;
    tracked.retain(|&game| !ended(game));
    if !tracked.is_empty() {
        return None;
    }
    tracked.push(last);
    Some(last)
}

#[test]
fn return_requires_the_last_process_to_exit_even_when_windows_disappear() {
    let mut seen = Vec::new();
    let mut observe = |games: &[u32], exited: &[u32]| {
        update(&mut seen, games.iter().copied(), |g| exited.contains(&g))
    };
    assert_eq!(observe(&[], &[]), None);
    assert_eq!(observe(&[1, 1, 2], &[]), None);
    assert_eq!(observe(&[], &[1]), None);
    assert_eq!(observe(&[], &[1, 2]), Some(2));
    assert_eq!(observe(&[], &[1, 2]), Some(2));
    assert_eq!(observe(&[3], &[1, 2]), None);
    assert_eq!(observe(&[], &[1, 2, 3]), Some(3));
}
