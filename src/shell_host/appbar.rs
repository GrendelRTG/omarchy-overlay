//! App bars (probe P3): `SHAppBarMessage` in every app sends `WM_COPYDATA` with `dwData == 0`
//! to the `Shell_TrayWnd` window. Explorer answers by keeping a list of bars, placing each one
//! at its edge and taking its space out of the monitor's work area; with Explorer gone, so do we.
//!
//! The 64-byte message (`APPBARMSGDATAV3`, layout from ManagedShell): an `APPBARDATA` with
//! 32-bit handles (cbSize 0, hWnd 4, callback 8, edge 12, rc 16..32, lParam 32..40), then
//! the command at 40, a shared-memory handle at 48 and the caller's process ID at 56. Position
//! queries read and write the caller's `APPBARDATA` through that shared memory.

use crate::log::log;
use crate::work_area::{auto_hide_bar, edge, full_screen_monitor, full_screen_notices, on_monitor, place, set_auto_hide, work_area, AutoHide, Edge, Rect};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY};
use windows_sys::Win32::UI::Shell::{ABM_ACTIVATE, ABM_GETAUTOHIDEBAR, ABM_GETAUTOHIDEBAREX, ABM_SETAUTOHIDEBAR, ABM_SETAUTOHIDEBAREX, ABM_GETSTATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED, ABN_FULLSCREENAPP, ABN_POSCHANGED, ABS_ALWAYSONTOP};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, PostMessageW, SystemParametersInfoW, SPIF_SENDCHANGE, SPI_SETWORKAREA};

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHLockShared(shared: *mut c_void, process: u32) -> *mut c_void;
    fn SHUnlockShared(data: *const c_void) -> i32;
}

struct Bar {
    window: u32,
    callback: u32,
    /// The monitor, edge and thickness the bar asked for in its last `ABM_SETPOS`.
    placed: Option<(Rect, Edge, i32)>,
}

