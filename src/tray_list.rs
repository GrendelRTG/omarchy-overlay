//! The tray list the shell host sends to the overlay, shared by both programs.

use serde::{Deserialize, Serialize};

/// One tray icon as the overlay needs it to draw and click it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TrayEntry {
    pub window: u32,
    pub id: u32,
    pub callback: u32,
    pub version: u32,
    pub icon: u32,
    pub tip: String,
}

/// `dwData` of the list message ('OMT1'); its payload is `serde_json` of `Vec<TrayEntry>`.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows build sends
pub const TRAY_LIST: usize = 0x4F4D_5431;
/// `dwData` of a balloon message ('OMB1'); its payload is `serde_json` of a `Balloon`.
#[cfg_attr(not(windows), allow(dead_code))]
pub const BALLOON: usize = 0x4F4D_4231;
/// A tray balloon (`NIF_INFO`) the host forwards: older apps notify this way, not by toast.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Balloon {
    pub entry: TrayEntry,
    pub title: String,
    pub text: String,
}

/// Registered window message the overlay posts to `Shell_TrayWnd` to ask for the list.
#[cfg_attr(not(windows), allow(dead_code))]
pub const REQUEST: &str = "OmarchyOverlay.TrayList";

#[allow(dead_code)] // only the host posts clicks; the overlay compiles this file too
const WM_LBUTTONDOWN: u32 = 0x201;
#[allow(dead_code)]
const WM_RBUTTONDOWN: u32 = 0x204;
#[allow(dead_code)]
const WM_CONTEXTMENU: u32 = 0x7B;
#[allow(dead_code)]
const NIN_SELECT: u32 = 0x400;
/// Sent to an icon's callback when the user clicks its balloon.
#[allow(dead_code)]
pub const NIN_BALLOONUSERCLICK: u32 = 0x405;

#[allow(dead_code)]
fn make_long(low: u32, high: u32) -> isize {
    ((low & 0xFFFF) | (high << 16)) as i32 as isize
}

/// The `wparam` and `lparam` an icon's app expects for a callback message: version 4 icons
/// get the point and the message packed with the icon ID, older ones the ID and message.
#[allow(dead_code)]
pub fn callback_params(version: u32, id: u32, message: u32, x: i32, y: i32) -> (usize, isize) {
    if version >= 4 {
        (make_long(x as u32, y as u32) as usize, make_long(message, id))
    } else {
        (id as usize, message as isize)
    }
}

/// The messages a click sends: down and up, plus the version 4 select or context menu message.
#[allow(dead_code)]
pub fn click_messages(version: u32, right: bool) -> Vec<u32> {
    let down = if right { WM_RBUTTONDOWN } else { WM_LBUTTONDOWN };
    let mut messages = vec![down, down + 1];
    if version >= 4 {
        messages.push(if right { WM_CONTEXTMENU } else { NIN_SELECT });
    }
    messages
}

/// `dwData` of a click request ('OMC1') the overlay sends to the host's request window. It names
/// the icon (window, ID, callback) as a lookup key only; the host posts with the callback and version it recorded.
#[cfg_attr(not(windows), allow(dead_code))]
pub const CLICK: usize = 0x4F4D_4331;

/// What the user clicked: the icon with either button, or its balloon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickKind {
    Left,
    Right,
    Balloon,
}

impl ClickKind {
    /// The callback messages this click sends to an icon of `version`.
    #[allow(dead_code)] // only the host posts; the overlay compiles this file too
    pub fn messages(self, version: u32) -> Vec<u32> {
        match self {
            ClickKind::Left => click_messages(version, false),
            ClickKind::Right => click_messages(version, true),
            ClickKind::Balloon => vec![NIN_BALLOONUSERCLICK],
        }
    }
}

/// A click request's payload: the icon's window, ID and callback message, then the kind,
/// little-endian. Icons registered by GUID can share a window and ID, so the callback helps tell them apart.
#[allow(dead_code)] // only the overlay sends; the host compiles this file too
pub fn encode_click(window: u32, id: u32, callback: u32, kind: ClickKind) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&window.to_le_bytes());
    bytes[4..8].copy_from_slice(&id.to_le_bytes());
    bytes[8..12].copy_from_slice(&callback.to_le_bytes());
    bytes[12..].copy_from_slice(&(kind as u32).to_le_bytes());
    bytes
}

/// The (window, ID, callback, kind) of a click request, or `None` when it is not one.
#[allow(dead_code)] // only the host reads; the overlay compiles this file too
pub fn decode_click(bytes: &[u8]) -> Option<(u32, u32, u32, ClickKind)> {
    if bytes.len() != 16 {
        return None;
    }
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let kind = match word(12) {
        0 => ClickKind::Left,
        1 => ClickKind::Right,
        2 => ClickKind::Balloon,
        _ => return None,
    };
    Some((word(0), word(4), word(8), kind))
}

