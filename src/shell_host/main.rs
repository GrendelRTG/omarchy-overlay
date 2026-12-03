//! OmarchyShell: an experimental Windows shell host for the explorer-free probes.
//! Set as a user's Winlogon shell, it starts OmarchyOverlay.exe from its own folder and
//! starts Explorer instead if the overlay cannot stay up.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod appbar;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, test))]
mod explorer_visit;
#[cfg(windows)]
mod log;
#[cfg(any(windows, test))]
mod startup;
#[cfg(any(windows, test))]
mod supervisor;
#[cfg(windows)]
mod tray;
#[cfg(any(windows, test))]
#[path = "../tray_list.rs"]
mod tray_list;
#[cfg(any(windows, test))]
mod tray_message;
#[cfg(any(windows, test))]
#[path = "../shell_request.rs"]
mod shell_request;
#[cfg(any(windows, test))]
#[path = "../shell_wallpaper.rs"]
mod shell_wallpaper;
#[cfg(any(windows, test))]
mod wallpaper;
#[cfg(any(windows, test))]
mod work_area;

#[cfg(windows)]
fn main() {
    host::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("OmarchyShell runs on Windows. Use cargo test here to check its logic.");
}

#[cfg(windows)]
mod host {
    use crate::log::{log, now};
    use crate::supervisor::{after_exit, exit_kind, wait_for_copy, Action};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

    pub fn run() {
        // Like the overlay: without this, Windows scales the appbar and desktop maths, and
        // above 100% the bar's reserved strip covers only part of the screen.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().is_some_and(|first| first == "--click") {
            crate::tray::click(&args[1..]);
            return;
        }
        log("OmarchyShell started");
        let overlay = std::env::current_exe().map(|exe| exe.with_file_name("OmarchyOverlay.exe"));
        match overlay {
            Ok(overlay) if overlay.exists() => {
                // Explorer's order: the desktop, then the tray, both before the overlay adds its icon.
                crate::desktop::create();
                crate::tray::create();
                // After the tray exists, so startup apps can add their icons.
                std::thread::spawn(crate::startup::run);
                std::thread::spawn(move || supervise(overlay));
            }
            other => {
                log(&format!("no overlay to start ({other:?}); starting Explorer"));
                start_explorer();
                return;
            }
        }
        // The tray (and later probes' windows) live on this thread.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    /// The overlay's main window class: `MAIN_CLASS` in src/windows.rs.
    const OVERLAY_CLASS: &str = "OmarchyOverlay.Main";

    fn supervise(overlay: PathBuf) {
        let mut failures = Vec::new();
        // A host Windows restarted finds the overlay the old host started still running.
        let mut adopted = running_overlay(Duration::ZERO);
        loop {
            let code = match adopted.take() {
                Some(process) => {
                    log("waiting on the overlay that is already running");
                    wait(process)
                }
                None => {
                    log("starting overlay");
                    // Tells the overlay it is the shell, so it adds the keys Explorer used to handle.
                    match Command::new(&overlay).env("OMARCHY_OVERLAY_SHELL", "1").spawn() {
                        Ok(mut child) => child.wait().ok().and_then(|status| status.code()),
                        Err(error) => {
                            log(&format!("could not start overlay: {error}"));
                            None
                        }
                    }
                }
            };
            let other = running_overlay(wait_for_copy(code));
            let exit = exit_kind(code, other.is_some());
            let action = after_exit(exit, crate::tray::ENDING.load(Ordering::Relaxed), &mut failures, now());
            log(&format!("overlay exited with {code:?} ({exit:?}): {action:?}"));
            match action {
                Action::StartOverlay => {}
                Action::Adopt => {
                    adopted = other;
                    continue;
                }
                Action::Stop => {}
                Action::StartExplorer => {
                    crate::desktop::close();
                    crate::tray::close();
                    start_explorer();
                }
            }
            if let Some(process) = other {
                unsafe { CloseHandle(process) };
            }
            if action != Action::StartOverlay {
                return;
            }
        }
    }

    /// The running overlay's process, looking for its window for up to `wait`.
    fn running_overlay(wait: Duration) -> Option<HANDLE> {
        let class: Vec<u16> = OVERLAY_CLASS.encode_utf16().chain([0]).collect();
        let start = Instant::now();
        loop {
            let window = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
            if !window.is_null() {
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(window, &mut pid) };
                let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if !process.is_null() {
                    return Some(process);
                }
            }
            if start.elapsed() >= wait {
                return None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Waits for a process the host did not start and returns its exit code.
    fn wait(process: HANDLE) -> Option<i32> {
        let mut code = 0u32;
        let read = unsafe {
            WaitForSingleObject(process, INFINITE);
            let read = GetExitCodeProcess(process, &mut code) != 0;
            CloseHandle(process);
            read
        };
        read.then_some(code as i32)
    }

    fn start_explorer() {
        let windows = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        if let Err(error) = Command::new(windows.join("explorer.exe")).spawn() {
            log(&format!("could not start Explorer: {error}"));
        }
    }
}
