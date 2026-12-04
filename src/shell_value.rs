//! The per-user Winlogon `Shell` value: what Windows starts at sign-in in place of Explorer.
//! Only HKCU is ever touched, and only a value naming OmarchyShell.exe is ever replaced or removed.
use std::path::Path;

#[derive(Debug, PartialEq)]
pub enum ShellValue {
    Explorer,
    Ours,
    Other(String),
}

/// Where an unquoted program's `.exe` starts: the first one followed by the end of the text or
/// whitespace, so `OmarchyShell.exe.config\\x.exe` is not cut at its first `.exe`.
fn exe_end(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    lower.match_indices(".exe").map(|(at, _)| at).find(|at| text[at + 4..].chars().next().is_none_or(char::is_whitespace))
}

/// The program token of `text`, or the verdict when it is settled before looking at a file name.
fn program_of(text: &str) -> Result<&str, ShellValue> {
    match text.strip_prefix('"') {
        Some(rest) => Ok(rest.split('"').next().unwrap_or("")),
        None => match exe_end(text) {
            // A space before .exe is part of the program only in a full path (`C:\Program Files\...`);
            // otherwise it separates the program from its arguments (`notepad C:\x\OmarchyShell.exe`).
            Some(at) if text[..at].contains(char::is_whitespace) && !text.starts_with(['\\', '/']) && text.as_bytes().get(1) != Some(&b':') => {
                Err(ShellValue::Other(text.to_string()))
            }
            Some(at) => Ok(&text[..at + 4]),
            None if text.is_empty() || text.eq_ignore_ascii_case("explorer") => Err(ShellValue::Explorer),
            None => Err(ShellValue::Other(text.to_string())),
        },
    }
}

/// Judges the program (the first token), not its arguments; the token's file name is split
/// on `\` and `/` by hand so the tests run on Linux.
pub fn classify(value: Option<&str>) -> ShellValue {
    let text = value.unwrap_or("").trim();
    // Windows reads a comma as a list of programs: never ours to replace or delete.
    if text.contains(',') {
        return ShellValue::Other(text.to_string());
    }
    let program = match program_of(text) {
        Ok(program) => program,
        Err(verdict) => return verdict,
    };
    match file_name(program).to_ascii_lowercase().as_str() {
        "" | "explorer.exe" => ShellValue::Explorer,
        "omarchyshell.exe" => ShellValue::Ours,
        _ => ShellValue::Other(text.to_string()),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or("")
}

/// The program path of a value `classify` judges `Ours`, without quotes.
pub fn host_program(value: Option<&str>) -> Option<String> {
    if classify(value) != ShellValue::Ours {
        return None;
    }
    program_of(value?.trim()).ok().map(str::to_string)
}

/// Whether this session's shell is OmarchyShell: the value names it, the file exists, and a host
/// serves this session (`host_active`, which holds through an Explorer visit) or Explorer does not
/// own the shell window (no window yet is fine: at sign-in the host has not made it).
pub fn session_is_ours(value: &ShellValue, host_exists: bool, host_active: bool, shell_owner: Option<&str>) -> bool {
    *value == ShellValue::Ours
        && host_exists
        && (host_active || !shell_owner.is_some_and(|owner| file_name(owner).eq_ignore_ascii_case("explorer.exe")))
}

/// Whether `image` (a process image path) is the shell host.
pub fn is_host_image(image: &str) -> bool {
    file_name(image).eq_ignore_ascii_case("OmarchyShell.exe")
}

/// The image path of the process that owns `window`; None when there is no window or any step fails.
#[cfg(windows)]
pub fn window_image(window: windows_sys::Win32::Foundation::HWND) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let mut pid = 0;
        if window.is_null() || GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) != 0;
        CloseHandle(process);
        ok.then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

/// The image path of the process that owns the shell window.
#[cfg(windows)]
fn shell_owner() -> Option<String> {
    window_image(unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetShellWindow() })
}

#[cfg(windows)]
pub fn session_shell_is_ours() -> bool {
    let value = read().unwrap_or(None);
    let Some(program) = host_program(value.as_deref()) else {
        return false;
    };
    session_is_ours(&ShellValue::Ours, Path::new(&program).exists(), host_active(), shell_owner().as_deref())
}

