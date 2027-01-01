//! Explicit, reversible user-level wallpaper and Terminal fragment integration.
use super::*;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    before: Option<String>,
    acceptable: Vec<String>,
}
/// Each monitor's picture from before Omarchy Overlay first changed one monitor alone.
const MONITORS: &str = "wallpaper-monitors-restore.json";
type Originals = std::collections::BTreeMap<String, String>;
pub(super) fn wallpaper_pending(directory: &Path) -> bool {
    directory.join("wallpaper-restore.json").exists() || directory.join(MONITORS).exists()
}
/// Sets the picture on one monitor (counted left to right from 0), leaving the others.
pub(super) unsafe fn apply_monitor_wallpaper(
    directory: &Path,
    index: usize,
    path: &Path,
) -> Result<(), String> {
    if !path.is_file() {
        return Err("Choose an existing wallpaper image on this PC.".into());
    }
    let monitors = wallpaper_monitors()?;
    let (id, _) = monitors.get(index).ok_or("That monitor is not connected.")?;
    let record = directory.join(MONITORS);
    if !record.exists() {
        // After an all-monitors change the true original is the one that change saved.
        let all = directory.join("wallpaper-restore.json");
        let before = if all.exists() { read_journal(&all)?.before } else { None };
        let originals: Originals = monitors
            .iter()
            .map(|(id, now)| (id.clone(), before.clone().unwrap_or_else(|| keep_original(directory, now))))
            .collect();
        write_json_atomic(&record, &originals)?;
    }
    set_monitor_wallpaper(id, &path.to_string_lossy())
}
/// The host's data folder, which the shell host also reads (see `shell_wallpaper`).
fn shell_folder() -> PathBuf {
    data_directory().with_file_name("OmarchyShell")
}
/// Tells the shell host's desktop window to redraw; nothing happens when it is not running.
unsafe fn shell_wallpaper_changed() {
    let window = GetShellWindow();
    if !window.is_null() {
        PostMessageW(window, RegisterWindowMessageW(wide(crate::shell_wallpaper::CHANGED).as_ptr()), 0, 0);
    }
}
/// Each monitor's id and current picture, left to right and then top to bottom. Under
/// Explorer the id is Windows' monitor device path; in shell mode, with no Explorer to ask,
/// it is the monitor's device name (`\\.\DISPLAY1`), which is also what the host's map is keyed by.
pub(super) unsafe fn wallpaper_monitors() -> Result<Vec<(String, String)>, String> {
    if !crate::binds::shell_mode() {
        return native_status::wallpaper_monitors().map_err(|e| e.message());
    }
    let pictures = crate::shell_wallpaper::parse(&fs::read_to_string(shell_folder().join(crate::shell_wallpaper::FILE)).unwrap_or_default());
    let windows_picture = wallpaper().unwrap_or_default();
    let mut found = vec![];
    for display in settings::displays() {
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(display.monitor, &mut info) == 0 {
            continue;
        }
        let current = pictures.get(&display.device).cloned().unwrap_or_else(|| windows_picture.clone());
        found.push(((info.rcMonitor.left, info.rcMonitor.top), display.device, current));
    }
    found.sort();
    Ok(found.into_iter().map(|(_, id, current)| (id, current)).collect())
}
unsafe fn set_monitor_wallpaper(id: &str, path: &str) -> Result<(), String> {
    if !crate::binds::shell_mode() {
        return native_status::set_monitor_wallpaper(id, path).map_err(|e| e.message());
    }
    let folder = shell_folder();
    let file = folder.join(crate::shell_wallpaper::FILE);
    let mut pictures = crate::shell_wallpaper::parse(&fs::read_to_string(&file).unwrap_or_default());
    pictures.insert(id.to_string(), path.to_string());
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    write_json_atomic(&file, &pictures)?;
    shell_wallpaper_changed();
    Ok(())
}
unsafe fn restore_monitor_wallpapers(directory: &Path) -> Result<(), String> {
    let record = directory.join(MONITORS);
    let originals: Originals =
        serde_json::from_str(&profile::read_text(&record)?).map_err(|e| e.to_string())?;
    if originals.len() > 64 || originals.values().any(|p| p.len() > 32768) {
        return Err("Invalid wallpaper recovery record.".into());
    }
    if originals.values().all(|p| p.is_empty()) {
        set_wallpaper("")?;
    }
    for (id, path) in &originals {
        // shortcut: a monitor that had a plain colour beside pictures keeps the overlay's
        // picture; save and restore the colour too if that mix ever matters.
        if !path.is_empty() {
            // An unplugged monitor cannot be set; Windows keeps its old picture for it anyway.
            let _ = set_monitor_wallpaper(id, path);
        }
    }
    fs::remove_file(&record).map_err(|e| e.to_string())?;
    let all = directory.join("wallpaper-restore.json");
    if all.exists() {
        fs::remove_file(&all).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn terminal_path(directory: &Path) -> PathBuf {
    directory
        .parent()
        .unwrap_or(directory)
        .join("Microsoft/Windows Terminal/Fragments/OmarchyOverlay/appearance.json")
}
unsafe fn wallpaper() -> Result<String, String> {
    let mut buffer = vec![0u16; 32768];
    if SystemParametersInfoW(
        SPI_GETDESKWALLPAPER,
        buffer.len() as u32,
        buffer.as_mut_ptr().cast(),
        0,
    ) == 0
    {
        return Err("Windows could not read the current wallpaper.".into());
    }
    let n = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(String::from_utf16_lossy(&buffer[..n]))
}
unsafe fn set_wallpaper(path: &str) -> Result<(), String> {
    // In shell mode a theme's all-monitor picture must show everywhere, so drop the host's per-monitor map.
    let shell = crate::binds::shell_mode();
    if shell {
        let _ = fs::remove_file(shell_folder().join(crate::shell_wallpaper::FILE));
    }
    let mut path = wide(path);
    let set = SystemParametersInfoW(
        SPI_SETDESKWALLPAPER,
        0,
        path.as_mut_ptr().cast(),
        SPIF_SENDCHANGE,
    );
    if shell {
        shell_wallpaper_changed();
    }
    if set == 0 {
        return Err("Windows did not allow the wallpaper change.".into());
    }
    Ok(())
}
fn read_journal(path: &Path) -> Result<Journal, String> {
    let j: Journal = serde_json::from_str(&profile::read_text(path)?).map_err(|e| e.to_string())?;
    if j.acceptable.len() > 2
        || j.before.as_ref().is_some_and(|s| s.len() > 1024 * 1024)
        || j.acceptable.iter().any(|s| s.len() > 1024 * 1024)
    {
        return Err("Invalid appearance recovery record.".into());
    }
    Ok(j)
}
/// Windows often reports its own cache, %APPDATA%\Microsoft\Windows\Themes\
/// TranscodedWallpaper, as the wallpaper. Setting a new wallpaper overwrites that file,
/// so putting it back later would show the new picture, or black. A copy of it is kept
/// in the settings folder and recorded instead.
fn keep_original(directory: &Path, current: &str) -> String {
    let cached = Path::new(current)
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("TranscodedWallpaper"));
    if !cached {
        return current.to_string();
    }
    let copy = directory.join("wallpaper-original.jpg");
    match fs::copy(current, &copy) {
        Ok(_) => copy.to_string_lossy().into_owned(),
        Err(error) => {
            log(&format!("Could not keep a copy of the current wallpaper: {error}"));
            current.to_string()
        }
    }
}
pub(super) unsafe fn apply_wallpaper(directory: &Path, path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("Choose an existing wallpaper image on this PC.".into());
    }
    let current = wallpaper()?;
    let record = directory.join("wallpaper-restore.json");
    let old = if record.exists() {
        read_journal(&record)?
    } else {
        Journal {
            before: Some(keep_original(directory, &current)),
            acceptable: vec![],
        }
    };
    // A per-monitor change of the overlay's own also moves the value Windows reports here.
    if !old.acceptable.is_empty()
        && !directory.join(MONITORS).exists()
        && !old
            .acceptable
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&current))
    {
        return Err(
            "Wallpaper changed outside Omarchy Overlay. Restore or review the previous change first."
                .into(),
        );
    }
    let next = path.to_string_lossy().to_string();
    write_json_atomic(
        &record,
        &Journal {
            before: old.before,
            acceptable: vec![current, next.clone()],
        },
    )?;
    set_wallpaper(&next)
}
fn color(value: u32) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        value & 255,
        (value >> 8) & 255,
        (value >> 16) & 255
    )
}
/// Adds the themed Terminal profile. `font` is the Omarchy Overlay font; the profile
/// uses it only when it is installed in Windows, since Terminal cannot see fonts that
/// Omarchy Overlay loads for itself.
pub(super) fn apply_terminal(directory: &Path, theme_name: &str, font: &str) -> Result<(), String> {
    let path = terminal_path(directory);
    let record = directory.join("terminal-appearance-restore.json");
    let current = if path.exists() {
        Some(profile::read_text(&path)?)
    } else {
        None
    };
    let old = if record.exists() {
        read_journal(&record)?
    } else {
        Journal {
            before: current.clone(),
            acceptable: vec![],
        }
    };
    if !old.acceptable.is_empty()
        && current
            .as_ref()
            .is_some_and(|s| !old.acceptable.contains(s))
    {
        return Err("The Terminal fragment changed outside Omarchy Overlay; it was left intact.".into());
    }
    let palette = theme::palette(theme_name).ok_or("Unknown theme.")?;
    let colors = crate::theme_files::resolve(theme_name)
        .map(|t| t.colors)
        .unwrap_or_default();
    let mut fragment = crate::appearance_profiles::terminal_fragment(
        theme_name,
        &color(palette.background),
        &color(palette.text),
        &color(palette.accent),
        &colors,
        Some(crate::font_names::terminal_face(font)).filter(|face| unsafe { fonts::in_windows(face) }).as_deref(),
    );
    // PowerShell 7 when installed, so the profile gets the PowerShell setup page's prompt.
    if let Some(pwsh) = shell_effects::pwsh() {
        fragment["profiles"][0]["commandline"] = serde_json::json!(pwsh.to_string_lossy());
    }
    let next = serde_json::to_string_pretty(&fragment).map_err(|e| e.to_string())?;
    let mut acceptable = current.into_iter().collect::<Vec<_>>();
    acceptable.push(next);
    write_json_atomic(
        &record,
        &Journal {
            before: old.before,
            acceptable,
        },
    )?;
    fs::create_dir_all(
        path.parent()
            .ok_or("Terminal fragment folder is unavailable.")?,
    )
    .map_err(|e| e.to_string())?;
    write_json_atomic(&path, &fragment)
}
/// Puts back the wallpaper Windows had before Omarchy Overlay first changed it.
pub(super) unsafe fn restore_wallpaper(directory: &Path) -> Result<(), String> {
    if directory.join(MONITORS).exists() {
        return restore_monitor_wallpapers(directory);
    }
    let record = directory.join("wallpaper-restore.json");
    if !record.exists() {
        return Ok(());
    }
    let j = read_journal(&record)?;
    let current = wallpaper()?;
    let before = j
        .before
        .ok_or("Wallpaper recovery lacks an original value.")?;
    if current.eq_ignore_ascii_case(&before)
        || j.acceptable
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&current))
    {
        set_wallpaper(&before)?;
        fs::remove_file(&record).map_err(|e| e.to_string())
    } else {
        Err("Wallpaper was changed externally; recovery was preserved without replacing it.".into())
    }
}
/// The theme's backgrounds folder: the user's theme folder first, then the stock pictures a
/// release ships beside the exe as `themes\<id>\backgrounds`.
pub(super) fn backgrounds_dir(theme_name: &str) -> Option<PathBuf> {
    crate::theme_files::resolve(theme_name).and_then(|t| t.backgrounds).or_else(|| {
        let shipped = std::env::current_exe().ok()?.parent()?.join("themes").join(theme_name).join("backgrounds");
        shipped.is_dir().then_some(shipped)
    })
}
/// The theme's background images, sorted by name.
pub(super) fn backgrounds(theme_name: &str) -> Vec<PathBuf> {
    let Some(dir) = backgrounds_dir(theme_name) else {
        return vec![];
    };
    let mut list: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["jpg", "jpeg", "png", "bmp"].contains(&e.to_ascii_lowercase().as_str())
            })
        })
        .collect();
    list.sort();
    list
}
/// The worker's settings broadcast also reaches this thread's windows, so waiting here must keep
/// answering sent messages (PeekMessage delivers them) or exit and restore would deadlock.
fn pump() {
    unsafe {
        let mut msg = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
    }
}
/// Runs a UI-thread change to Windows colors or the wallpaper: drops a queued theme apply and
/// waits for a running one, so the two never interleave their recovery journals.
pub(super) fn with_effects<T>(change: impl FnOnce() -> T) -> T {
    crate::effects_gate::exclusive(pump, change)
}
/// Applies the theme's Windows dark/light, accent and first background, like omarchy-theme-set,
/// off the UI thread: each settings broadcast takes ~100 ms, plus 200 ms per hung window.
pub(super) fn apply_theme_effects(directory: PathBuf, theme_name: String, dark: bool, accent: u32) {
    let generation = crate::effects_gate::claim();
    std::thread::spawn(move || {
        let _guard = crate::effects_gate::lock();
        if !crate::effects_gate::current(generation) {
            return;
        }
        unsafe {
            let results = [
                windows_personalization::apply(&directory, dark),
                windows_accent::apply(&directory, accent),
                windows_syscolors::apply(&directory, accent),
                cycle_unlocked(&directory, &theme_name, true).map(|_| ()),
            ];
            for e in results.into_iter().filter_map(Result::err) {
                log(&e)
            }
        }
    });
}
/// Sets the theme's next background through the journaled wallpaper path. Ok(false)
/// when the theme has none.
pub(super) unsafe fn cycle_background(directory: &Path, theme_name: &str, first: bool) -> Result<bool, String> {
    let _guard = crate::effects_gate::lock_pumping(pump);
    cycle_unlocked(directory, theme_name, first)
}
unsafe fn cycle_unlocked(directory: &Path, theme_name: &str, first: bool) -> Result<bool, String> {
    let list = backgrounds(theme_name);
    let current = if first { None } else { wallpaper().ok().map(PathBuf::from) };
    match crate::theme_files::next_background(&list, current.as_deref()) {
        Some(next) => apply_wallpaper(directory, &next).map(|()| true),
        None => Ok(false),
    }
}
pub(super) unsafe fn restore(directory: &Path) -> Result<(), String> {
    crate::effects_gate::claim();
    let _guard = crate::effects_gate::lock_pumping(pump);
    let mut errors = vec![];
    // Wallpaper first: Explorer handles the color broadcast below after this call returns and would
    // otherwise put back the wallpaper it had cached.
    if let Err(error) = restore_wallpaper(directory) {
        errors.push(error);
    }
    if let Err(error) = windows_tweaks::restore(directory) {
        errors.push(error);
    }
    // One settings broadcast for every color value: each can take ~0.5 s with slow windows.
    let colors = windows_personalization::pending(directory) || windows_accent::pending(directory);
    if let Err(e) = windows_personalization::restore_quiet(directory) {
        errors.push(e)
    }
    if let Err(e) = windows_accent::restore(directory) {
        errors.push(e)
    }
    if colors {
        windows_accent::notify();
    }
    if let Err(error) = windows_syscolors::restore(directory) {
        errors.push(error);
    }
    if let Err(error) = restore_terminal(directory) {
        errors.push(error);
    }
    // App files (VS Code, Obsidian) can be held open by the app: a failure there is
    // logged and retried at the next exit, never a reason to stop Omarchy Overlay starting.
    for (what, result) in [("VS Code", vscode_effects::restore(directory)), ("Obsidian", obsidian_effects::restore(directory))] {
        if let Err(error) = result {
            log(&format!("{what} colors not put back yet: {error}"));
        }
    }
    if let Err(error) = browser_policy::restore(directory) {
        errors.push(error);
    }
    if let Err(error) = lock_screen::restore(directory) {
        errors.push(error);
    }
    // After the Terminal profile, which may name one of these fonts.
    if let Err(error) = font_install::remove(directory) {
        log(&format!("Fonts not removed yet: {error}"));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\r\n"))
    }
}
/// True when Omarchy Overlay's themed Windows Terminal profile is in place.
pub(super) fn terminal_applied(directory: &Path) -> bool {
    terminal_path(directory).exists()
}
/// Puts back only the Windows Terminal fragment (0.17: the Terminal colors page).
pub(super) fn restore_terminal(directory: &Path) -> Result<(), String> {
    let record = directory.join("terminal-appearance-restore.json");
    if !record.exists() {
        return Ok(());
    }
    let j = read_journal(&record)?;
    let path = terminal_path(directory);
    let current = if path.exists() {
        Some(profile::read_text(&path)?)
    } else {
        None
    };
    if current != j.before && !current.as_ref().is_some_and(|s| j.acceptable.contains(s)) {
        return Err("Terminal fragment was changed externally; its recovery was preserved.".into());
    }
    if let Some(before) = j.before {
        write_text_atomic(&path, &before)?;
    } else if path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    fs::remove_file(&record).map_err(|e| e.to_string())
}
fn write_text_atomic(path: &Path, text: &str) -> Result<(), String> {
    // Retain any preexisting fragment's exact text instead of parsing/reformatting it.
    use std::io::Write;
    let temporary = path.with_extension(format!("restore-{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|e: std::io::Error| e.to_string())
}

