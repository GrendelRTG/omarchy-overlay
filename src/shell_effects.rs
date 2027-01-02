//! Omarchy's shell setup for PowerShell 7: starship, zoxide, eza, fzf and bat (installed
//! with winget), Omarchy's aliases and prompt. The files go in `<profile>\shell`; the
//! PowerShell 7 profile gets one guarded line (crate::shell_profile) that Remove takes out.
use super::*;
use crate::shell_profile as block;

const SCRIPT: &str = include_str!("../assets/shell/omarchy.ps1");
const STARSHIP: &str = include_str!("../assets/shell/starship.toml");

/// winget IDs, in install order: PowerShell 7 first, since the setup runs in it.
pub(super) const PACKAGES: &[&str] = &[
    "Microsoft.PowerShell",
    "Starship.Starship",
    "ajeetdsouza.zoxide",
    "eza-community.eza",
    "junegunn.fzf",
    "sharkdp.bat",
];

/// Documents, wherever it is (OneDrive moves it), via the known-folder API.
fn documents() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    unsafe {
        let mut raw = null_mut();
        let ok = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut raw) >= 0;
        let path = ok.then(|| {
            let length = (0..).take_while(|&i| *raw.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(raw, length)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}
/// PowerShell 7's profile for every host (console, Terminal, VS Code).
fn profile_path() -> Result<PathBuf, String> {
    documents()
        .map(|d| d.join("PowerShell").join("profile.ps1"))
        .ok_or_else(|| "The Documents folder could not be found.".into())
}
fn folder(directory: &Path) -> PathBuf {
    directory.join("shell")
}
fn read(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let temporary = path.with_extension(format!("omarchy-{}.tmp", std::process::id()));
    fs::write(&temporary, text).map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("{}: {e}", path.display())
    })
}
/// PowerShell 7, if installed (the MSI or the Store/winget app alias).
pub(super) fn pwsh() -> Option<PathBuf> {
    let program = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join(r"PowerShell\7\pwsh.exe"));
    let alias = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(r"Microsoft\WindowsApps\pwsh.exe"));
    [program, alias].into_iter().flatten().find(|p| p.exists())
}
/// True when the PowerShell 7 profile loads the setup.
pub(super) fn applied() -> bool {
    profile_path().ok().and_then(|p| fs::read_to_string(p).ok()).is_some_and(|t| block::has_block(&t))
}
/// Writes the setup files and hooks them into the PowerShell 7 profile.
pub(super) fn apply(directory: &Path) -> Result<(), String> {
    let folder = folder(directory);
    let script = folder.join("omarchy.ps1");
    write(&script, SCRIPT)?;
    write(&folder.join("starship.toml"), STARSHIP)?;
    let profile = profile_path()?;
    let text = read(&profile)?;
    write(&profile, &block::with_block(&text, &script.to_string_lossy()))
}
/// Takes the block out of the profile (deleting the profile if nothing else is left)
/// and removes the setup files. The installed tools stay.
pub(super) fn restore(directory: &Path) -> Result<(), String> {
    let profile = profile_path()?;
    let text = read(&profile)?;
    if block::has_block(&text) {
        let rest = block::without_block(&text);
        if rest.trim().is_empty() {
            fs::remove_file(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
        } else {
            write(&profile, &rest)?;
        }
    }
    let folder = folder(directory);
    if folder.exists() {
        fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    Ok(())
}
/// Opens a console that installs the tools with winget, so the user sees progress.
/// `--scope user`: starship's and fzf's machine-wide MSIs need an administrator, and a
/// standard account's UAC prompt can only be cancelled (winget error 1602).
pub(super) fn install() -> bool {
    let ids = PACKAGES.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(",");
    let command = format!(
        "foreach ($id in {ids}) {{ winget install -e --id $id --source winget --scope user --accept-source-agreements --accept-package-agreements }}; \
         Write-Host ''; Write-Host 'Done. Open a new PowerShell 7 window to use the tools.'"
    );
    unsafe { shell(Path::new("powershell.exe"), &format!("-NoProfile -NoExit -Command \"{command}\"")) }
}
/// Opens PowerShell 7 in the home folder: in Windows Terminal (its themed profile, which has
/// the Nerd Font the prompt's icons need, when added), else in a console.
pub(super) fn open(directory: &Path) -> bool {
    let Some(pwsh) = pwsh() else { return false };
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let start = home.as_deref().map(|h| format!("-d \"{}\" ", h.display())).unwrap_or_default();
    let terminal = if appearance_effects::terminal_applied(directory) {
        format!("{start}-p \"Omarchy Overlay\"")
    } else {
        format!("{start}\"{}\"", pwsh.display())
    };
    unsafe { shell(Path::new("wt.exe"), &terminal) || shell_in(&pwsh, "", home.as_deref()) }
}
