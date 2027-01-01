//! Explorer on demand. Without Explorer, Settings pages and Store apps cannot open, so when the
//! overlay asks (`WM_COPYDATA` to our `Shell_TrayWnd`), the host gives the shell to Explorer
//! for a moment, opens the target, ends that Explorer and lets Windows start the shell again.
//! Explorer is ended with `TerminateProcess`: its own exit request closes the apps it brokered.
//! `tick` is the pure state machine; the Windows glue below it runs on the host's main thread.

/// The step of a visit. `since` is the time (ms) the step began.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Idle,
    /// Our desktop and tray windows were told to close; waiting for them to go.
    Closing { since: u64 },
    /// Explorer was started; waiting for it to own the shell window.
    Starting { since: u64 },
    /// Explorer owns the shell; waiting for its start menu host, which the apps' frames need.
    Waiting { since: u64 },
    /// The target was opened; waiting for the app's window.
    Opening { since: u64 },
    /// Explorer stays while Store app windows are open (it would orphan them, and Windows
    /// would suspend them), or while it shows a folder or copy window of its own (they would
    /// die with it). `since` is when one was last seen, or when the stay began.
    Staying { since: u64 },
    /// Explorer was ended; waiting for it to be gone.
    Ending { since: u64 },
    /// Explorer is gone; waiting for Windows to start the registered shell again.
    Handing { since: u64 },
}

/// What the glue must do after a `tick`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Order {
    None,
    StartExplorer,
    Open,
    /// End the visiting Explorer, hard.
    Kill,
    /// A new host runs: this one leaves.
    Exit,
    /// No new host came (or Explorer would not end): take the shell back.
    Reclaim,
}

/// What the glue saw this tick.
#[derive(Default)]
pub struct Seen {
    pub ours_gone: bool,
    pub explorer_shell: bool,
    /// A start menu host process that was not running when the visit began.
    pub ready: bool,
    /// `ShellExecute` returned more than 32.
    pub launched: bool,
    /// `ShellExecute` returned 32 or less.
    pub refused: bool,
    /// A new, visible, uncloaked app frame with the app's own window in it.
    pub app_up: bool,
    pub explorer_gone: bool,
    /// How many app frames hold a Store app's own `CoreWindow` (any app, shown or not).
    pub app_windows: u32,
    /// A Store app process seen during the visit still runs. A frame in a higher window band
    /// (Calculator's "Keep on top") is not listed, so its process is what holds the stay.
    pub tracked_alive: bool,
    /// The visiting Explorer shows a folder or a copy's progress; ending it would close them.
    pub explorer_windows: bool,
    pub other_host: bool,
    /// The shell tray belongs to an Explorer that is not the visiting one: Windows started
    /// Explorer as the shell (shell mode was turned off), so it is a handover.
    pub explorer_tray: bool,
}

const CLOSE: u64 = 2_000;
const START: u64 = 10_000;
const READY: u64 = 3_000;
const OPEN: u64 = 15_000;
/// How long a launch that opened no new frame (the app was already running) is waited for.
const FRAME: u64 = 1_500;
/// How long no Store app window must be open before Explorer is ended.
const GONE: u64 = 1_000;
const END: u64 = 5_000;
const HAND: u64 = 5_000;

/// Starts a visit; refused while one runs.
pub fn begin(step: Step, now: u64) -> Option<Step> {
    (step == Step::Idle).then_some(Step::Closing { since: now })
}

pub fn tick(step: Step, now: u64, seen: &Seen) -> (Step, Order) {
    let over = |since: u64, limit: u64| now.saturating_sub(since) >= limit;
    let end = (Step::Ending { since: now }, Order::Kill);
    match step {
        Step::Idle => (step, Order::None),
        Step::Closing { since } if seen.ours_gone || over(since, CLOSE) => (Step::Starting { since: now }, Order::StartExplorer),
        Step::Starting { .. } if seen.explorer_shell => (Step::Waiting { since: now }, Order::None),
        Step::Starting { since } if over(since, START) => end,
        Step::Waiting { since } if seen.ready || over(since, READY) => (Step::Opening { since: now }, Order::Open),
        Step::Opening { since } if seen.app_up || seen.refused || (seen.launched && over(since, FRAME)) || over(since, OPEN) => {
            (Step::Staying { since: now }, Order::None)
        }
        Step::Staying { .. } if seen.explorer_gone => (Step::Handing { since: now }, Order::None),
        Step::Staying { .. } if seen.app_windows > 0 || seen.tracked_alive || seen.explorer_windows => (Step::Staying { since: now }, Order::None),
        Step::Staying { since } if over(since, GONE) => end,
        Step::Ending { .. } if seen.explorer_gone => (Step::Handing { since: now }, Order::None),
        // Still there one END after the Kill: give up on it and take the shell back.
        Step::Ending { since } if over(since, END) => (Step::Idle, Order::Reclaim),
        Step::Handing { .. } if seen.other_host || seen.explorer_tray => (Step::Idle, Order::Exit),
        Step::Handing { since } if over(since, HAND) => (Step::Idle, Order::Reclaim),
        _ => (step, Order::None),
    }
}

