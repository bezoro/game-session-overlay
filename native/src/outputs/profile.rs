//! A profile changes the default roles and the new endpoint's own volume.
//! Keep an undo record for this application only. Never restore mute, or copy
//! the volume from one device to another. No COM reference leaves the worker.
use super::{
    change_roles, defaults, devices, master, require_outputs, Apartment, Defaults, UNAVAILABLE,
};
use serde::{Deserialize, Serialize};
use windows::Win32::Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator};

#[derive(Serialize, Deserialize)]
struct Level {
    before: f32,
    applied: f32,
}

#[derive(Serialize, Deserialize)]
pub struct Undo {
    previous: Defaults,
    output: String,
    level: Option<Level>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    undo: Option<Undo>,
    volume_confirmed: bool,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Restored {
    Complete,
    KeptVolume,
    KeptOutputs,
}

const CHANGED: &str = "Audio changed or the session ended. Check Windows sound settings.";

fn scalar(endpoint: &IAudioEndpointVolume) -> Result<f32, &'static str> {
    unsafe { endpoint.GetMasterVolumeLevelScalar() }
        .ok()
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or(CHANGED)
}

// Use the exact scalar for comparisons so even a change smaller than one
// displayed percentage point invalidates a pending volume restore.
fn write_level(
    dev: &IMMDeviceEnumerator,
    expected: &Defaults,
    endpoint: &IAudioEndpointVolume,
    before: f32,
    target: f32,
    allowed: impl Fn() -> bool,
) -> Result<f32, &'static str> {
    if !(0.0..=1.0).contains(&target)
        || defaults(dev).ok().as_ref() != Some(expected)
        || scalar(endpoint)? != before
        || !allowed()
    {
        return Err(CHANGED);
    }
    unsafe { endpoint.SetMasterVolumeLevelScalar(target, std::ptr::null()) }
        .map_err(|_| CHANGED)?;
    let after = scalar(endpoint)?;
    if defaults(dev).ok().as_ref() != Some(expected)
        || (after * 100.0).round() != (target * 100.0).round()
    {
        return Err(CHANGED);
    }
    Ok(after)
}

fn apply_volume(
    dev: &IMMDeviceEnumerator,
    expected: &Defaults,
    percent: u8,
    allowed: impl Fn() -> bool,
) -> Result<Option<Level>, &'static str> {
    let (channel, endpoint) = master(dev).map_err(|_| CHANGED)?;
    if channel.id != expected.game {
        return Err(CHANGED);
    }
    let before = scalar(&endpoint)?;
    if (before * 100.0).round() == percent as f32 {
        if defaults(dev).ok().as_ref() != Some(expected) || !allowed() {
            return Err(CHANGED);
        }
        return Ok(None);
    }
    let applied = write_level(
        dev,
        expected,
        &endpoint,
        before,
        percent as f32 / 100.0,
        allowed,
    )?;
    Ok(Some(Level { before, applied }))
}

pub fn apply(
    previous: Defaults,
    output: String,
    percent: u8,
    allowed: impl Fn() -> bool,
) -> Result<Applied, &'static str> {
    if percent > 100 || !allowed() {
        return Err(CHANGED);
    }
    let _apt = Apartment::enter().map_err(|_| UNAVAILABLE)?;
    let dev = devices().map_err(|_| UNAVAILABLE)?;
    let target = Defaults::both(&output);
    change_roles(&dev, &previous, &target, &allowed)?;
    // A confirmed role change can be undone even if the driver refused volume.
    let volume = apply_volume(&dev, &target, percent, allowed);
    let volume_confirmed = volume.is_ok();
    let level = volume.ok().flatten();
    Ok(Applied {
        undo: (previous != target || level.is_some()).then_some(Undo {
            previous,
            output,
            level,
        }),
        volume_confirmed,
    })
}

impl Undo {
    fn restore_if_unchanged(
        &self,
        current: &Defaults,
        mut check_outputs: impl FnMut() -> Result<(), &'static str>,
        mut current_level: impl FnMut() -> Result<f32, &'static str>,
        mut restore_level: impl FnMut(f32, f32) -> Result<(), &'static str>,
        mut restore_roles: impl FnMut() -> Result<(), &'static str>,
    ) -> Result<Restored, &'static str> {
        if *current != Defaults::both(&self.output) {
            return Ok(Restored::KeptOutputs);
        }
        let switch = current != &self.previous;
        if switch {
            check_outputs()?;
        }
        let mut result = Restored::Complete;
        if let Some(level) = &self.level {
            let actual = current_level()?;
            if actual == level.applied {
                restore_level(level.applied, level.before)?;
            } else if actual != level.before {
                result = Restored::KeptVolume;
            }
        }
        // Returning to the previous output first would target the wrong master.
        if switch {
            restore_roles()?;
        }
        Ok(result)
    }
}

