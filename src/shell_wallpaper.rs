//! The per-monitor wallpaper map shared by the overlay (which writes it) and the shell host
//! (which draws it). It lives in `%LOCALAPPDATA%\OmarchyShell\`. Pure, so it tests on Linux.

pub const FILE: &str = "wallpapers.json";
/// Registered window message the overlay posts to the desktop window after changing the map.
pub const CHANGED: &str = "OmarchyShell.WallpaperChanged";

/// A monitor device name such as `\\.\DISPLAY1` to a picture path.
pub type Pictures = std::collections::BTreeMap<String, String>;

/// The map in `text`; invalid JSON, more than 64 entries or an over-long path give an empty one.
pub fn parse(text: &str) -> Pictures {
    serde_json::from_str::<Pictures>(text)
        .ok()
        .filter(|map| map.len() <= 64 && map.values().all(|path| path.len() <= 32768))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_map_is_read_safely() {
        let map = parse(r#"{"\\\\.\\DISPLAY1":"C:\\a.jpg"}"#);
        assert_eq!(map.get(r"\\.\DISPLAY1").map(String::as_str), Some(r"C:\a.jpg"));
        assert!(parse("not json").is_empty());
        let many: Pictures = (0..65).map(|i| (format!("D{i}"), "p".to_string())).collect();
        assert!(parse(&serde_json::to_string(&many).unwrap()).is_empty());
    }
}
