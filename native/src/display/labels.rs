//! Resolve the monitor interface to the device selected in Windows. Never
//! derive a route from a label or persist the transient display number.
use super::{text, Display};
use windows_sys::Win32::Devices::{DeviceAndDriverInstallation::*, Properties::*};

fn friendly_name(path: &str) -> Option<String> {
    let interface: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut instance = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut name = [0u16; 512];
    let mut device = 0;
    let mut kind = 0;
    let mut bytes = size_of_val(&instance) as u32;
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            interface.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            instance.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
            || instance[0] == 0
            || !instance.contains(&0)
            || CM_Locate_DevNodeW(&mut device, instance.as_ptr(), CM_LOCATE_DEVNODE_NORMAL)
                != CR_SUCCESS
        {
            return None;
        }
        bytes = size_of_val(&name) as u32;
        if CM_Get_DevNode_PropertyW(
            device,
            &DEVPKEY_Device_FriendlyName,
            &mut kind,
            name.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
        {
            return None;
        }
    }
    Some(text(&name))
}

fn clean_name(name: &str) -> Option<&str> {
    let name = name.trim();
    let title = name
        .strip_prefix("Generic Monitor (")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(name)
        .trim();
    (!title.is_empty() && !title.chars().any(char::is_control)).then_some(title)
}

// GetMonitorInfo can return logical coordinates on a DPI-virtualized worker.
// EnumDisplaySettings reads the current desktop mode in physical pixels.
fn resolution(source: &[u16; 32]) -> Option<String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    if source[0] == 0
        || !source.contains(&0)
        || unsafe { EnumDisplaySettingsW(source.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) } == 0
        || mode.dmPelsWidth == 0
        || mode.dmPelsHeight == 0
    {
        return None;
    }
    Some(format!("{}×{}", mode.dmPelsWidth, mode.dmPelsHeight))
}

fn disambiguate(displays: &mut [Display]) {
    // Disambiguate identical model names using their current GDI sources,
    // including when both displays have the same resolution.
    let mut names = std::collections::HashMap::new();
    for screen in displays.iter() {
        *names.entry(screen.name.clone()).or_insert(0) += 1;
    }
    for screen in displays {
        let label = &mut screen.name;
        if names[label] > 1 {
            if let Some(number) = text(&screen.source)
                .strip_prefix(r"\\.\DISPLAY")
                .and_then(|n| n.parse::<u32>().ok())
            {
                label.push_str(&format!(" (Display {number})"));
            }
        }
    }
}

// Only the settings worker needs the additional Plug and Play lookups.
// Guide placement and HDR recovery use the original interface paths directly.
pub fn for_settings() -> Vec<Display> {
    let mut displays = super::connected();
    for display in &mut displays {
        if let Some(friendly) = friendly_name(&display.id) {
            if let Some(title) = clean_name(&friendly) {
                display.name = title.to_owned();
            }
        }
        display.resolution = resolution(&display.source);
        if display.name.is_empty() {
            display.name = "Monitor".into();
        }
    }
    disambiguate(&mut displays);
    displays
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_unwrapped_titles_and_trim_only_the_generic_wrapper() {
        assert_eq!(
            clean_name("Generic Monitor (Living room TV)"),
            Some("Living room TV")
        );
        assert_eq!(clean_name("Studio (HDR)"), Some("Studio (HDR)"));
        assert_eq!(clean_name("  Room · TV  "), Some("Room · TV"));
        assert_eq!(clean_name("Generic Monitor ()"), None);
        assert_eq!(clean_name("TV\nMonitor"), None);
    }

    #[test]
    fn duplicate_titles_are_distinct_without_changing_priority_targets() {
        let monitor = |n| Display {
            id: format!("path{n}"),
            name: "Office".into(),
            resolution: None,
            handle: n as usize,
            source: {
                let mut source = [0; 32];
                for (unit, output) in format!(r"\\.\DISPLAY{n}").encode_utf16().zip(&mut source) {
                    *output = unit;
                }
                source
            },
        };
        let mut list = [monitor(4), monitor(2)];
        disambiguate(&mut list);
        assert_eq!(list[0].name, "Office (Display 4)");
        assert_eq!(list[1].name, "Office (Display 2)");
        assert_eq!(
            super::super::resolve(&["path2".into()], &list, &[], None),
            Some(2)
        );
    }

    #[test]
    #[ignore = "Read-only check. Prints the names of connected Windows displays."]
    fn live_monitor_labels() {
        use windows_sys::Win32::UI::HiDpi::*;
        let mut expected = None;
        for awareness in [
            DPI_AWARENESS_CONTEXT_UNAWARE,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ] {
            let previous = unsafe { SetThreadDpiAwarenessContext(awareness) };
            assert!(!previous.is_null());
            let displays = for_settings();
            unsafe {
                SetThreadDpiAwarenessContext(previous);
            }
            assert!(!displays.is_empty());
            let names = displays
                .iter()
                .map(|d| (d.id.clone(), (d.name.clone(), d.resolution.clone())))
                .collect::<std::collections::BTreeMap<_, _>>();
            if let Some(previous) = expected {
                assert_eq!(
                    names, previous,
                    "DPI awareness changed the reported desktop mode"
                );
            }
            expected = Some(names);
            for display in displays {
                let mode = display.resolution.expect("Current desktop mode");
                eprintln!("{} · {mode}", display.name);
                assert!(mode.contains('×'));
                if let Some(name) = friendly_name(&display.id) {
                    if let Some(title) = clean_name(&name) {
                        assert!(display.name.starts_with(title));
                    }
                }
            }
        }
    }
}