/// Whether a host in this session holds `HOST_ACTIVE` (it drops it when it hands the session to Explorer).
#[cfg(windows)]
fn host_active() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::OpenMutexW;
    let name: Vec<u16> = crate::shell_request::HOST_ACTIVE.encode_utf16().chain([0]).collect();
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            // Denied still means it exists.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        CloseHandle(handle);
        true
    }
}

/// Only a missing value means Explorer; a value that cannot be read never does.
#[cfg(windows)]
pub fn state() -> ShellValue {
    match read() {
        Ok(value) => classify(value.as_deref()),
        Err(error) => ShellValue::Other(format!("<unreadable: {error}>")),
    }
}

/// The value naming `host`; refused when `classify` would not read it back as ours, since
/// shell mode could then never be turned off from here.
pub fn value_for(host: &Path) -> Result<String, String> {
    let value = format!("\"{}\"", host.display());
    if classify(Some(&value)) != ShellValue::Ours {
        return Err(format!("Shell mode cannot start from {}: Windows reads a comma in the Shell value as a list of programs. Move the folder to a path without a comma.", host.display()));
    }
    Ok(value)
}

/// `None` means the value may be written.
pub fn enable_refusal(state: &ShellValue, host_exists: bool, elevated: bool) -> Option<String> {
    if !host_exists {
        return Some("OmarchyShell.exe is not next to OmarchyOverlay.exe, so shell mode cannot start. Reinstall or unzip the full release.".into());
    }
    if elevated {
        return Some("Omarchy Overlay is running as administrator, so it cannot set shell mode for your own account. The Admin edition always runs this way: run INSTALL.cmd --shell from its release folder, in a window that is not running as administrator.".into());
    }
    match state {
        ShellValue::Other(value) => Some(format!("Your Windows shell is set to {value}. Omarchy Overlay will not replace another program's shell setting.")),
        _ => None,
    }
}

/// What to say when turning shell mode off deleted nothing; `state` is the value read afterwards.
pub fn not_cleared(state: &ShellValue) -> String {
    match state {
        ShellValue::Explorer => "Shell mode was already off: the Windows shell setting does not name OmarchyShell.exe. Nothing was changed.".into(),
        ShellValue::Ours => "Shell mode is still on: Windows did not remove the shell setting. Try again, or run RECOVER.cmd from the install folder.".into(),
        ShellValue::Other(value) => format!("Shell mode was not turned off: your Windows shell is set to {value}, and Omarchy Overlay will not change another program's shell setting. Nothing was changed."),
    }
}

#[cfg(windows)]
mod registry {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    const KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }
    fn open() -> Result<Key, String> {
        let mut handle = std::ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(KEY).as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                std::ptr::null(),
                &mut handle,
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_SUCCESS {
            Ok(Key(handle))
        } else {
            Err(format!("Windows did not open the shell setting ({status})."))
        }
    }
    /// Ok(None) only when the value (or its key) does not exist.
    pub fn read() -> Result<Option<String>, String> {
        let mut handle = std::ptr::null_mut();
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(KEY).as_ptr(), 0, KEY_QUERY_VALUE, &mut handle) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("Windows did not open the shell setting ({status})."));
        }
        let key = Key(handle);
        let name = wide("Shell");
        let mut kind = 0;
        let mut size = 0u32;
        let status = unsafe { RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut size) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("Windows did not read the shell setting ({status})."));
        }
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return Err(format!("the Shell value has an unexpected type ({kind})"));
        }
        let mut buffer = vec![0u16; size as usize / 2 + 1];
        let mut size = (buffer.len() * 2) as u32;
        let status = unsafe { RegQueryValueExW(key.0, name.as_ptr(), std::ptr::null(), &mut kind, buffer.as_mut_ptr().cast(), &mut size) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("Windows did not read the shell setting ({status})."));
        }
        let n = (size as usize / 2).min(buffer.len());
        Ok(Some(String::from_utf16_lossy(&buffer[..n]).trim_end_matches('\0').to_string()))
    }
    pub fn set(value: &str) -> Result<(), String> {
        let key = open()?;
        let text = wide(value);
        let status = unsafe { RegSetValueExW(key.0, wide("Shell").as_ptr(), 0, REG_SZ, text.as_ptr().cast(), (text.len() * 2) as u32) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("Windows did not allow the shell setting change ({status})."))
        }
    }
    /// Ok(true) when a value was deleted.
    pub fn delete() -> Result<bool, String> {
        let key = open()?;
        match unsafe { RegDeleteValueW(key.0, wide("Shell").as_ptr()) } {
            ERROR_SUCCESS => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            status => Err(format!("Windows did not allow the shell setting change ({status}).")),
        }
    }
}

