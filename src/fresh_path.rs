//! Keeps PATH current for the programs Omarchy Overlay starts. A process keeps the PATH it
//! was started with, and so does everything it starts: a tool installed since then (winget
//! adds each one's folder to PATH) would not be found. Explorer refreshes its own copy.

/// `current` with the folders of `registry` it lacks added at the end; None when it has
/// them all. Nothing is removed or moved, so a PATH set up for this process stays.
fn with_missing(current: &str, registry: &[String]) -> Option<String> {
    let key = |folder: &str| folder.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase();
    let mut known: std::collections::HashSet<String> = current.split(';').map(key).collect();
    let mut next = current.trim_end_matches(';').to_string();
    let mut added = false;
    for folder in registry.iter().flat_map(|path| path.split(';')) {
        let name = key(folder);
        if name.is_empty() || !known.insert(name) {
            continue;
        }
        if !next.is_empty() {
            next.push(';');
        }
        next.push_str(folder.trim());
        added = true;
    }
    added.then_some(next)
}

/// Adds the folders that the PC's and the user's PATH settings gained since this process started.
#[cfg(windows)]
pub fn refresh() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let saved: Vec<String> = [
        (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        (HKEY_CURRENT_USER, "Environment"),
    ]
    .into_iter()
    .filter_map(|(root, key)| unsafe { saved_path(root, key) })
    .collect();
    // A PATH that is not valid Unicode is left alone rather than rewritten.
    let Ok(current) = std::env::var("PATH") else { return };
    if let Some(next) = with_missing(&current, &saved) {
        std::env::set_var("PATH", next);
    }
}

/// The Path value of an environment key, with its %VARIABLES% expanded.
#[cfg(windows)]
unsafe fn saved_path(root: windows_sys::Win32::System::Registry::HKEY, key: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // The longest value an environment variable can have. RRF_RT_REG_SZ also takes an
    // expandable value, and expands it.
    let mut text = vec![0u16; 32_768];
    let mut bytes = (text.len() * 2) as u32;
    let status = RegGetValueW(
        root,
        wide(key).as_ptr(),
        wide("Path").as_ptr(),
        RRF_RT_REG_SZ,
        std::ptr::null_mut(),
        text.as_mut_ptr().cast(),
        &mut bytes,
    );
    let end = text.iter().position(|&c| c == 0)?;
    (status == 0).then(|| String::from_utf16_lossy(&text[..end]))
}

#[cfg(test)]
mod tests {
    use super::with_missing;

    #[test]
    fn adds_only_new_folders_at_the_end() {
        let saved = [r"C:\Windows;C:\Windows\System32\".to_string(), r"c:\tools;C:\eza; C:\bat ;;C:\eza".to_string()];
        assert_eq!(
            with_missing(r"C:\mine;C:\windows\system32;C:\Windows;C:\Tools\;", &saved).as_deref(),
            Some(r"C:\mine;C:\windows\system32;C:\Windows;C:\Tools\;C:\eza;C:\bat")
        );
    }

    #[test]
    fn a_current_path_is_left_as_it_is() {
        assert_eq!(with_missing(r"C:\Windows;C:\Tools", &[r"C:\TOOLS\;C:\Windows".into()]), None);
        assert_eq!(with_missing(r"C:\Windows", &[]), None);
        assert_eq!(with_missing("", &[r"C:\Windows".into()]).as_deref(), Some(r"C:\Windows"));
    }
}