thread_local! {
    static BARS: RefCell<Vec<Bar>> = const { RefCell::new(Vec::new()) };
    /// The monitor a full-screen app covers, as of the last `check_full_screen`.
    static FULL: Cell<Option<Rect>> = const { Cell::new(None) };
    static AUTO_HIDE: RefCell<Vec<AutoHide>> = const { RefCell::new(Vec::new()) };
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn rect_at(data: &[u8], at: usize) -> Rect {
    let value = |offset: usize| u32_at(data, at + offset) as i32;
    Rect { left: value(0), top: value(4), right: value(8), bottom: value(12) }
}

fn win_rect(rect: Rect) -> RECT {
    RECT { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
}

/// Forgets every bar and auto-hide claim, as Explorer does when it closes: the shell is
/// handed over, and the apps register again on `TaskbarCreated`.
pub fn forget_all() {
    BARS.with_borrow_mut(Vec::clear);
    AUTO_HIDE.with_borrow_mut(Vec::clear);
}

pub fn message(data: &[u8]) -> LRESULT {
    if data.len() != 64 || u32_at(data, 0) != 40 {
        log(&format!("appbar: unexpected message ({} bytes)", data.len()));
        return 0;
    }
    let (window, callback, command) = (u32_at(data, 4), u32_at(data, 8), u32_at(data, 40));
    let shared = i64::from_le_bytes(data[48..56].try_into().unwrap()) as isize as *mut c_void;
    let process = u32_at(data, 56);
    // A bar whose app crashed never sent ABM_REMOVE; drop it, as Explorer does, or its space stays taken.
    BARS.with_borrow_mut(|bars| bars.retain(|bar| unsafe { IsWindow(bar.window as usize as HWND) } != 0));
    AUTO_HIDE.with_borrow_mut(|list| list.retain(|bar| unsafe { IsWindow(bar.window as usize as HWND) } != 0));
    match command {
        ABM_NEW => BARS.with_borrow_mut(|bars| {
            if bars.iter().any(|bar| bar.window == window) {
                return 0;
            }
            bars.push(Bar { window, callback, placed: None });
            log(&format!("appbar: new bar window={window:#x}"));
            1
        }),
        ABM_REMOVE => {
            BARS.with_borrow_mut(|bars| bars.retain(|bar| bar.window != window));
            AUTO_HIDE.with_borrow_mut(|list| list.retain(|bar| bar.window != window));
            log(&format!("appbar: removed bar window={window:#x}"));
            update(window);
            1
        }
        ABM_QUERYPOS | ABM_SETPOS => with_shared(shared, process, |abd| position(window, command == ABM_SETPOS, abd)),
        ABM_GETSTATE => ABS_ALWAYSONTOP as LRESULT,
        ABM_ACTIVATE | ABM_WINDOWPOSCHANGED => 1,
        ABM_GETAUTOHIDEBAR | ABM_GETAUTOHIDEBAREX | ABM_SETAUTOHIDEBAR | ABM_SETAUTOHIDEBAREX => {
            let Some(edge) = edge(u32_at(data, 12)) else { return 0 };
            let ex = command == ABM_GETAUTOHIDEBAREX || command == ABM_SETAUTOHIDEBAREX;
            let monitor = if ex { monitor_of(rect_at(data, 16)) } else { primary_monitor() };
            if command == ABM_GETAUTOHIDEBAR || command == ABM_GETAUTOHIDEBAREX {
                return AUTO_HIDE.with_borrow(|list| auto_hide_bar(list, edge, monitor)) as LRESULT;
            }
            let on = u32_at(data, 32) != 0;
            let done = AUTO_HIDE.with_borrow_mut(|list| set_auto_hide(list, window, edge, monitor, on));
            log(&format!("appbar: window={window:#x} auto-hide {edge:?} {} {}", if on { "claim" } else { "release" }, if done { "ok" } else { "refused" }));
            done as LRESULT
        }
        // Anything else (ABM_SETSTATE, ABM_GETTASKBARPOS) is refused: there is no taskbar.
        _ => 0,
    }
}

fn with_shared(shared: *mut c_void, process: u32, use_data: impl FnOnce(&mut [u8]) -> LRESULT) -> LRESULT {
    let data = unsafe { SHLockShared(shared, process) };
    if data.is_null() {
        log("appbar: could not open the caller's shared memory");
        return 0;
    }
    let result = use_data(unsafe { std::slice::from_raw_parts_mut(data as *mut u8, 40) });
    unsafe { SHUnlockShared(data) };
    result
}

/// Answers `ABM_QUERYPOS` (where may this bar go?) and `ABM_SETPOS` (put it there): the bar
/// keeps the thickness it asked for and goes inside what bars registered before it left.
fn position(window: u32, set: bool, abd: &mut [u8]) -> LRESULT {
    let Some(edge) = edge(u32_at(abd, 12)) else { return 0 };
    let asked = rect_at(abd, 16);
    let thickness = match edge {
        Edge::Top | Edge::Bottom => asked.bottom - asked.top,
        Edge::Left | Edge::Right => asked.right - asked.left,
    };
    let monitor = monitor_of(asked);
    let rect = BARS.with_borrow_mut(|bars| {
        let mine = bars.iter().position(|bar| bar.window == window)?;
        let before: Vec<_> = bars[..mine].iter().filter_map(|bar| bar.placed).collect();
        let taken = on_monitor(&before, monitor);
        if set {
            bars[mine].placed = Some((monitor, edge, thickness));
        }
        Some(place(monitor, &taken, edge, thickness))
    });
    let Some(rect) = rect else { return 0 };
    for (offset, value) in [rect.left, rect.top, rect.right, rect.bottom].into_iter().enumerate() {
        abd[16 + offset * 4..20 + offset * 4].copy_from_slice(&value.to_le_bytes());
    }
    if set {
        log(&format!("appbar: window={window:#x} placed at {rect:?}"));
        update(window);
    }
    1
}

fn primary_monitor() -> Rect {
    monitor_of_handle(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })
}

fn monitor_of(rect: Rect) -> Rect {
    monitor_of_handle(unsafe { MonitorFromRect(&win_rect(rect), MONITOR_DEFAULTTONEAREST) })
}

fn monitor_of_handle(monitor: HMONITOR) -> Rect {
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..std::mem::zeroed() };
        GetMonitorInfoW(monitor, &mut info);
        let RECT { left, top, right, bottom } = info.rcMonitor;
        Rect { left, top, right, bottom }
    }
}

pub fn monitors() -> Vec<Rect> {
    monitor_devices().into_iter().map(|(_, rect)| rect).collect()
}

