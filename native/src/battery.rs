//! XInput charge belongs to the pad driving the overlay. A wired virtual
//! device can report a constant full level even when the remote pad is low.
use super::ACTIVE_PAD;
use serde::Serialize;
use std::sync::atomic::Ordering;
use windows_sys::Win32::UI::Input::XboxController::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Reading {
    slot: u32,
    source: Source,
    level: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
enum Source {
    XInputWireless,
    WiredOrVirtual,
    Unknown,
    ReadFailed,
}

impl Reading {
    fn from_report(slot: u32, kind: u8, level: u8) -> Self {
        let source = match kind {
            BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH => Source::XInputWireless,
            BATTERY_TYPE_WIRED => Source::WiredOrVirtual,
            _ => Source::Unknown,
        };
        let level = match (source, level) {
            (Source::XInputWireless, BATTERY_LEVEL_EMPTY) => Some("Empty"),
            (Source::XInputWireless, BATTERY_LEVEL_LOW) => Some("Low"),
            (Source::XInputWireless, BATTERY_LEVEL_MEDIUM) => Some("Medium"),
            (Source::XInputWireless, BATTERY_LEVEL_FULL) => Some("Full"),
            _ => None,
        };
        Self {
            slot,
            source,
            level,
        }
    }
}

fn read(slot: u32) -> Option<Reading> {
    let mut state = XINPUT_STATE::default();
    if unsafe { XInputGetState(slot, &mut state) } != 0 {
        return None;
    }
    let mut info = XINPUT_BATTERY_INFORMATION::default();
    if unsafe { XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info) } != 0 {
        return Some(Reading {
            slot,
            source: Source::ReadFailed,
            level: None,
        });
    }
    Some(Reading::from_report(
        slot,
        info.BatteryType,
        info.BatteryLevel,
    ))
}

fn selected(active: u32, read: impl Fn(u32) -> Option<Reading>) -> Option<Reading> {
    if active < 4 {
        read(active)
    } else {
        (0..4).find_map(read)
    }
}

pub fn current() -> Option<Reading> {
    let active = ACTIVE_PAD.load(Ordering::Acquire);
    let reading = selected(active, read)?;
    (active == ACTIVE_PAD.load(Ordering::Acquire)).then_some(reading)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_chosen_slot_without_substituting_another_pad() {
        let slots = |i| match i {
            0 => Some(Reading::from_report(
                i,
                BATTERY_TYPE_ALKALINE,
                BATTERY_LEVEL_FULL,
            )),
            2 => Some(Reading::from_report(
                i,
                BATTERY_TYPE_NIMH,
                BATTERY_LEVEL_LOW,
            )),
            _ => None,
        };
        assert_eq!(selected(4, slots).unwrap().level, Some("Full"));
        assert_eq!(selected(2, slots).unwrap().level, Some("Low"));
        assert_eq!(selected(1, slots), None);
    }

    #[test]
    fn wireless_levels_are_categories_for_the_specific_slot() {
        for (level, label) in [
            (BATTERY_LEVEL_EMPTY, "Empty"),
            (BATTERY_LEVEL_LOW, "Low"),
            (BATTERY_LEVEL_MEDIUM, "Medium"),
            (BATTERY_LEVEL_FULL, "Full"),
        ] {
            for kind in [BATTERY_TYPE_ALKALINE, BATTERY_TYPE_NIMH] {
                let pad = Reading::from_report(2, kind, level);
                assert_eq!(
                    serde_json::to_value(pad).unwrap(),
                    serde_json::json!({"Slot":2,"Source":"XInputWireless","Level":label})
                );
            }
        }
    }

    #[test]
    fn virtual_pad_does_not_claim_full_charge_or_trigger_a_warning() {
        // Observed with an Aurora client and the Apollo Xbox 360 virtual pad.
        let xbox = Reading::from_report(0, 1, 3);
        assert_eq!(
            serde_json::to_value(xbox).unwrap(),
            serde_json::json!({
                "Slot":0,"Source":"WiredOrVirtual","Level":null
            })
        );
        for kind in [
            BATTERY_TYPE_WIRED,
            BATTERY_TYPE_UNKNOWN,
            BATTERY_TYPE_DISCONNECTED,
        ] {
            for level in [
                BATTERY_LEVEL_EMPTY,
                BATTERY_LEVEL_LOW,
                BATTERY_LEVEL_MEDIUM,
                BATTERY_LEVEL_FULL,
            ] {
                let pad = Reading::from_report(0, kind, level);
                assert!(pad.level.is_none());
            }
        }
        assert_eq!(Reading::from_report(0, BATTERY_TYPE_NIMH, 255).level, None);
    }

    #[test]
    #[ignore = "read-only probe of all Windows XInput slots"]
    fn live_controller_battery() {
        for i in 0..4 {
            if let Some(reading) = read(i) {
                println!("{}", serde_json::to_string(&reading).unwrap());
                if reading.source != Source::XInputWireless {
                    assert_eq!(reading.level, None);
                }
            }
        }
    }
}
