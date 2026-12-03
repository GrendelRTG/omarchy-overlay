//! Startup apps (probe P1): what Explorer starts at sign-in, which a shell that replaces it
//! must start instead. The `Run` and `RunOnce` registry keys and the Startup folders, minus
//! what the user turned off in Task Manager's Startup tab (`Explorer\StartupApproved`).

use std::path::PathBuf;

/// What to start, in Explorer's order: `RunOnce`, then `Run`, then the Startup folders.
/// `run` and `run_once` are registry values (name, command); `disabled` holds the value names
/// and folder file names turned off in the Startup tab.
pub fn startup_entries(run: &[(String, String)], run_once: &[(String, String)], folder: &[PathBuf], disabled: &[String]) -> Vec<String> {
    let on = |name: &str| !disabled.iter().any(|off| off.eq_ignore_ascii_case(name));
    // Split on both separators by hand: these are Windows paths, and the tests run on Linux too.
    let file_name = |path: &PathBuf| path.to_string_lossy().rsplit(['\\', '/']).next().unwrap_or_default().to_string();
    run_once
        .iter()
        .map(|(_, command)| command.clone())
        .chain(run.iter().filter(|(name, _)| on(name)).map(|(_, command)| command.clone()))
        .chain(folder.iter().filter(|path| on(&file_name(path))).map(|path| path.to_string_lossy().into_owned()))
        .collect()
}

/// A RunOnce value whose name starts with `!` (alone or mixed with `*`) is deleted only once
/// its program has started, so a failed start is tried again at the next sign-in.
pub fn keep_until_started(name: &str) -> bool {
    name.chars().take_while(|c| matches!(c, '!' | '*')).any(|c| c == '!')
}

/// Reads the startup lists and starts everything on them, as Explorer does at sign-in.
#[cfg(windows)]
pub fn run() {
    use crate::log::log;
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
    const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    // A host Windows restarted mid-session (or one started after Explorer) must not start them again.
    if registry::exists(&session_marker("StartupHasBeenRun")) {
        log("startup: already run in this session");
        return;
    }
    // Shortcuts (.lnk) are opened through the shell, which wants COM on this thread.
    unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };

    let run_once = registry::strings(HKEY_CURRENT_USER, RUN_ONCE);
    // Windows deletes a RunOnce value before running it, so a failing command is not retried
    // at every sign-in; a `!` name waits until its program has started.
    for (name, _) in run_once.iter().filter(|(name, _)| !keep_until_started(name)) {
        registry::delete(HKEY_CURRENT_USER, RUN_ONCE, name);
    }
    let machine_once = registry::strings(HKEY_LOCAL_MACHINE, RUN_ONCE);
    if !machine_once.is_empty() {
        // Explorer runs these only for administrators; a standard user could not delete them afterwards.
        log(&format!("startup: left {} machine-wide RunOnce entries for an administrator", machine_once.len()));
    }
    let mut run = registry::strings(HKEY_LOCAL_MACHINE, RUN);
    run.extend(registry::strings(HKEY_LOCAL_MACHINE, RUN_32));
    run.extend(registry::strings(HKEY_CURRENT_USER, RUN));

    let folders = [("ProgramData", r"Microsoft\Windows\Start Menu\Programs\StartUp"), ("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Startup")];
    let folder: Vec<PathBuf> = folders
        .iter()
        .filter_map(|(variable, below)| std::env::var_os(variable).map(|root| PathBuf::from(root).join(below)))
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter(|path| path.is_file() && !path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("desktop.ini")))
        .collect();

    // Task Manager's Startup tab: the first byte of each value is odd when the entry is turned off.
    let disabled: Vec<String> = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .flat_map(|root| ["Run", "Run32", "StartupFolder"].map(|list| registry::binaries(root, &format!(r"{APPROVED}\{list}"))))
        .flatten()
        .filter(|(_, data)| data.first().is_some_and(|byte| byte & 1 == 1))
        .map(|(name, _)| name)
        .collect();

    for (index, entry) in startup_entries(&run, &run_once, &folder, &disabled).iter().enumerate() {
        let started = start(entry);
        let result = if started { "started".to_string() } else { format!("failed: {}", std::io::Error::last_os_error()) };
        log(&format!("startup: {entry} -> {result}"));
        // RunOnce entries come first, in order (see run_once_runs_first).
        if let Some((name, _)) = run_once.get(index).filter(|(name, _)| started && keep_until_started(name)) {
            registry::delete(HKEY_CURRENT_USER, RUN_ONCE, name);
        }
    }
    log(&format!("startup: done ({} turned off in the Startup tab)", disabled.len()));
    mark_run();
}

/// Leaves the session markers Explorer leaves after its startup run, so an Explorer started
/// later in this session (the fallback) does not start everything a second time.
#[cfg(windows)]
fn mark_run() {
    for marker in ["StartupHasBeenRun", "RunStuffHasBeenRun"] {
        registry::create_volatile(&session_marker(marker));
    }
}

/// Explorer's per-session marker key under HKCU, as `mark_run` writes it.
#[cfg(windows)]
fn session_marker(marker: &str) -> String {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    let mut session = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo\{session}\{marker}")
}

