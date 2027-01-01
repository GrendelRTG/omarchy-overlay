//! The pure part of Install > Font in shell mode: which files are fonts, what Windows
//! lists them as, how the file picker's buffer reads, and the text shown afterwards.
//! Paths are split by hand on both slash kinds so the tests run the same on Linux.

/// The file name of a Windows path.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The value name under HKCU ...\Fonts, or None when the file is not a font.
pub fn value_name(file: &str) -> Option<String> {
    let (stem, extension) = file_name(file).rsplit_once('.')?;
    let kind = match extension.to_ascii_lowercase().as_str() {
        "ttf" | "ttc" => "TrueType",
        "otf" => "OpenType",
        _ => return None,
    };
    (!stem.is_empty()).then(|| format!("{stem} ({kind})"))
}

/// The paths in a GetOpenFileNameW multi-select buffer: `folder\0a\0b\0\0`, or just
/// `path\0\0` when one file was picked.
pub fn picked_files(buffer: &[u16]) -> Vec<String> {
    let mut parts = buffer
        .split(|&c| c == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy);
    let Some(first) = parts.next() else { return vec![] };
    let names: Vec<String> = parts.collect();
    if names.is_empty() {
        return vec![first];
    }
    let folder = first.trim_end_matches('\\');
    names.iter().map(|name| format!("{folder}\\{name}")).collect()
}

/// "Installed: A, B. Skipped: c.ttf (already installed)." from the file names and the
/// `"name: reason"` entries install_user_fonts returns.
pub fn summary(installed: &[String], skipped: &[String]) -> String {
    let mut parts = vec![];
    if !installed.is_empty() {
        parts.push(format!("Installed: {}.", installed.join(", ")));
    }
    if !skipped.is_empty() {
        let list: Vec<String> = skipped
            .iter()
            .map(|s| s.split_once(": ").map_or(s.clone(), |(name, why)| format!("{name} ({why})")))
            .collect();
        parts.push(format!("Skipped: {}.", list.join(", ")));
    }
    if parts.is_empty() {
        "No font was installed.".into()
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_name_says_the_font_kind() {
        assert_eq!(value_name(r"C:\d\Inter-Regular.ttf").as_deref(), Some("Inter-Regular (TrueType)"));
        assert_eq!(value_name(r"C:\d\Font.TTC").as_deref(), Some("Font (TrueType)"));
        assert_eq!(value_name(r"C:\d\Font.otf").as_deref(), Some("Font (OpenType)"));
        assert_eq!(value_name("C:/d/My.Font.OTF").as_deref(), Some("My.Font (OpenType)"));
        assert_eq!(value_name(r"C:\d\readme.txt"), None);
        assert_eq!(value_name(r"C:\d.ttf\readme"), None);
        assert_eq!(value_name(r"C:\d\.ttf"), None);
    }

    #[test]
    fn a_multi_select_lists_the_folder_then_the_names() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(picked_files(&w("C:\\d\0a.ttf\0b.otf\0\0")), [r"C:\d\a.ttf", r"C:\d\b.otf"]);
        assert_eq!(picked_files(&w("C:\\d\\a.ttf\0\0")), [r"C:\d\a.ttf"]);
        assert_eq!(picked_files(&w("C:\\\0a.ttf\0b.ttf\0\0")), [r"C:\a.ttf", r"C:\b.ttf"]);
        assert!(picked_files(&w("\0")).is_empty());
        assert!(picked_files(&[]).is_empty());
    }

    #[test]
    fn the_message_names_what_was_installed_and_skipped() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            summary(&s(&["A.ttf", "B.otf"]), &s(&["c.ttf: already installed"])),
            "Installed: A.ttf, B.otf. Skipped: c.ttf (already installed)."
        );
        assert_eq!(summary(&s(&["A.ttf"]), &[]), "Installed: A.ttf.");
        assert_eq!(summary(&[], &s(&["r.txt: not a font"])), "Skipped: r.txt (not a font).");
        assert_eq!(summary(&[], &[]), "No font was installed.");
    }
}
