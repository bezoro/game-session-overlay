use super::*;
use serde::Serialize;
use windows_sys::Win32::Devices::Display::*;

// Windows SDK 26100, wingdi.h. Older systems may only expose the original
// advanced color query, which does not distinguish wide gamut from HDR.
#[repr(C)]
#[derive(Default)]
struct ColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: i32,
    bits_per_channel: u32,
    active_mode: i32,
}
const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
const HDR_SUPPORTED: u32 = 1 << 4;
const HDR_MODE: i32 = 2;

#[derive(Serialize, Debug, PartialEq, Eq)]
enum State {
    On,
    Off,
    Unsupported,
    Unknown,
}

fn state(flags: u32, mode: i32) -> State {
    match (flags & HDR_SUPPORTED != 0, mode) {
        (true, HDR_MODE) => State::On,
        (true, 0 | 1) => State::Off,
        (false, 0 | 1) => State::Unsupported,
        _ => State::Unknown,
    }
}

#[derive(Serialize)]
pub struct Screen {
    id: String,
    name: String,
    host: bool,
    hz: Option<f64>,
    hdr: State,
}

fn header<T>(kind: i32, t: &DISPLAYCONFIG_PATH_TARGET_INFO) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size_of::<T>() as u32,
        adapterId: t.adapterId,
        id: t.id,
    }
}

fn paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    for _ in 0..3 {
        let (mut count, mut modes) = (0, 0);
        unsafe {
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut modes) != 0 {
                break;
            }
            let mut active = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
            let mut mode_info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let status = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut count,
                active.as_mut_ptr(),
                &mut modes,
                mode_info.as_mut_ptr(),
                std::ptr::null_mut(),
            );
            if status == windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if status != 0 {
                break;
            }
            active.truncate(count as usize);
            return active;
        }
    }
    Vec::new()
}

pub fn snapshot(host: usize) -> Vec<Screen> {
    let targets: Vec<_> = paths()
        .into_iter()
        .filter_map(|p| {
            let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
                    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    &p.targetInfo,
                ),
                ..Default::default()
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
                return None;
            }
            Some((text(&name.monitorDevicePath), p.targetInfo))
        })
        .collect();
    connected()
        .into_iter()
        .map(|display| {
            let mut screen = Screen {
                id: display.id,
                name: display.name,
                host: display.handle == host,
                hz: None,
                hdr: State::Unknown,
            };
            let mut matches = targets
                .iter()
                .filter(|(id, _)| id.eq_ignore_ascii_case(&screen.id));
            let Some((_, t)) = matches.next() else {
                return screen;
            };
            if matches.next().is_some() {
                return screen;
            }
            let hz = t.refreshRate;
            if hz.Denominator > 0 && hz.Numerator > 0 {
                screen.hz = Some(hz.Numerator as f64 / hz.Denominator as f64)
            }
            let mut info = ColorInfo {
                header: header::<ColorInfo>(GET_ADVANCED_COLOR_INFO_2, t),
                ..Default::default()
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0 {
                screen.hdr = state(info.flags, info.active_mode)
            }
            screen
        })
        .collect()
}

#[test]
fn wide_gamut_is_not_hdr() {
    assert_eq!(size_of::<ColorInfo>(), 36);
    assert_eq!(state(3, 1), State::Unsupported);
    assert_eq!(state(HDR_SUPPORTED | 3, 1), State::Off);
    assert_eq!(state(HDR_SUPPORTED | 3, 2), State::On);
    assert_eq!(state(0, 2), State::Unknown);
    assert_eq!(state(HDR_SUPPORTED, 3), State::Unknown);
}

#[test]
#[ignore = "Requires a connected Windows display"]
fn live_display_details() {
    let monitors = connected();
    let screens = snapshot(monitors[0].handle);
    assert_eq!(screens.iter().filter(|s| s.host).count(), 1);
    for screen in screens {
        eprintln!("HDR {:?}, refresh rate {:?}", screen.hdr, screen.hz);
        assert!(screen.hz.is_some())
    }
}