pub fn restore(undo: Undo, allowed: impl Fn() -> bool) -> Result<Restored, &'static str> {
    if !allowed() {
        return Err(CHANGED);
    }
    let _apt = Apartment::enter().map_err(|_| UNAVAILABLE)?;
    let dev = devices().map_err(|_| UNAVAILABLE)?;
    let current = defaults(&dev).map_err(|_| CHANGED)?;
    let endpoint = || {
        let (channel, endpoint) = master(&dev).map_err(|_| CHANGED)?;
        if channel.id != undo.output {
            return Err(CHANGED);
        }
        Ok(endpoint)
    };
    undo.restore_if_unchanged(
        &current,
        || require_outputs(&dev, &undo.previous),
        || scalar(&endpoint()?),
        |expected, before| {
            write_level(&dev, &current, &endpoint()?, expected, before, &allowed).map(|_| ())
        },
        || change_roles(&dev, &current, &undo.previous, &allowed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn sample() -> Undo {
        Undo {
            previous: Defaults {
                game: "speakers".into(),
                media: "headset".into(),
            },
            output: "tv".into(),
            level: Some(Level {
                before: 0.217,
                applied: 0.7,
            }),
        }
    }

    #[test]
    fn restore_volume_on_the_applied_device_before_reverting_both_defaults() {
        let calls = Cell::new(0);
        let result = sample().restore_if_unchanged(
            &Defaults::both("tv"),
            || Ok(()),
            || Ok(0.7),
            |expected, before| {
                assert_eq!((expected, before), (0.7, 0.217));
                calls.set(1);
                Ok(())
            },
            || {
                assert_eq!(calls.get(), 1);
                calls.set(2);
                Ok(())
            },
        );
        assert_eq!(result, Ok(Restored::Complete));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn later_edits_survive_profile_undo() {
        let calls = Cell::new(0);
        let mut current = Defaults::both("tv");
        let undo = sample();
        assert_eq!(
            undo.restore_if_unchanged(
                &current,
                || Ok(()),
                || Ok(0.701),
                |_, _| panic!(),
                || {
                    calls.set(1);
                    Ok(())
                }
            ),
            Ok(Restored::KeptVolume)
        );
        assert_eq!(calls.get(), 1);
        current.media = "user choice".into();
        assert_eq!(
            undo.restore_if_unchanged(
                &current,
                || panic!(),
                || panic!(),
                |_, _| panic!(),
                || panic!()
            ),
            Ok(Restored::KeptOutputs)
        );
    }

    #[test]
    fn disconnected_output_or_failed_volume_guard_prevents_partial_restore() {
        let current = Defaults::both("tv");
        let undo = sample();
        assert!(undo
            .restore_if_unchanged(
                &current,
                || Err("Disconnected"),
                || panic!(),
                |_, _| panic!(),
                || panic!()
            )
            .is_err());
        assert!(undo
            .restore_if_unchanged(
                &current,
                || Ok(()),
                || Ok(0.7),
                |_, _| Err("Cancelled"),
                || panic!()
            )
            .is_err());
        // Retrying after volume succeeded and the role change failed skips volume.
        assert_eq!(
            undo.restore_if_unchanged(
                &current,
                || Ok(()),
                || Ok(0.217),
                |_, _| panic!(),
                || Ok(())
            ),
            Ok(Restored::Complete)
        );
    }

    #[test]
    fn volume_only_and_output_only_records_touch_only_the_changed_value() {
        let current = Defaults::both("tv");
        let mut undo = sample();
        undo.level = None;
        assert_eq!(
            undo.restore_if_unchanged(&current, || Ok(()), || panic!(), |_, _| panic!(), || Ok(())),
            Ok(Restored::Complete)
        );
        let mut undo = sample();
        undo.previous = current.clone();
        assert_eq!(
            undo.restore_if_unchanged(
                &current,
                || panic!(),
                || Ok(0.7),
                |_, _| Ok(()),
                || panic!()
            ),
            Ok(Restored::Complete)
        );
        assert!(apply(current, "tv".into(), 101, || true).is_err());
        assert!(restore(undo, || false).is_err());
    }
}