/// A file (a Startup-folder shortcut) is opened like a double-click; anything else is a command line.
#[cfg(windows)]
fn start(entry: &str) -> bool {
    use windows_sys::Win32::System::Threading::{CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let mut wide: Vec<u16> = entry.encode_utf16().chain([0]).collect();
    unsafe {
        if std::path::Path::new(entry).is_file() {
            let open: Vec<u16> = "open".encode_utf16().chain([0]).collect();
            // ShellExecute returns a value above 32 on success.
            return ShellExecuteW(std::ptr::null_mut(), open.as_ptr(), wide.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as isize > 32;
        }
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..std::mem::zeroed() };
        let mut process: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(std::ptr::null(), wide.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), std::ptr::null(), &startup, &mut process) != 0;
        if ok {
            windows_sys::Win32::Foundation::CloseHandle(process.hProcess);
            windows_sys::Win32::Foundation::CloseHandle(process.hThread);
        }
        ok
    }
}

#[cfg(windows)]
mod registry {
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows_sys::Win32::System::Registry::*;

    const MORE_DATA: u32 = 234;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Every value under `path` as (name, type, data); a missing key is an empty list.
    fn values(root: HKEY, path: &str) -> Vec<(String, u32, Vec<u8>)> {
        let mut found = Vec::new();
        unsafe {
            let mut key = std::ptr::null_mut();
            if RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ, &mut key) != 0 {
                return found;
            }
            for index in 0.. {
                let (mut name, mut data) = (vec![0u16; 512], vec![0u8; 32 * 1024]);
                let (mut name_len, mut data_len, mut kind) = (name.len() as u32, data.len() as u32, 0);
                match RegEnumValueW(key, index, name.as_mut_ptr(), &mut name_len, std::ptr::null(), &mut kind, data.as_mut_ptr(), &mut data_len) {
                    0 => {
                        data.truncate(data_len as usize);
                        found.push((String::from_utf16_lossy(&name[..name_len as usize]), kind, data));
                    }
                    MORE_DATA => continue, // too long for a startup entry; skip it
                    _ => break,
                }
            }
            RegCloseKey(key);
        }
        found
    }

    /// String values, with `%VARIABLES%` expanded in `REG_EXPAND_SZ` ones.
    pub fn strings(root: HKEY, path: &str) -> Vec<(String, String)> {
        values(root, path)
            .into_iter()
            .filter(|(_, kind, _)| *kind == REG_SZ || *kind == REG_EXPAND_SZ)
            .map(|(name, kind, data)| {
                let units: Vec<u16> = data.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).take_while(|&unit| unit != 0).collect();
                let text = String::from_utf16_lossy(&units);
                (name, if kind == REG_EXPAND_SZ { expand(&text) } else { text })
            })
            .collect()
    }

    pub fn binaries(root: HKEY, path: &str) -> Vec<(String, Vec<u8>)> {
        values(root, path).into_iter().filter(|(_, kind, _)| *kind == REG_BINARY).map(|(name, _, data)| (name, data)).collect()
    }

    pub fn delete(root: HKEY, path: &str, name: &str) {
        unsafe {
            let mut key = std::ptr::null_mut();
            if RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_SET_VALUE, &mut key) == 0 {
                RegDeleteValueW(key, wide(name).as_ptr());
                RegCloseKey(key);
            }
        }
    }

    pub fn exists(path: &str) -> bool {
        unsafe {
            let mut key = std::ptr::null_mut();
            let found = RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, KEY_READ, &mut key) == 0;
            if found {
                RegCloseKey(key);
            }
            found
        }
    }

    /// An empty key under HKCU that Windows forgets at sign-out, as Explorer's own markers are.
    pub fn create_volatile(path: &str) {
        unsafe {
            let mut key = std::ptr::null_mut();
            if RegCreateKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, std::ptr::null(), REG_OPTION_VOLATILE, KEY_WRITE, std::ptr::null(), &mut key, std::ptr::null_mut()) == 0 {
                RegCloseKey(key);
            }
        }
    }

    fn expand(text: &str) -> String {
        let source = wide(text);
        let mut out = vec![0u16; 32 * 1024];
        let length = unsafe { ExpandEnvironmentStringsW(source.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
        if length == 0 || length > out.len() {
            return text.to_string();
        }
        String::from_utf16_lossy(&out[..length - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(name: &str, command: &str) -> (String, String) {
        (name.to_string(), command.to_string())
    }

    #[test]
    fn run_once_runs_first() {
        let entries = startup_entries(&[value("Chat", "chat.exe")], &[value("Setup", "setup.exe /finish")], &[PathBuf::from(r"C:\Startup\notes.lnk")], &[]);
        assert_eq!(entries, ["setup.exe /finish", "chat.exe", r"C:\Startup\notes.lnk"]);
    }

    #[test]
    fn disabled_entries_are_skipped() {
        let run = [value("Chat", "chat.exe"), value("Sync", "sync.exe")];
        let folder = [PathBuf::from(r"C:\Startup\notes.lnk"), PathBuf::from(r"C:\Startup\clock.lnk")];
        let entries = startup_entries(&run, &[], &folder, &["Chat".to_string(), "notes.lnk".to_string()]);
        assert_eq!(entries, ["sync.exe", r"C:\Startup\clock.lnk"]);
    }

    #[test]
    fn a_bang_on_the_value_name_keeps_it_until_it_starts() {
        assert!(keep_until_started("!Setup"));
        assert!(keep_until_started("*!Setup"));
        assert!(keep_until_started("!*Setup"));
        assert!(!keep_until_started("*Setup"));
        assert!(!keep_until_started("Setup"));
        assert!(!keep_until_started("Set!up"));
    }
}
