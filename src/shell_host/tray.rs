//! The `Shell_TrayWnd` window (probe P2). `Shell_NotifyIcon` in every app finds the window of
//! this class and sends it `WM_COPYDATA`; with Explorer gone, ours is the one it finds.
//! Icons are kept here and the visible ones sent to the overlay, which draws them in its bar.

use crate::log::log;
use crate::tray_list::{callback_params, click_messages, decode_click, Balloon, TrayEntry, BALLOON, CLICK, REQUEST, TRAY_LIST};
use crate::tray_message::{apply, drop_dead, parse, take_balloon, TrayIcon};
use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static ICONS: RefCell<Vec<TrayIcon>> = const { RefCell::new(Vec::new()) };
    /// Windows whose clicks were refused, so each is logged once.
    static BLOCKED: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
}
/// True while a SEND timer runs; changes during it ride along instead of restarting it.
static SEND_PENDING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// The message-only window that takes the overlay's requests (`shell_request::REQUEST_CLASS`).
static REQUESTS: AtomicUsize = AtomicUsize::new(0);
/// True from the moment Windows asks to end the session, so the supervisor starts nothing
/// while apps close. Every app is asked before any is told, so this is set before the
/// overlay exits for the sign-out.
pub static ENDING: AtomicBool = AtomicBool::new(false);
/// The registered message the overlay posts to ask for the list.
static REQUEST_MESSAGE: AtomicU32 = AtomicU32::new(0);
const SEND: usize = 1;
const SWEEP: usize = 2;
const FULL: usize = 3;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn pack(low: i32, high: i32) -> isize {
    ((low as u16 as u32) | ((high as u16 as u32) << 16)) as i32 as isize
}

/// Creates the hidden tray window and the request window on the calling thread (which must
/// pump messages) and tells running apps to add their icons again.
pub fn create() {
    create_requests();
    unsafe {
        let class = wide("Shell_TrayWnd");
        let instance = GetModuleHandleW(null());
        let window_class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        // Registered already by an earlier create (a visit from Explorer gives the shell back).
        if RegisterClassW(&window_class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            log("tray: could not register Shell_TrayWnd");
            return;
        }
        let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        if window.is_null() {
            log("tray: could not create Shell_TrayWnd");
            return;
        }
        WINDOW.store(window as usize, Ordering::Relaxed);
        // Apps running at a lower integrity level may still send their icons.
        ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, null_mut());
        let request = RegisterWindowMessageW(wide(REQUEST).as_ptr());
        REQUEST_MESSAGE.store(request, Ordering::Relaxed);
        // An elevated or lower-integrity overlay may ask for the list too.
        ChangeWindowMessageFilterEx(window, request, MSGFLT_ALLOW, null_mut());
        SetTimer(window, SWEEP, 2000, None);
        SetTimer(window, FULL, 500, None);
        let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        SendNotifyMessageW(HWND_BROADCAST, created, 0, 0);
        log(&format!("tray: Shell_TrayWnd {window:?} created; TaskbarCreated sent"));
    }
}

/// Creates the overlay's request window. Unlike `Shell_TrayWnd` it keeps the default message
/// filter: only the overlay (or its `--shell-open` helper) may ask for an Explorer visit or a click.
fn create_requests() {
    unsafe {
        let class = wide(crate::shell_request::REQUEST_CLASS);
        let instance = GetModuleHandleW(null());
        let window_class = WNDCLASSW { lpfnWndProc: Some(request_proc), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        if RegisterClassW(&window_class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            log("tray: could not register the request window");
            return;
        }
        let window = CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), instance, null());
        if window.is_null() {
            log("tray: could not create the request window");
            return;
        }
        REQUESTS.store(window as usize, Ordering::Relaxed);
    }
}

/// `wparam` of the `WM_CLOSE` that `close` posts; any other `WM_CLOSE` (Restart Manager) is ignored.
const CLOSE_FROM_HOST: usize = 0x4f53;