/// Shell processes that can own a frame's `CoreWindow` or outlive Explorer; never held for.
const SHELL_PARTS: [&str; 10] = [
    "explorer.exe",
    "applicationframehost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "omarchyshell.exe",
    "omarchyoverlay.exe",
];

/// Whether process `pid` (image file name `image`, lower case) is a Store app a stay holds for:
/// not the visiting Explorer, not a shell process, and one we could look at.
pub fn trackable(pid: u32, image: Option<&str>, explorer: u32) -> bool {
    pid != 0 && pid != explorer && image.is_some_and(|name| !SHELL_PARTS.contains(&name))
}

#[cfg(windows)]
pub use glue::request;

#[cfg(windows)]
mod glue {
    use super::{begin, tick, trackable, Order, Seen, Step};
    use crate::log::log;
    use crate::shell_request::decode;
    use std::cell::{Cell, RefCell};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetShellWindow, GetWindowThreadProcessId, IsWindowVisible, KillTimer, SetTimer, SW_SHOWNORMAL,
    };

    /// The process Explorer's immersive shell starts; the apps' frames need it.
    const START_MENU_HOST: &str = "startmenuexperiencehost.exe";

    thread_local! {
        static STEP: Cell<Step> = const { Cell::new(Step::Idle) };
        static TARGET: RefCell<String> = const { RefCell::new(String::new()) };
        /// The Explorer this visit started; only this process is ever ended.
        static EXPLORER: Cell<u32> = const { Cell::new(0) };
        /// Whether the first tick already told our windows to close.
        static CLOSED: Cell<bool> = const { Cell::new(false) };
        static TIMER: Cell<usize> = const { Cell::new(0) };
        /// True while a tick runs; `ShellExecuteW` pumps messages, and the timer fires inside it.
        static BUSY: Cell<bool> = const { Cell::new(false) };
        /// Start menu host processes that ran before Explorer was started.
        static HOSTS_BEFORE: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        /// App frames that were open when the target was opened; only a new one counts.
        static FRAMES_BEFORE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
        /// What `ShellExecuteW` said: 0 not called yet, 1 more than 32, 2 32 or less.
        static OPENED: Cell<u8> = const { Cell::new(0) };
        static BEGAN: Cell<u64> = const { Cell::new(0) };
        /// Store app processes seen during this visit (window owners, the activated pid); the
        /// stay holds while one runs, even when its window is not listed.
        static TRACKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn now() -> u64 {
        unsafe { GetTickCount64() }
    }

    fn tray_window() -> HWND {
        unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null_mut()) }
    }

    fn pid_of(window: HWND) -> u32 {
        let mut pid = 0;
        if !window.is_null() {
            unsafe { GetWindowThreadProcessId(window, &mut pid) };
        }
        pid
    }

    /// The file name (lower case) of the image of process `pid`.
    fn image_name(pid: u32) -> Option<String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let mut buffer = [0u16; 1024];
            let mut size = buffer.len() as u32;
            let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) != 0;
            CloseHandle(process);
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            ok.then(|| path.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase())
        }
    }

    fn process_gone(pid: u32) -> bool {
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return true;
            }
            let done = WaitForSingleObject(process, 0) == 0;
            CloseHandle(process);
            done
        }
    }

    /// The pids of the running processes whose image file name is `name` (lower case).
    fn pids_named(name: &str) -> Vec<u32> {
        let mut found = Vec::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot.is_null() || snapshot as isize == -1 {
                return found;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(name) {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        found
    }

    fn class_of(window: HWND) -> String {
        let mut class = [0u16; 64];
        let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&class[..length])
    }

    /// Every top-level window.
    fn top_windows() -> Vec<HWND> {
        unsafe extern "system" fn each(window: HWND, list: LPARAM) -> i32 {
            unsafe { (*(list as *mut Vec<usize>)).push(window as usize) };
            1
        }
        let mut list: Vec<usize> = Vec::new();
        unsafe { EnumWindows(Some(each), &mut list as *mut _ as LPARAM) };
        list.into_iter().map(|window| window as HWND).collect()
    }

    /// Every top-level `ApplicationFrameWindow`.
    fn frames() -> Vec<HWND> {
        top_windows().into_iter().filter(|&window| class_of(window) == "ApplicationFrameWindow").collect()
    }

    /// Whether Explorer `pid` shows a folder window or a copy/move progress window.
    fn explorer_windows(pid: u32) -> bool {
        pid != 0
            && top_windows().into_iter().any(|window| {
                pid_of(window) == pid
                    && unsafe { IsWindowVisible(window) != 0 }
                    && matches!(class_of(window).as_str(), "CabinetWClass" | "OperationStatusWindow")
            })
    }

    /// A frame that is shown: visible, not cloaked, with the app's own `CoreWindow` in it (an
    /// empty splash frame has none, or one owned by the frame host).
    fn frame_shown(frame: HWND) -> bool {
        unsafe {
            let mut cloaked = 0u32;
            let core = FindWindowExW(frame, null_mut(), wide("Windows.UI.Core.CoreWindow").as_ptr(), null());
            IsWindowVisible(frame) != 0
                && DwmGetWindowAttribute(frame, DWMWA_CLOAKED as u32, (&mut cloaked as *mut u32).cast(), 4) == 0
                && cloaked == 0
                && !core.is_null()
                && pid_of(core) != pid_of(frame)
        }
    }

    /// The owners of the app frames that hold a Store app's own window, shown or not (a minimized
    /// app counts), one per frame.
    fn app_pids() -> Vec<u32> {
        frames()
            .into_iter()
            .filter_map(|frame| {
                let core = unsafe { FindWindowExW(frame, null_mut(), wide("Windows.UI.Core.CoreWindow").as_ptr(), null()) };
                let owner = pid_of(core);
                (!core.is_null() && owner != pid_of(frame)).then_some(owner)
            })
            .collect()
    }

    /// Adds the Store app processes among `pids` to `TRACKED`.
    fn track(pids: &[u32]) {
        for &pid in pids {
            if !TRACKED.with_borrow(|tracked| tracked.contains(&pid)) && trackable(pid, image_name(pid).as_deref(), EXPLORER.get()) {
                TRACKED.with_borrow_mut(|tracked| tracked.push(pid));
            }
        }
    }

    fn start_menu_host_ready() -> bool {
        let before = HOSTS_BEFORE.with_borrow(Clone::clone);
        pids_named(START_MENU_HOST).iter().any(|pid| !before.contains(pid))
    }

    /// Called by the request window for an `OPEN_WITH_EXPLORER` message. Returns 1 at once (the overlay
    /// waits for it); the windows close on the first tick, after this returns.
    pub fn request(data: &[u8]) -> LRESULT {
        let Some(target) = decode(data) else {
            log("visit: refused a request that is not a known target");
            return 0;
        };
        let Some(step) = begin(STEP.get(), now()) else {
            log("visit already running; dropped");
            return 0;
        };
        let timer = unsafe { SetTimer(null_mut(), 0, 100, Some(timer_proc)) };
        if timer == 0 {
            log("visit: could not start the timer");
            return 0;
        }
        log(&format!("visit: begin for {target}"));
        TARGET.set(target);
        EXPLORER.set(0);
        CLOSED.set(false);
        OPENED.set(0);
        TRACKED.take();
        TIMER.set(timer);
        BEGAN.set(now());
        STEP.set(step);
        1
    }

    fn seen(step: Step) -> Seen {
        let pid = EXPLORER.get();
        let shell = unsafe { GetShellWindow() };
        let mut seen = Seen::default();
        match step {
            Step::Closing { .. } => seen.ours_gone = shell.is_null() && tray_window().is_null(),
            Step::Starting { .. } => {
                let owner = pid_of(shell);
                seen.explorer_shell = owner != 0 && image_name(owner).as_deref() == Some("explorer.exe");
                if seen.explorer_shell {
                    // The Explorer that owns the shell window now is the only one we end.
                    EXPLORER.set(owner);
                }
            }
            Step::Waiting { .. } => seen.ready = start_menu_host_ready(),
            Step::Opening { .. } => {
                seen.launched = OPENED.get() == 1;
                seen.refused = OPENED.get() == 2;
                let before = FRAMES_BEFORE.with_borrow(Clone::clone);
                seen.app_up = frames().into_iter().any(|frame| !before.contains(&(frame as usize)) && frame_shown(frame));
                track(&app_pids());
            }
            Step::Staying { .. } => {
                let apps = app_pids();
                seen.app_windows = apps.len() as u32;
                track(&apps);
                TRACKED.with_borrow_mut(|tracked| tracked.retain(|&app| !process_gone(app)));
                seen.tracked_alive = TRACKED.with_borrow(|tracked| !tracked.is_empty());
                seen.explorer_windows = explorer_windows(pid);
                seen.explorer_gone = pid != 0 && process_gone(pid);
            }
            Step::Ending { .. } => seen.explorer_gone = if pid != 0 { process_gone(pid) } else { tray_window().is_null() },
            Step::Handing { .. } => {
                let tray = tray_window();
                let owner = pid_of(tray);
                let image = if tray.is_null() || owner == std::process::id() { None } else { image_name(owner) };
                seen.other_host = image.as_deref() == Some("omarchyshell.exe");
                seen.explorer_tray = image.as_deref() == Some("explorer.exe") && owner != pid;
            }
            _ => {}
        }
        seen
    }

    unsafe extern "system" fn timer_proc(_window: HWND, _message: u32, _id: usize, _time: u32) {
        if BUSY.replace(true) {
            return;
        }
        tick_once();
        BUSY.set(false);
    }

    fn tick_once() {
        let before = STEP.get();
        if matches!(before, Step::Closing { .. }) && !CLOSED.replace(true) {
            // Our windows go on the message loop; the next tick sees whether they are gone.
            crate::desktop::close();
            crate::tray::close();
            crate::appbar::forget_all();
            return;
        }
        let (after, order) = tick(before, now(), &seen(before));
        // A stay renews itself every tick; log only when the kind of step changes.
        if std::mem::discriminant(&after) != std::mem::discriminant(&before) {
            log(&format!("visit: {before:?} -> {after:?} after {} ms", now() - BEGAN.get()));
            if matches!(after, Step::Staying { .. }) {
                let tracked = TRACKED.with_borrow(Clone::clone);
                log(&format!("visit: Explorer stays while {} Store app windows are open, an app it showed runs ({tracked:?}) or it shows a folder or copy window", app_pids().len()));
            } else if matches!(before, Step::Staying { .. }) {
                log("visit: no Store app windows, folder or copy windows are open and no app it showed still runs");
            }
        }
        STEP.set(after);
        if after == Step::Idle {
            unsafe { KillTimer(null_mut(), TIMER.replace(0)) };
            TRACKED.take();
        }
        act(order);
    }

    /// When the Explorer was never recorded (it timed out before owning the shell), takes the
    /// owner of the tray or shell window, but only if that really is `explorer.exe`.
    fn find_explorer() {
        if EXPLORER.get() != 0 {
            return;
        }
        for window in [tray_window(), unsafe { GetShellWindow() }] {
            let pid = pid_of(window);
            if pid != 0 && image_name(pid).as_deref() == Some("explorer.exe") {
                EXPLORER.set(pid);
                return;
            }
        }
    }

    /// `IApplicationActivationManager::ActivateApplication` for `aumid`: the app's pid, or None
    /// (logged) on failure.
    unsafe fn activate(aumid: &str) -> Option<u32> {
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, AO_NONE};
        // Already initialised differently on this thread is fine; only balance our own call.
        let initialised = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let id = wide(aumid);
        let activated = unsafe {
            CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER).and_then(|manager| manager.ActivateApplication(PCWSTR(id.as_ptr()), PCWSTR::null(), AO_NONE))
        };
        if initialised {
            unsafe { CoUninitialize() };
        }
        match activated {
            Ok(pid) => {
                log(&format!("visit: activated {aumid} (pid {pid})"));
                Some(pid)
            }
            Err(error) => {
                log(&format!("visit: could not activate {aumid} ({error}); using ShellExecute"));
                None
            }
        }
    }

    fn act(order: Order) {
        match order {
            Order::None => {}
            Order::StartExplorer => {
                HOSTS_BEFORE.set(pids_named(START_MENU_HOST));
                let windows = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from);
                match std::process::Command::new(windows.join("explorer.exe")).spawn() {
                    Ok(_) => log("visit: Explorer started"),
                    Err(error) => log(&format!("visit: could not start Explorer: {error}")),
                }
            }
            Order::Open => {
                if !start_menu_host_ready() {
                    log("visit: no new start menu host within 3 s; opening anyway");
                }
                FRAMES_BEFORE.set(frames().into_iter().map(|frame| frame as usize).collect());
                let target = wide(&TARGET.with_borrow(Clone::clone));
                // A plain Store app is activated directly; ShellExecute of it leaves it orphaned
                // and cloaked on some starts. Settings pages (and a failed activation) use ShellExecute.
                let activated = crate::shell_request::apps_folder_aumid(&TARGET.with_borrow(Clone::clone)).and_then(|aumid| unsafe { activate(aumid) });
                let result = if let Some(pid) = activated {
                    track(&[pid]);
                    33
                } else {
                    let result = unsafe { ShellExecuteW(null_mut(), null_mut(), target.as_ptr(), null_mut(), null_mut(), SW_SHOWNORMAL) } as usize;
                    log(&format!("visit: ShellExecute returned {result}"));
                    result
                };
                OPENED.set(if result > 32 { 1 } else { 2 });
                // The wait for a new frame runs from here, not from before a slow ShellExecute.
                if matches!(STEP.get(), Step::Opening { .. }) {
                    STEP.set(Step::Opening { since: now() });
                }
            }
            Order::Kill => {
                find_explorer();
                let pid = EXPLORER.get();
                log(&format!("visit: ending Explorer ({pid})"));
                if pid != 0 {
                    unsafe {
                        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
                        if process.is_null() {
                            log("visit: could not open Explorer to end it");
                        } else {
                            // Not exit code 1: Winlogon does not start a new shell after that.
                            TerminateProcess(process, 0xFFFF_FFFF);
                            CloseHandle(process);
                        }
                    }
                }
            }
            Order::Exit => {
                log("visit done; the new host (or Explorer, now the registered shell) takes over");
                std::process::exit(0);
            }
            Order::Reclaim => {
                log("visit: no new host came, or Explorer would not end; taking the shell back");
                crate::desktop::create();
                crate::tray::create();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_visit_opens_the_target_stays_while_apps_are_open_then_ends_explorer() {
        let s = begin(Step::Idle, 0).unwrap();
        let (s, o) = tick(s, 300, &Seen { ours_gone: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Starting { since: 300 }, Order::StartExplorer));
        let (s, o) = tick(s, 900, &Seen { explorer_shell: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Waiting { since: 900 }, Order::None));
        let (s, o) = tick(s, 1000, &Seen { ready: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Opening { since: 1000 }, Order::Open));
        assert_eq!(tick(s, 1100, &Seen { launched: true, ..Seen::default() }), (s, Order::None));
        let (s, o) = tick(s, 1500, &Seen { launched: true, app_up: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Staying { since: 1500 }, Order::None));
        let (s, o) = tick(s, 1600, &Seen { app_windows: 1, ..Seen::default() });
        assert_eq!((s, o), (Step::Staying { since: 1600 }, Order::None));
        let (s, o) = tick(s, 2599, &Seen::default());
        assert_eq!((s, o), (Step::Staying { since: 1600 }, Order::None));
        let (s, o) = tick(s, 2600, &Seen::default());
        assert_eq!((s, o), (Step::Ending { since: 2600 }, Order::Kill));
        let (s, o) = tick(s, 2700, &Seen { explorer_gone: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Handing { since: 2700 }, Order::None));
        assert_eq!(tick(s, 2800, &Seen { other_host: true, ..Seen::default() }), (Step::Idle, Order::Exit));
    }

    #[test]
    fn the_wait_for_the_start_menu_host_is_capped() {
        let s = Step::Waiting { since: 1_000 };
        assert_eq!(tick(s, 3_999, &Seen::default()), (s, Order::None));
        assert_eq!(tick(s, 4_000, &Seen::default()), (Step::Opening { since: 4_000 }, Order::Open));
    }

    #[test]
    fn an_app_that_opens_no_new_frame_is_given_up_on_after_a_short_wait() {
        let s = Step::Opening { since: 0 };
        assert_eq!(tick(s, 1_500, &Seen::default()), (s, Order::None));
        assert_eq!(tick(s, 1_499, &Seen { launched: true, ..Seen::default() }), (s, Order::None));
        assert_eq!(tick(s, 1_500, &Seen { launched: true, ..Seen::default() }), (Step::Staying { since: 1_500 }, Order::None));
    }

    #[test]
    fn a_failed_shell_execute_ends_the_visit_after_a_second_with_no_apps() {
        let (s, o) = tick(Step::Opening { since: 0 }, 100, &Seen { refused: true, ..Seen::default() });
        assert_eq!((s, o), (Step::Staying { since: 100 }, Order::None));
        assert_eq!(tick(s, 1_099, &Seen::default()), (s, Order::None));
        assert_eq!(tick(s, 1_100, &Seen::default()), (Step::Ending { since: 1_100 }, Order::Kill));
    }

    #[test]
    fn a_stuck_explorer_is_ended_and_the_shell_taken_back() {
        assert_eq!(tick(Step::Starting { since: 0 }, 10_000, &Seen::default()), (Step::Ending { since: 10_000 }, Order::Kill));
        assert_eq!(tick(Step::Opening { since: 0 }, 15_000, &Seen::default()), (Step::Staying { since: 15_000 }, Order::None));
        assert_eq!(tick(Step::Handing { since: 0 }, 5_000, &Seen::default()), (Step::Idle, Order::Reclaim));
    }

    #[test]
    fn a_visit_whose_explorer_will_not_die_still_takes_the_shell_back() {
        let s = Step::Ending { since: 5_000 };
        assert_eq!(tick(s, 9_999, &Seen::default()), (s, Order::None));
        assert_eq!(tick(s, 10_000, &Seen::default()), (Step::Idle, Order::Reclaim));
    }

    #[test]
    fn explorer_dying_during_a_stay_goes_to_handing() {
        let s = Step::Staying { since: 0 };
        assert_eq!(tick(s, 50, &Seen { explorer_gone: true, app_windows: 2, ..Seen::default() }), (Step::Handing { since: 50 }, Order::None));
    }

    #[test]
    fn a_stay_holds_while_an_app_it_showed_still_runs_with_no_window_listed() {
        let s = Step::Staying { since: 0 };
        assert_eq!(tick(s, 250_000, &Seen { tracked_alive: true, ..Seen::default() }), (Step::Staying { since: 250_000 }, Order::None));
    }

    #[test]
    fn a_stay_holds_while_the_visiting_explorer_shows_a_folder_or_a_copy() {
        let s = Step::Staying { since: 0 };
        let open = Seen { explorer_windows: true, ..Seen::default() };
        assert_eq!(tick(s, 250_000, &open), (Step::Staying { since: 250_000 }, Order::None));
        assert_eq!(tick(s, 50, &Seen { explorer_gone: true, ..open }), (Step::Handing { since: 50 }, Order::None));
    }

    #[test]
    fn a_stay_ends_a_second_after_no_window_and_no_app_it_showed_is_left() {
        let s = Step::Staying { since: 0 };
        assert_eq!(tick(s, 999, &Seen::default()), (s, Order::None));
        assert_eq!(tick(s, 1_000, &Seen::default()), (Step::Ending { since: 1_000 }, Order::Kill));
    }

    #[test]
    fn only_store_app_processes_are_tracked() {
        assert!(trackable(4_000, Some("calculatorapp.exe"), 1_000));
        assert!(!trackable(1_000, Some("calculatorapp.exe"), 1_000), "the visiting Explorer");
        assert!(!trackable(0, Some("calculatorapp.exe"), 1_000));
        assert!(!trackable(4_000, None, 1_000), "a process we cannot look at");
        for part in ["explorer.exe", "applicationframehost.exe", "startmenuexperiencehost.exe", "omarchyshell.exe"] {
            assert!(!trackable(4_000, Some(part), 1_000), "{part}");
        }
    }

    #[test]
    fn an_explorer_that_windows_started_as_the_shell_is_a_handover_too() {
        // Shell mode was turned off mid-session: Winlogon now starts Explorer, not a new host.
        let s = Step::Handing { since: 0 };
        assert_eq!(tick(s, 100, &Seen { explorer_tray: true, ..Seen::default() }), (Step::Idle, Order::Exit));
        assert_eq!(tick(s, 6_000, &Seen { explorer_tray: true, ..Seen::default() }), (Step::Idle, Order::Exit), "never Reclaim beside it");
    }

    #[test]
    fn a_second_request_during_a_visit_is_refused() {
        assert!(begin(Step::Opening { since: 0 }, 5).is_none());
        assert_eq!(begin(Step::Idle, 5), Some(Step::Closing { since: 5 }));
    }
}