#[cfg(windows)]
pub fn read() -> Result<Option<String>, String> {
    registry::read()
}

#[cfg(windows)]
pub fn enable(host: &Path) -> Result<(), String> {
    let value = value_for(host)?;
    crate::windows::log(&format!("Shell mode: setting the Winlogon Shell value to {value}"));
    registry::set(&value)
}

/// Deletes the value only when it is ours; returns whether it did.
#[cfg(windows)]
pub fn clear() -> Result<bool, String> {
    if state() != ShellValue::Ours {
        return Ok(false);
    }
    let deleted = registry::delete()?;
    if deleted {
        crate::windows::log("Shell mode: deleted the Winlogon Shell value");
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_host_program_is_the_path_the_value_names() {
        assert_eq!(host_program(Some(r#""C:\P Q\OmarchyShell.exe""#)).as_deref(), Some(r"C:\P Q\OmarchyShell.exe"));
        assert_eq!(host_program(Some(r"C:\Program Files\Omarchy Overlay\OmarchyShell.exe")).as_deref(), Some(r"C:\Program Files\Omarchy Overlay\OmarchyShell.exe"));
        assert_eq!(host_program(Some(r#""C:\x\OmarchyShell.exe" --flag"#)).as_deref(), Some(r"C:\x\OmarchyShell.exe"));
        assert_eq!(host_program(Some("explorer.exe")), None);
        assert_eq!(host_program(Some(r"notepad C:\x\OmarchyShell.exe")), None);
        assert_eq!(host_program(None), None);
    }

    #[test]
    fn an_exe_inside_a_longer_name_does_not_end_the_program() {
        let tricky = r"C:\Tools\OmarchyShell.exe.config\CustomShell.exe";
        assert_eq!(classify(Some(tricky)), ShellValue::Other(tricky.into()));
        assert_eq!(classify(Some(r"C:\x\OmarchyShell.exe -flag")), ShellValue::Ours);
        assert_eq!(classify(Some(r"C:\x\OmarchyShell.exe")), ShellValue::Ours);
    }

    #[test]
    fn only_the_hosts_own_image_is_the_host() {
        assert!(is_host_image(r"C:\Program Files\Omarchy Overlay\OmarchyShell.exe"));
        assert!(is_host_image("c:/x/omarchyshell.EXE"));
        assert!(!is_host_image(r"C:\Windows\explorer.exe"));
        assert!(!is_host_image(r"C:\x\NotOmarchyShell.exe"));
    }

    #[test]
    fn an_overlay_the_host_adopts_is_in_shell_mode() {
        let ours = ShellValue::Ours;
        let explorer = Some(r"C:\Windows\Explorer.EXE");
        assert!(session_is_ours(&ours, true, false, None), "at sign-in the host has no shell window yet");
        assert!(session_is_ours(&ours, true, true, Some(r"C:\Program Files\OmarchyOverlay\OmarchyShell.exe")));
        assert!(!session_is_ours(&ours, true, false, explorer), "toggled on, not signed out yet: Explorer is the shell, no host runs");
        assert!(session_is_ours(&ours, true, true, explorer), "an Explorer visit: the host still serves the session");
        assert!(!session_is_ours(&ours, false, true, None), "Windows falls back to Explorer when the host is missing");
        assert!(!session_is_ours(&ShellValue::Explorer, true, true, None));
        assert!(!session_is_ours(&ShellValue::Other("cmd.exe".into()), true, true, None));
    }


    #[test]
    fn the_value_is_read_as_explorer_ours_or_other() {
        assert_eq!(classify(None), ShellValue::Explorer);
        assert_eq!(classify(Some("")), ShellValue::Explorer);
        assert_eq!(classify(Some("explorer.exe")), ShellValue::Explorer);
        assert_eq!(classify(Some(r"C:\Windows\Explorer.EXE")), ShellValue::Explorer);
        assert_eq!(classify(Some(r#""C:\Program Files\Omarchy Overlay\OmarchyShell.exe""#)), ShellValue::Ours);
        assert_eq!(classify(Some(r"C:\Users\a\Tools\omarchyshell.exe")), ShellValue::Ours);
        assert_eq!(classify(Some("cmd.exe")), ShellValue::Other("cmd.exe".into()));
    }

    #[test]
    fn only_the_program_is_judged_not_its_arguments() {
        let other = |v: &str| ShellValue::Other(v.into());
        assert_eq!(classify(Some(r"notepad.exe C:\x\OmarchyShell.exe")), other(r"notepad.exe C:\x\OmarchyShell.exe"));
        assert_eq!(classify(Some(r"cmd.exe /c C:\x\explorer.exe")), other(r"cmd.exe /c C:\x\explorer.exe"));
        assert_eq!(classify(Some(r#""C:\x\OmarchyShell.exe" --flag"#)), ShellValue::Ours);
        assert_eq!(classify(Some(r"C:\Program Files\Omarchy Overlay\OmarchyShell.exe")), ShellValue::Ours);
        assert_eq!(classify(Some("  explorer.exe \r\n")), ShellValue::Explorer);
        assert_eq!(classify(Some("explorer")), ShellValue::Explorer);
    }

    #[test]
    fn a_value_without_exe_is_explorer_only_when_it_is_exactly_explorer() {
        let other = |v: &str| ShellValue::Other(v.into());
        assert_eq!(classify(Some(r"cmd /c C:\x\explorer.exe")), other(r"cmd /c C:\x\explorer.exe"));
        assert_eq!(classify(Some(r"notepad C:\x\OmarchyShell.exe")), other(r"notepad C:\x\OmarchyShell.exe"));
        assert_eq!(classify(Some("EXPLORER")), ShellValue::Explorer);
    }

    #[test]
    fn a_value_with_a_comma_lists_more_than_one_program_and_is_never_ours_to_change() {
        let other = |v: &str| ShellValue::Other(v.into());
        assert_eq!(classify(Some("explorer.exe,other.exe")), other("explorer.exe,other.exe"));
        assert_eq!(classify(Some(r#""C:\x\OmarchyShell.exe",other.exe"#)), other(r#""C:\x\OmarchyShell.exe",other.exe"#));
        assert_eq!(classify(Some(r"C:\x\OmarchyShell.exe, other.exe")), other(r"C:\x\OmarchyShell.exe, other.exe"));
        assert_eq!(host_program(Some(r"C:\x\OmarchyShell.exe,other.exe")), None);
    }

    #[test]
    fn a_host_path_with_a_comma_is_not_written_since_it_would_not_read_back_as_ours() {
        assert_eq!(value_for(Path::new(r"C:\P Q\OmarchyShell.exe")), Ok(r#""C:\P Q\OmarchyShell.exe""#.to_string()));
        assert!(value_for(Path::new(r"C:\Tools, old\OmarchyShell.exe")).unwrap_err().contains("comma"));
    }

    #[test]
    fn turning_off_that_changed_nothing_says_so_and_why() {
        assert!(not_cleared(&ShellValue::Explorer).contains("already off"));
        let other = not_cleared(&ShellValue::Other("cmd.exe".into()));
        assert!(other.contains("cmd.exe") && other.contains("Nothing was changed"), "{other}");
        assert!(not_cleared(&ShellValue::Ours).contains("still on"));
    }

    #[test]
    fn turning_on_is_refused_when_unsafe() {
        assert_eq!(enable_refusal(&ShellValue::Explorer, true, false), None);
        assert_eq!(enable_refusal(&ShellValue::Ours, true, false), None, "turning on again re-writes the path");
        assert!(enable_refusal(&ShellValue::Explorer, false, false).unwrap().contains("OmarchyShell.exe"));
        let elevated = enable_refusal(&ShellValue::Explorer, true, true).unwrap();
        assert!(elevated.contains("administrator") && elevated.contains("INSTALL.cmd --shell"), "the Admin edition's only way on: {elevated}");
        assert!(enable_refusal(&ShellValue::Other("cmd.exe".into()), true, false).unwrap().contains("cmd.exe"));
    }

}