/// Every monitor's device name (such as `\\.\DISPLAY1`) and rectangle.
pub fn monitor_devices() -> Vec<(String, Rect)> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) } != 0 {
            let RECT { left, top, right, bottom } = info.monitorInfo.rcMonitor;
            let end = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            unsafe { (*(list as *mut Vec<(String, Rect)>)).push((String::from_utf16_lossy(&info.szDevice[..end]), Rect { left, top, right, bottom })) };
        }
        1
    }
    let mut list = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &mut list as *mut Vec<(String, Rect)> as LPARAM) };
    list
}

/// Sets every monitor's work area from the bars on it, then tells the other bars to re-place.
fn update(changed: u32) {
    // Copy and let go of BARS first: SPIF_SENDCHANGE waits on every window, and while it waits
    // another app's ABM_* message can arrive here and borrow BARS again.
    let (placed, others): (Vec<_>, Vec<_>) = BARS.with_borrow(|bars| {
        (bars.iter().filter_map(|bar| bar.placed).collect(), bars.iter().filter(|bar| bar.window != changed).map(|bar| (bar.window, bar.callback)).collect())
    });
    for monitor in monitors() {
        let mut area = win_rect(work_area(monitor, &on_monitor(&placed, monitor)));
        if unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut area as *mut RECT as *mut c_void, SPIF_SENDCHANGE) } == 0 {
            log(&format!("appbar: could not set the work area of {monitor:?}"));
        }
    }
    for (window, callback) in others {
        unsafe { PostMessageW(window as usize as _, callback, ABN_POSCHANGED as usize, 0) };
    }
}

/// True when the foreground window is one that must not count as a full-screen app: none,
/// minimized, the desktop, or one of ours (the host's own windows and the overlay's bar).
unsafe fn ignored(window: HWND) -> bool {
    unsafe {
        if window.is_null() || IsIconic(window) != 0 || window == GetShellWindow() {
            return true;
        }
        let mut class = [0u16; 32];
        let length = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        if class == "Progman" || class == "WorkerW" {
            return true;
        }
        let (mut process, mut overlay_process) = (0, 0);
        GetWindowThreadProcessId(window, &mut process);
        let overlay: Vec<u16> = "OmarchyOverlay.Main\0".encode_utf16().collect();
        GetWindowThreadProcessId(FindWindowW(overlay.as_ptr(), std::ptr::null()), &mut overlay_process);
        process == GetCurrentProcessId() || (overlay_process != 0 && process == overlay_process)
    }
}

/// Tells the bars on a monitor when an app starts or stops covering all of it (`ABN_FULLSCREENAPP`).
pub fn check_full_screen() {
    let now = unsafe {
        let window = GetForegroundWindow();
        let mut rect = std::mem::zeroed();
        if ignored(window) || GetWindowRect(window, &mut rect) == 0 {
            None
        } else {
            let RECT { left, top, right, bottom } = rect;
            full_screen_monitor(Rect { left, top, right, bottom }, &monitors())
        }
    };
    for (monitor, started) in full_screen_notices(FULL.replace(now), now) {
        log(&format!("appbar: full screen {} {monitor:?}", if started { "on" } else { "off" }));
        post_full_screen(Some(monitor), started);
    }
}

/// Posts `ABN_FULLSCREENAPP` to the bars on `monitor`, or to every bar when it is `None`.
// Not unit-tested: it only reads the window list and posts messages, so it needs Windows.
fn post_full_screen(monitor: Option<Rect>, started: bool) {
    let targets: Vec<_> = BARS.with_borrow(|bars| {
        bars.iter().filter(|bar| monitor.is_none_or(|m| monitor_of_handle(unsafe { MonitorFromWindow(bar.window as usize as HWND, MONITOR_DEFAULTTONEAREST) }) == m)).map(|bar| (bar.window, bar.callback)).collect()
    });
    for (window, callback) in targets {
        unsafe { PostMessageW(window as usize as _, callback, ABN_FULLSCREENAPP as usize, started as LPARAM) };
    }
}

/// The monitors changed: forget where bars sat (the old rects may not exist any more), reset
/// the work areas and tell every bar to place itself again.
pub fn display_changed() {
    BARS.with_borrow_mut(|bars| bars.iter_mut().for_each(|bar| bar.placed = None));
    // An app that changed the resolution on exit (a game) ends full screen before the next tick
    // sees it, so owe the bars the "off"; the old monitor may be gone, hence every bar.
    if FULL.replace(None).is_some() {
        post_full_screen(None, false);
    }
    update(0);
}