/// Closes the tray window, so Explorer's own tray takes over. Any thread may close it, but the
/// icon list is thread-local: only a call on the tray's own (main) thread clears it.
pub fn close() {
    // The request window goes too: with no host tray a visit or a click cannot be served, and
    // the overlay then launches directly, as it does when it finds Explorer's tray.
    for window in [WINDOW.swap(0, Ordering::Relaxed), REQUESTS.swap(0, Ordering::Relaxed)] {
        if window != 0 {
            unsafe { PostMessageW(window as HWND, WM_CLOSE, CLOSE_FROM_HOST, 0) };
        }
    }
    // The apps add their icons again on TaskbarCreated; the timer that clears this died with the window.
    ICONS.with_borrow_mut(Vec::clear);
    SEND_PENDING.store(false, Ordering::Relaxed);
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_QUERYENDSESSION && crate::supervisor::session_ending(lparam) {
        ENDING.store(true, Ordering::Relaxed);
        log("session ending");
        return 1;
    }
    if message == WM_ENDSESSION && wparam == 0 {
        ENDING.store(false, Ordering::Relaxed);
        log("session end cancelled");
        return 0;
    }
    if message == WM_CLOSE && wparam != CLOSE_FROM_HOST {
        log("tray: WM_CLOSE from outside ignored");
        return 0;
    }
    if message == WM_TIMER && wparam == SEND {
        unsafe { KillTimer(window, SEND) };
        SEND_PENDING.store(false, Ordering::Relaxed);
        send_list();
        return 0;
    }
    if message == WM_TIMER && wparam == SWEEP {
        if ICONS.with_borrow_mut(|icons| drop_dead(icons, |owner| unsafe { IsWindow(owner as usize as HWND) } != 0)) {
            schedule_send(window);
        }
        return 0;
    }
    if message == WM_TIMER && wparam == FULL {
        crate::appbar::check_full_screen();
        return 0;
    }
    if message == WM_DISPLAYCHANGE {
        crate::appbar::display_changed();
        return 0;
    }
    if message != 0 && message == REQUEST_MESSAGE.load(Ordering::Relaxed) {
        schedule_send(window);
        return 0;
    }
    if message == WM_COPYDATA && lparam != 0 {
        let copy = unsafe { &*(lparam as *const COPYDATASTRUCT) };
        let data = if copy.lpData.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize) } };
        return match copy.dwData {
            1 => icon_message(window, data),
            3 => icon_rect(data),
            0 => crate::appbar::message(data),
            other => {
                log(&format!("tray: WM_COPYDATA {other} ({} bytes) not handled", data.len()));
                0
            }
        };
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// The request window's messages: the overlay's `OPEN_WITH_EXPLORER` and `CLICK` requests.
unsafe extern "system" fn request_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_CLOSE && wparam != CLOSE_FROM_HOST {
        return 0;
    }
    if message == WM_COPYDATA && lparam != 0 {
        let copy = unsafe { &*(lparam as *const COPYDATASTRUCT) };
        let data = if copy.lpData.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(copy.lpData as *const u8, copy.cbData as usize) } };
        return match copy.dwData {
            crate::shell_request::OPEN_WITH_EXPLORER => crate::explorer_visit::request(data),
            CLICK => click_icon(data),
            other => {
                log(&format!("requests: WM_COPYDATA {other} ({} bytes) not handled", data.len()));
                0
            }
        };
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Sends within 150 ms, so the burst of adds at sign-in goes out as one list. The timer is
/// not restarted by later changes, so an icon that updates constantly cannot starve the list.
fn schedule_send(window: HWND) {
    // No timer would clear the flag if SetTimer fails, so clear it here or no list is ever sent again.
    if !SEND_PENDING.swap(true, Ordering::Relaxed) && unsafe { SetTimer(window, SEND, 150, None) } == 0 {
        SEND_PENDING.store(false, Ordering::Relaxed);
        log("tray: could not start the send timer");
    }
}

fn entry(icon: &TrayIcon) -> TrayEntry {
    TrayEntry { window: icon.window, id: icon.id, callback: icon.callback, version: icon.version, icon: icon.icon, tip: icon.tip.clone() }
}

/// Sends `json` as `WM_COPYDATA` with `data` to the overlay's window; false while it is
/// not running or did not take it.
fn send_to_overlay(data: usize, mut json: Vec<u8>) -> bool {
    let overlay = unsafe { FindWindowW(wide("OmarchyOverlay.Main").as_ptr(), null()) };
    if overlay.is_null() {
        return false;
    }
    let copy = COPYDATASTRUCT { dwData: data, cbData: json.len() as u32, lpData: json.as_mut_ptr().cast() };
    let mut result = 0;
    let sent = unsafe { SendMessageTimeoutW(overlay, WM_COPYDATA, WINDOW.load(Ordering::Relaxed), &copy as *const _ as LPARAM, SMTO_ABORTIFHUNG, 500, &mut result) };
    sent != 0
}

