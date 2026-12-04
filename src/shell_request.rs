//! What the overlay asks the shell host to open through Explorer (Settings pages and Store
//! apps cannot start without it), and what the host accepts. Shared by both programs.

/// The `dwData` of the `WM_COPYDATA` sent to the host's request window.
pub const OPEN_WITH_EXPLORER: usize = 0x4F4D_4531;
/// Class of the host's message-only window for the overlay's requests (an Explorer visit, a
/// tray click). It keeps the default message filter, so UIPI keeps lower-integrity senders out.
#[cfg_attr(not(windows), allow(dead_code))]
pub const REQUEST_CLASS: &str = "OmarchyShell.Requests";
/// A mutex the host holds while it serves the session as its shell, through an Explorer visit
/// too; `Local\` makes it per session. The overlay reads it to tell a visit from Explorer as the shell.
#[cfg_attr(not(windows), allow(dead_code))]
pub const HOST_ACTIVE: &str = "Local\\OmarchyShell.Active";
/// The most bytes of target the host reads.
#[allow(dead_code)] // only the host decodes; the overlay compiles this file too
pub const MAX: usize = 2048;

pub const APPS_FOLDER: &str = r"shell:AppsFolder\";
const SETTINGS: &str = "ms-settings:";

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.is_char_boundary(prefix.len()) && text[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// The target Explorer must open for this launch, or `None` when the overlay can start it itself.
#[allow(dead_code)] // only the overlay sends; the host compiles this file too
pub fn explorer_target(path: &str, args: &str) -> Option<String> {
    if starts_with_ignore_case(path, SETTINGS) {
        return Some(path.to_string());
    }
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    if !name.eq_ignore_ascii_case("explorer.exe") {
        return None;
    }
    let target = args.trim().strip_prefix('"')?.strip_suffix('"')?;
    (starts_with_ignore_case(target, APPS_FOLDER) && target.contains('!')).then(|| target.to_string())
}

#[allow(dead_code)] // only the overlay sends; the host compiles this file too
pub fn encode(target: &str) -> Vec<u8> {
    target.as_bytes().to_vec()
}

#[allow(dead_code)] // only the host decodes; the overlay compiles this file too
/// The target in `bytes`, only when it is one the overlay may send.
pub fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    // Only what `explorer_target` produces: a Settings page, or `Family!App` after the apps folder
    // (a known-folder form like `{GUID}\cmd.exe` would run any program).
    let known = starts_with_ignore_case(text, SETTINGS)
        || apps_folder_aumid(text).is_some_and(|id| id.matches('!').count() == 1 && !id.contains(['\\', '/']));
    (known && !text.contains('"') && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// The value of attribute `name` (any namespace prefix) in one tag's text.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    let mut from = 0;
    while let Some(found) = tag[from..].find(&key) {
        let at = from + found;
        let before = tag[..at].chars().next_back();
        if matches!(before, Some(c) if c.is_whitespace() || c == ':') {
            let rest = &tag[at + key.len()..];
            return rest.find('"').map(|end| &rest[..end]);
        }
        from = at + key.len();
    }
    None
}

/// The AUMID of an `shell:AppsFolder\` target, whatever the case of the prefix.
#[allow(dead_code)] // only the overlay launches apps; the host compiles this file too
pub fn apps_folder_aumid(target: &str) -> Option<&str> {
    starts_with_ignore_case(target, APPS_FOLDER).then(|| &target[APPS_FOLDER.len()..])
}

/// Whether the `<Application Id="app_id">` of an AppxManifest is a desktop (full trust) app.
#[allow(dead_code)] // only the overlay reads manifests; the host compiles this file too
pub fn desktop_app(manifest: &str, app_id: &str) -> bool {
    let mut rest = manifest;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if name.rsplit(':').next() == Some("Application") && attribute(tag, "Id") == Some(app_id) {
            return attribute(tag, "EntryPoint") == Some("Windows.FullTrustApplication")
                || matches!(attribute(tag, "RuntimeBehavior"), Some("packagedClassicApp" | "win32App"));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_accepts_only_a_packaged_app_id_after_the_apps_folder_prefix() {
        let aumid = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert_eq!(decode(aumid.as_bytes()).as_deref(), Some(aumid));
        assert_eq!(decode(br"shell:AppsFolder\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe"), None);
        assert_eq!(decode(b"shell:AppsFolder/{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}/cmd.exe"), None);
        assert_eq!(decode(br"shell:AppsFolder\Pkg!App\cmd.exe"), None);
        assert_eq!(decode(br"shell:AppsFolder\A!B!C"), None);
        assert_eq!(decode(br"shell:AppsFolder\NoBang"), None);
    }

    #[test]
    fn settings_pages_and_packaged_apps_need_explorer() {
        assert_eq!(explorer_target("ms-settings:display", "").as_deref(), Some("ms-settings:display"));
        assert_eq!(explorer_target("MS-SETTINGS:", "").as_deref(), Some("MS-SETTINGS:"));
        let calc = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert_eq!(explorer_target("explorer.exe", &format!("\"{calc}\"")).as_deref(), Some(calc));
        assert_eq!(explorer_target("explorer.exe", r#""shell:AppsFolder\Microsoft.Windows.Explorer""#), None);
        assert_eq!(explorer_target(r"C:\Windows\notepad.exe", ""), None);
        assert_eq!(explorer_target("explorer.exe", r"C:\"), None);
    }

    #[test]
    fn the_host_takes_only_known_targets() {
        assert_eq!(decode(&encode("ms-settings:display")).as_deref(), Some("ms-settings:display"));
        assert_eq!(decode(b"cmd.exe /c calc"), None);
        assert_eq!(decode(format!("ms-settings:{}", "a".repeat(3000)).as_bytes()), None);
        assert_eq!(decode(b"ms-settings:a\"b"), None);
        assert_eq!(decode(b"ms-settings:a\nb"), None);
    }

    #[test]
    fn a_full_trust_app_opens_without_explorer() {
        let manifest = r#"<Applications><Application Id="App" Executable="wt.exe" EntryPoint="Windows.FullTrustApplication"/><Application Id="Other" Executable="x.exe" EntryPoint="X.App"/></Applications>"#;
        assert!(desktop_app(manifest, "App"));
        assert!(!desktop_app(manifest, "Other"));
        assert!(!desktop_app(manifest, "Missing"));
        assert!(desktop_app(r#"<Application Id="A" uap10:RuntimeBehavior="packagedClassicApp"/>"#, "A"));
    }
}
