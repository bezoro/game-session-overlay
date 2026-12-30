pub mod preview;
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
const LIMITED_BY_POLICY: u32 = 1 << 3;
const HDR_SUPPORTED: u32 = 1 << 4;
const HDR_USER_ENABLED: u32 = 1 << 5;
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
    resolution: Option<String>,
    host: bool,
    hz: Option<f64>,
    hdr: State,
    route: Option<String>,
    #[serde(skip)]
    target: Option<DISPLAYCONFIG_PATH_TARGET_INFO>,
    #[serde(skip)]
    preference: Option<bool>,
    writable: bool,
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

// Reject cloned sources, inactive targets and routes that cannot be
// identified unambiguously. An interface path alone can survive a replug.
fn route_for(
    id: &str,
    path: &DISPLAYCONFIG_PATH_INFO,
    paths: &[DISPLAYCONFIG_PATH_INFO],
    flags: u32,
) -> Option<String> {
    let source = |p: &DISPLAYCONFIG_PATH_INFO| {
        let s = p.sourceInfo;
        (s.adapterId.HighPart, s.adapterId.LowPart, s.id)
    };
    let target = |p: &DISPLAYCONFIG_PATH_INFO| {
        let t = p.targetInfo;
        (t.adapterId.HighPart, t.adapterId.LowPart, t.id)
    };
    if id.is_empty()
        || path.targetInfo.targetAvailable == 0
        || flags & (HDR_SUPPORTED | LIMITED_BY_POLICY) != HDR_SUPPORTED
        || paths
            .iter()
            .filter(|p| source(p) == source(path) || target(p) == target(path))
            .count()
            != 1
    {
        return None;
    }
    Some(format!("{id}:{:?}:{:?}", source(path), target(path)))
}

pub fn snapshot(host: usize) -> Vec<Screen> {
    read_screens(host, for_settings())
}

fn read_screens(host: usize, displays: Vec<Display>) -> Vec<Screen> {
    let paths = paths();
    let targets: Vec<_> = paths
        .iter()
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
            Some((text(&name.monitorDevicePath), p))
        })
        .collect();
    displays
        .into_iter()
        .map(|display| {
            let mut screen = Screen {
                id: display.id,
                name: display.name,
                resolution: display.resolution,
                host: display.handle == host,
                hz: None,
                hdr: State::Unknown,
                route: None,
                target: None,
                preference: None,
                writable: false,
            };
            let mut matches = targets
                .iter()
                .filter(|(id, _)| id.eq_ignore_ascii_case(&screen.id));
            let Some((_, path)) = matches.next() else {
                return screen;
            };
            if matches.next().is_some() {
                return screen;
            }
            let t = &path.targetInfo;
            let hz = t.refreshRate;
            if hz.Denominator > 0 && hz.Numerator > 0 {
                screen.hz = Some(hz.Numerator as f64 / hz.Denominator as f64)
            }
            let mut info = ColorInfo {
                header: header::<ColorInfo>(GET_ADVANCED_COLOR_INFO_2, t),
                ..Default::default()
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0 {
                screen.hdr = state(info.flags, info.active_mode);
                if let Some(route) = route_for(&screen.id, path, &paths, info.flags) {
                    screen.route = Some(route);
                    screen.target = Some(*t);
                    let enabled = info.flags & HDR_USER_ENABLED != 0;
                    screen.preference = Some(enabled);
                    screen.writable = screen.confirmed(enabled);
                }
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
        eprintln!(
            "HDR {:?}, refresh rate {:?}, switch available: {}",
            screen.hdr, screen.hz, screen.writable
        );
        assert!(screen.hz.is_some())
    }
}

#[test]
fn hdr_routes_reject_clones_missing_devices_and_policy_blocks() {
    let mut tv = DISPLAYCONFIG_PATH_INFO::default();
    tv.targetInfo.targetAvailable = 1;
    let key = route_for("TV", &tv, &[tv], HDR_SUPPORTED).unwrap();
    let mut desk = tv;
    desk.targetInfo.id += 1;
    assert!(route_for("TV", &tv, &[tv, desk], HDR_SUPPORTED).is_none());
    desk.sourceInfo.id += 1;
    assert_eq!(
        route_for("TV", &tv, &[desk, tv], HDR_SUPPORTED),
        Some(key.clone())
    );
    assert_ne!(route_for("TV", &desk, &[desk], HDR_SUPPORTED), Some(key));
    assert!(route_for("TV", &tv, &[tv], HDR_SUPPORTED | LIMITED_BY_POLICY).is_none());
    assert!(route_for("TV", &tv, &[tv], 0).is_none());
    tv.targetInfo.targetAvailable = 0;
    assert!(route_for("TV", &tv, &[tv], HDR_SUPPORTED).is_none());
}