/// Sends the visible icons to the overlay's window; nothing is sent while it is not running.
fn send_list() {
    let entries: Vec<TrayEntry> = ICONS.with_borrow(|icons| icons.iter().filter(|icon| !icon.hidden).map(entry).collect());
    let Ok(json) = serde_json::to_vec(&entries) else { return };
    if !send_to_overlay(TRAY_LIST, json) {
        log("tray: the overlay did not take the icon list");
    }
}

/// Forwards the balloon an Add or Modify carried, once; the overlay shows it in its card.
fn send_balloon(window: u32, id: u32, guid: Option<[u8; 16]>) {
    let Some((icon, title, text)) = ICONS.with_borrow_mut(|icons| take_balloon(icons, window, id, guid)) else { return };
    let Ok(json) = serde_json::to_vec(&Balloon { entry: entry(&icon), title, text }) else { return };
    if !send_to_overlay(BALLOON, json) {
        log("tray: the overlay did not take the balloon");
    }
}

fn icon_message(window: HWND, data: &[u8]) -> LRESULT {
    let Some((command, icon)) = parse(data) else {
        log(&format!("tray: unreadable icon message ({} bytes)", data.len()));
        return 0;
    };
    let line = format!(
        "tray: {command:?} window={:#x} id={} flags={:#x} callback={:#x} version={} tip={:?}",
        icon.window, icon.id, icon.flags, icon.callback, icon.version, icon.tip
    );
    let key = (icon.window, icon.id, icon.guid);
    let done = ICONS.with_borrow_mut(|icons| apply(icons, command, icon));
    log(&format!("{line} -> {}", if done { "ok" } else { "refused" }));
    if done {
        schedule_send(window);
        send_balloon(key.0, key.1, key.2);
    }
    done as LRESULT
}

/// `Shell_NotifyIconGetRect` asks where an icon is: message 1 wants its top-left corner,
/// 2 its bottom-right. Until the bar shows icons, answer a spot at the top-right corner.
fn icon_rect(data: &[u8]) -> LRESULT {
    let message = data.get(4..8).map_or(0, |bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    match message {
        1 => pack(width - 40, 0),
        2 => pack(width - 16, 24),
        _ => 0,
    }
}

/// A `CLICK` request: posts the click to the icon the host recorded under that window, ID and callback
/// (GUID icons can share the first two), with the callback and version recorded at registration. 1 when every message was posted.
fn click_icon(data: &[u8]) -> LRESULT {
    let Some((window, id, callback, kind)) = decode_click(data) else {
        log(&format!("click: unreadable request ({} bytes)", data.len()));
        return 0;
    };
    let Some(icon) = ICONS.with_borrow(|icons| icons.iter().find(|icon| icon.window == window && icon.id == id && icon.callback == callback).cloned()) else {
        log(&format!("click: no icon window={window:#x} id={id} callback={callback:#x}; ignored"));
        return 0;
    };
    post(icon.window, icon.callback, icon.id, icon.version, &kind.messages(icon.version)) as LRESULT
}

/// Posts `messages` to an icon's callback, at the cursor. False (logged once per window) when
/// the app refuses them, as one running as administrator does.
fn post(window: u32, callback: u32, id: u32, version: u32, messages: &[u32]) -> bool {
    let target = window as usize as HWND;
    let mut pid = 0;
    let mut point = POINT { x: 0, y: 0 };
    unsafe {
        GetWindowThreadProcessId(target, &mut pid);
        // The app opens its window or menu in answer, so let it take the foreground.
        AllowSetForegroundWindow(pid);
        GetCursorPos(&mut point);
    }
    for &message in messages {
        let (wparam, lparam) = callback_params(version, id, message, point.x, point.y);
        if unsafe { PostMessageW(target, callback, wparam, lparam) } == 0 && unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            if BLOCKED.with_borrow_mut(|blocked| blocked.insert(window)) {
                log("tray: click blocked (app runs as administrator?)");
            }
            return false;
        }
    }
    true
}

/// `OmarchyShell.exe --click <window> <callback> <id> <version> [right]`: sends an icon's
/// app the messages a click on it would send (numbers as `shell.log` prints them).
pub fn click(args: &[String]) {
    let number = |at: usize| args.get(at).and_then(|text| match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    });
    let (Some(window), Some(callback), Some(id), Some(version)) = (number(0), number(1), number(2), number(3)) else {
        log(&format!("click: expected <window> <callback> <id> <version> [right], got {args:?}"));
        return;
    };
    let right = args.get(4).is_some_and(|side| side == "right");
    post(window, callback, id, version, &click_messages(version, right));
    log(&format!("click: {} click sent to window={window:#x} id={id} version={version}", if right { "right" } else { "left" }));
}
