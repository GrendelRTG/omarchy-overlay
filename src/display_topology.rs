//! Omarchy's display keys, on Windows' own display topology (what Win+P switches):
//! the laptop screen off or back on, and mirroring.
use windows_sys::Win32::Devices::Display::*;

/// The topology Windows uses now: internal, clone, extend or external; None when Windows
/// would not say.
pub(super) unsafe fn current() -> Option<i32> {
    let (mut paths, mut modes) = (0u32, 0u32);
    if GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut paths, &mut modes) != 0 {
        return None;
    }
    let mut path = vec![std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>(); paths as usize];
    let mut mode = vec![std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>(); modes as usize];
    let mut topology = 0;
    (QueryDisplayConfig(
        QDC_DATABASE_CURRENT,
        &mut paths,
        path.as_mut_ptr(),
        &mut modes,
        mode.as_mut_ptr(),
        &mut topology,
    ) == 0)
        .then_some(topology)
}
unsafe fn set(flag: u32) -> bool {
    SetDisplayConfig(0, std::ptr::null(), 0, std::ptr::null(), flag | SDC_APPLY) == 0
}
/// Omarchy's Super+Ctrl+Delete: the laptop screen off (external screens only), or back
/// on (extended). The text says what happened.
pub(super) unsafe fn toggle_laptop() -> Result<&'static str, String> {
    if current() == Some(DISPLAYCONFIG_TOPOLOGY_EXTERNAL) {
        set(SDC_TOPOLOGY_EXTEND).then_some("Laptop screen on").ok_or_else(|| "Windows did not turn the laptop screen back on.".into())
    } else {
        set(SDC_TOPOLOGY_EXTERNAL)
            .then_some("Laptop screen off")
            .ok_or_else(|| "Windows did not turn the laptop screen off: is an external screen connected?".into())
    }
}
/// Omarchy's mirror toggle: the same picture on every screen, or extended again.
pub(super) unsafe fn toggle_mirror() -> Result<&'static str, String> {
    if current() == Some(DISPLAYCONFIG_TOPOLOGY_CLONE) {
        set(SDC_TOPOLOGY_EXTEND).then_some("Screens extended").ok_or_else(|| "Windows did not extend the screens.".into())
    } else {
        set(SDC_TOPOLOGY_CLONE).then_some("Screens mirrored").ok_or_else(|| "Windows did not mirror the screens: is a second screen connected?".into())
    }
}

/// Windows' scale steps, in percent. The display settings list the same ones.
const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];
/// Windows' scale of one display, relative to its recommended step: min, current, max.
/// Undocumented (device info type -3; -4 sets it), but what Settings itself uses.
#[repr(C)]
struct ScaleGet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    current: i32,
    max: i32,
}
#[repr(C)]
struct ScaleSet {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    relative: i32,
}
/// The scale step after `current` (relative steps, clamped to the display's range), and
/// its percent; None at the end of the range.
fn next_scale(min: i32, current: i32, max: i32, up: bool) -> Option<(i32, u32)> {
    let next = if up { current + 1 } else { current - 1 };
    (min..=max).contains(&next).then(|| (next, SCALES[(next - min).clamp(0, 11) as usize]))
}
/// Omarchy's Super + Slash and Super + Alt + Slash: the next larger or smaller scale for
/// the display that shows `monitor`. The text says what happened.
pub(super) unsafe fn step_scale(
    monitor: windows_sys::Win32::Graphics::Gdi::HMONITOR,
    up: bool,
) -> Result<String, String> {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFOEXW};
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(monitor, &mut info.monitorInfo) == 0 {
        return Err("Windows did not say which display this is.".into());
    }
    let (mut paths, mut modes) = (0u32, 0u32);
    if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
        return Err("Windows did not list the displays.".into());
    }
    let mut path = vec![std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>(); paths as usize];
    let mut mode = vec![std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>(); modes as usize];
    if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), std::ptr::null_mut()) != 0 {
        return Err("Windows did not list the displays.".into());
    }
    for source in path[..paths as usize].iter().map(|p| p.sourceInfo) {
        let mut name: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
        name.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: source.adapterId,
            id: source.id,
        };
        if DisplayConfigGetDeviceInfo(&mut name.header) != 0 || name.viewGdiDeviceName != info.szDevice {
            continue;
        }
        let header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: -3, size: size_of::<ScaleGet>() as u32, ..name.header };
        let mut get = ScaleGet { header, min: 0, current: 0, max: 0 };
        if DisplayConfigGetDeviceInfo(&mut get.header) != 0 {
            return Err("Windows did not say this display's scale.".into());
        }
        let Some((relative, percent)) = next_scale(get.min, get.current, get.max, up) else {
            return Ok(format!("Scale {}% is the {} for this display", SCALES[(get.current - get.min).clamp(0, 11) as usize], if up { "largest" } else { "smallest" }));
        };
        let set = ScaleSet { header: DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: -4, size: size_of::<ScaleSet>() as u32, ..header }, relative };
        return if DisplayConfigSetDeviceInfo(&set.header) == 0 {
            Ok(format!("Scale {percent}%"))
        } else {
            Err("Windows did not change the scale.".into())
        };
    }
    Err("Windows did not find this display among the active ones.".into())
}

#[cfg(test)]
mod tests {
    use super::next_scale;
    #[test]
    fn scale_steps_stay_in_range() {
        // Recommended 150%: min is -2 steps (100%), max +3 (225%).
        assert_eq!(next_scale(-2, 0, 3, true), Some((1, 175)));
        assert_eq!(next_scale(-2, 0, 3, false), Some((-1, 125)));
        assert_eq!(next_scale(-2, -2, 3, false), None);
        assert_eq!(next_scale(-2, 3, 3, true), None);
    }
}