/// How many of `total` icons the bar shows inline when it has room for `max` items: all of
/// them if they fit, else one fewer than `max` so the "+N" item takes the last place.
#[allow(dead_code)] // only the overlay's bar draws icons; the host compiles this file too
pub fn inline_count(total: usize, max: usize) -> usize {
    if total <= max { total } else { max.saturating_sub(1) }
}

/// Largest list payload the overlay reads; a real tray's list is a few KiB.
#[allow(dead_code)] // only the overlay reads lists; the host compiles this file too
pub const MAX_LIST_BYTES: usize = 256 * 1024;
/// Most entries the overlay keeps; real trays have dozens of icons.
#[allow(dead_code)]
pub const MAX_ENTRIES: usize = 128;

/// Reads a list payload from another process: an oversized one is refused before parsing,
/// and entries past `MAX_ENTRIES` are dropped.
#[allow(dead_code)]
pub fn parse_list(bytes: &[u8]) -> Result<Vec<TrayEntry>, String> {
    if bytes.len() > MAX_LIST_BYTES {
        return Err(format!("too large, the limit is {MAX_LIST_BYTES}"));
    }
    let mut entries: Vec<TrayEntry> = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    entries.truncate(MAX_ENTRIES);
    Ok(entries)
}

/// Longest balloon title and text in characters, as `NOTIFYICONDATA` limits them.
#[allow(dead_code)]
pub const MAX_BALLOON_TITLE: usize = 64;
#[allow(dead_code)]
pub const MAX_BALLOON_TEXT: usize = 256;

/// Reads a balloon payload from another process: an oversized one is refused before
/// parsing, and a title or text longer than a real balloon's is cut.
#[allow(dead_code)]
pub fn parse_balloon(bytes: &[u8]) -> Result<Balloon, String> {
    if bytes.len() > MAX_LIST_BYTES {
        return Err(format!("too large, the limit is {MAX_LIST_BYTES}"));
    }
    let mut balloon: Balloon = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    balloon.title = balloon.title.chars().take(MAX_BALLOON_TITLE).collect();
    balloon.text = balloon.text.chars().take(MAX_BALLOON_TEXT).collect();
    Ok(balloon)
}

/// Whether a `TRAY_LIST` or `BALLOON` came from the shell host. The host puts its own
/// `Shell_TrayWnd` in `wParam`, so `sender` must be the current one (`tray`) and belong to
/// another process than the overlay (`own_pid`). The sender chooses `wParam`, so this only
/// stops stray and careless senders: any process (an elevated overlay lets lower-integrity
/// ones in too) can forge a list. That draws a fake icon or card at worst, because clicks go
/// to the host by icon key (`CLICK`) and it posts only to icons it recorded itself.
#[allow(dead_code)] // only the overlay checks; the host compiles this file too
pub fn trusted_sender(sender: usize, tray: usize, sender_pid: u32, own_pid: u32) -> bool {
    sender != 0 && sender == tray && sender_pid != 0 && sender_pid != own_pid
}

/// The click the "+N" menu passes on, as (item index, right button): `chosen` is what
/// `TrackPopupMenu` returned (item index + 1, or 0), `right_item` the item released with
/// the right button, which closes the menu without choosing.
#[allow(dead_code)] // only the overlay's bar has the menu; the host compiles this file too
pub fn overflow_click(chosen: usize, right_item: Option<usize>) -> Option<(usize, bool)> {
    right_item.map(|index| (index, true)).or(chosen.checked_sub(1).map(|index| (index, false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_click_passes_on_the_button_used() {
        assert_eq!(overflow_click(3, None), Some((2, false)), "a left click on the third item");
        assert_eq!(overflow_click(0, Some(4)), Some((4, true)), "a right click on the fifth item");
        assert_eq!(overflow_click(1, Some(4)), Some((4, true)), "the right click wins if both are seen");
        assert_eq!(overflow_click(0, None), None, "the menu was dismissed");
    }

    #[test]
    fn only_the_current_tray_window_of_another_process_is_trusted() {
        assert!(trusted_sender(0x10, 0x10, 7, 3), "the host's tray window");
        assert!(!trusted_sender(0x20, 0x10, 7, 3), "another window");
        assert!(!trusted_sender(0, 0x10, 7, 3), "no window in wParam");
        assert!(!trusted_sender(0, 0, 7, 3), "no tray window at all");
        assert!(!trusted_sender(0x10, 0x10, 3, 3), "a tray window of the overlay's own process");
        assert!(!trusted_sender(0x10, 0x10, 0, 3), "a window that is gone");
    }

    fn pack(low: i32, high: i32) -> isize {
        ((low as u16 as u32) | ((high as u16 as u32) << 16)) as i32 as isize
    }

    #[test]
    fn callback_params_follow_the_icon_version() {
        assert_eq!(callback_params(4, 7, 0x201, 10, 20), (pack(10, 20) as usize, pack(0x201, 7)));
        assert_eq!(callback_params(0, 7, 0x201, 10, 20), (7, 0x201));
    }

    #[test]
    fn a_balloon_survives_json_and_clicks_pack_the_message() {
        let entry = TrayEntry { window: 1, id: 7, callback: 3, version: 4, icon: 5, tip: "Backup".into() };
        let balloon = Balloon { entry, title: "Backup".into(), text: "Done".into() };
        let json = serde_json::to_vec(&balloon).unwrap();
        assert_eq!(serde_json::from_slice::<Balloon>(&json).unwrap(), balloon);
        assert_eq!(callback_params(4, 7, NIN_BALLOONUSERCLICK, 0, 0).1, pack(0x405, 7));
    }

    #[test]
    fn parse_balloon_bounds_the_payload_and_the_texts() {
        let entry = TrayEntry { window: 1, id: 7, callback: 3, version: 4, icon: 5, tip: "x".into() };
        let long = Balloon { entry, title: "t".repeat(100), text: "ä".repeat(300) };
        let parsed = parse_balloon(&serde_json::to_vec(&long).unwrap()).unwrap();
        assert_eq!((parsed.title.chars().count(), parsed.text.chars().count()), (MAX_BALLOON_TITLE, MAX_BALLOON_TEXT));
        assert!(parse_balloon(&vec![b' '; MAX_LIST_BYTES + 1]).unwrap_err().contains("too large"));
        assert!(parse_balloon(b"not json").is_err());
    }

    #[test]
    fn a_click_request_names_the_icon_and_the_kind_only() {
        for kind in [ClickKind::Left, ClickKind::Right, ClickKind::Balloon] {
            assert_eq!(decode_click(&encode_click(0x1234, 7, 0x401, kind)), Some((0x1234, 7, 0x401, kind)));
        }
        assert_eq!(decode_click(&[0; 15]), None, "too short");
        assert_eq!(decode_click(&[0; 17]), None, "too long");
        assert_eq!(decode_click(&[0; 12]), None, "the old 12-byte request");
        let mut unknown = encode_click(1, 2, 3, ClickKind::Left);
        unknown[12] = 9;
        assert_eq!(decode_click(&unknown), None, "an unknown kind");
    }

    #[test]
    fn each_click_kind_sends_its_messages() {
        assert_eq!(ClickKind::Left.messages(4), click_messages(4, false));
        assert_eq!(ClickKind::Right.messages(0), click_messages(0, true));
        assert_eq!(ClickKind::Balloon.messages(4), [NIN_BALLOONUSERCLICK]);
    }

    #[test]
    fn click_messages_add_the_version_4_message() {
        assert_eq!(click_messages(4, true), [0x204, 0x205, 0x7B]);
        assert_eq!(click_messages(3, false), [0x201, 0x202]);
        assert_eq!(click_messages(4, false), [0x201, 0x202, 0x400]);
    }

    #[test]
    fn inline_count_leaves_room_for_the_overflow_item() {
        assert_eq!(inline_count(5, 8), 5);
        assert_eq!(inline_count(8, 8), 8);
        assert_eq!(inline_count(15, 8), 7); // 7 icons + "+8"
        assert_eq!(inline_count(0, 8), 0);
    }

    #[test]
    fn parse_list_bounds_the_payload_and_the_entries() {
        let entry = TrayEntry { window: 1, id: 2, callback: 3, version: 4, icon: 5, tip: "x".into() };
        let many = serde_json::to_vec(&vec![entry.clone(); MAX_ENTRIES + 5]).unwrap();
        assert_eq!(parse_list(&many).unwrap().len(), MAX_ENTRIES);
        let one = serde_json::to_vec(&vec![entry.clone()]).unwrap();
        assert_eq!(parse_list(&one).unwrap(), [entry]);
        assert!(parse_list(&vec![b' '; MAX_LIST_BYTES + 1]).unwrap_err().contains("too large"));
        assert!(parse_list(b"not json").is_err());
    }

    #[test]
    fn an_entry_survives_json_with_a_non_ascii_tip() {
        let entry = TrayEntry { window: 1, id: 2, callback: 3, version: 4, icon: 5, tip: "Lautstärke".into() };
        let json = serde_json::to_vec(&vec![entry.clone()]).unwrap();
        assert_eq!(serde_json::from_slice::<Vec<TrayEntry>>(&json).unwrap(), [entry]);
    }
}
