//! Reads the tray message apps send through `Shell_NotifyIcon`: shell32 finds the window
//! of class `Shell_TrayWnd` and sends it `WM_COPYDATA` with `dwData == 1` and this buffer,
//! a signature and command followed by a `NOTIFYICONDATAW` whose handles are cut to 32 bits.

const SIGNATURE: u32 = 0x3475_3423;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;
const NIF_STATE: u32 = 0x08;
const NIF_INFO: u32 = 0x10;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x1;
// Byte offsets: 8-byte header, then the NOTIFYICONDATAW fields.
const TIP: usize = 8 + 24;
const TIP_LEN: usize = 128;
const STATE: usize = TIP + TIP_LEN * 2; // dwState, then dwStateMask
const INFO: usize = STATE + 8; // szInfo, 256 units
const INFO_LEN: usize = 256;
const INFO_TITLE_LEN: usize = 64;
const VERSION: usize = TIP + TIP_LEN * 2 + 8 + 512;
const GUID: usize = VERSION + 4 + 128 + 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Add,
    Modify,
    Delete,
    SetFocus,
    SetVersion,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrayIcon {
    pub window: u32,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: u32,
    pub tip: String,
    pub version: u32,
    pub hidden: bool,
    /// Balloon title and text, when the message carries one.
    pub info: Option<(String, String)>,
    pub guid: Option<[u8; 16]>,
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn utf16_at(data: &[u8], at: usize, units: usize) -> Option<String> {
    let units: Vec<u16> = data.get(at..at + units * 2)?.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).take_while(|&unit| unit != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

pub fn parse(data: &[u8]) -> Option<(TrayCommand, TrayIcon)> {
    if u32_at(data, 0)? != SIGNATURE || data.len() < TIP + TIP_LEN * 2 {
        return None;
    }
    let command = match u32_at(data, 4)? {
        0 => TrayCommand::Add,
        1 => TrayCommand::Modify,
        2 => TrayCommand::Delete,
        3 => TrayCommand::SetFocus,
        4 => TrayCommand::SetVersion,
        _ => return None,
    };
    let flags = u32_at(data, 20)?;
    let tip = if flags & NIF_TIP == 0 { String::new() } else { utf16_at(data, TIP, TIP_LEN)? };
    let hidden = u32_at(data, STATE).zip(u32_at(data, STATE + 4)).is_some_and(|(state, mask)| flags & NIF_STATE != 0 && state & mask & NIS_HIDDEN != 0);
    let info = if flags & NIF_INFO == 0 { None } else { utf16_at(data, INFO, INFO_LEN).filter(|text| !text.is_empty()).zip(utf16_at(data, VERSION + 4, INFO_TITLE_LEN)) };
    let info = info.map(|(text, title)| (title, text));
    let guid = match data.get(GUID..GUID + 16) {
        Some(bytes) if flags & NIF_GUID != 0 => bytes.try_into().ok(),
        _ => None,
    };
    let icon = TrayIcon {
        window: u32_at(data, 12)?,
        id: u32_at(data, 16)?,
        flags,
        callback: u32_at(data, 24)?,
        icon: u32_at(data, 28)?,
        tip,
        // uTimeout and uVersion share these bytes; only NIM_SETVERSION means a version.
        version: if command == TrayCommand::SetVersion { u32_at(data, VERSION).unwrap_or(0) } else { 0 },
        hidden,
        info,
        guid,
    };
    Some((command, icon))
}

fn change(known: &mut TrayIcon, icon: TrayIcon) {
    if icon.flags & NIF_MESSAGE != 0 {
        known.callback = icon.callback;
    }
    if icon.flags & NIF_ICON != 0 {
        known.icon = icon.icon;
    }
    if icon.flags & NIF_TIP != 0 {
        known.tip = icon.tip;
    }
    if icon.flags & NIF_STATE != 0 {
        known.hidden = icon.hidden;
    }
    if icon.flags & NIF_INFO != 0 {
        known.info = icon.info;
    }
}

/// Removes icons whose window is gone (an app that crashed never sends its delete);
/// true when any was removed.
pub fn drop_dead(icons: &mut Vec<TrayIcon>, alive: impl Fn(u32) -> bool) -> bool {
    let before = icons.len();
    icons.retain(|icon| alive(icon.window));
    icons.len() != before
}

/// An icon is known by its GUID when it has one, otherwise by its window and ID.
fn position(icons: &[TrayIcon], window: u32, id: u32, guid: Option<[u8; 16]>) -> Option<usize> {
    icons.iter().position(|known| match (known.guid, guid) {
        (Some(a), Some(b)) => a == b,
        _ => known.window == window && known.id == id,
    })
}

/// Takes the icon's pending balloon (title, text) so it is sent once, with a copy of the icon.
pub fn take_balloon(icons: &mut [TrayIcon], window: u32, id: u32, guid: Option<[u8; 16]>) -> Option<(TrayIcon, String, String)> {
    let icon = &mut icons[position(icons, window, id, guid)?];
    let (title, text) = icon.info.take().filter(|(_, text)| !text.is_empty())?;
    Some((icon.clone(), title, text))
}

/// Applies one command to the host's icon list; the result is what `WM_COPYDATA` returns
/// to the app (true = done). A change to an unknown icon fails. Explorer also refuses an
/// add of a known icon, but the host accepts it as a change so apps stop retrying.
pub fn apply(icons: &mut Vec<TrayIcon>, command: TrayCommand, icon: TrayIcon) -> bool {
    let found = position(icons, icon.window, icon.id, icon.guid);
    match (command, found) {
        (TrayCommand::Add, None) => icons.push(icon),
        (TrayCommand::Delete, Some(at)) => {
            icons.remove(at);
        }
        (TrayCommand::Add | TrayCommand::Modify, Some(at)) => change(&mut icons[at], icon),
        (TrayCommand::SetVersion, Some(at)) => icons[at].version = icon.version,
        (TrayCommand::SetFocus, Some(_)) => {}
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(command: u32, window: u32, id: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut data = vec![0u8; GUID + 16 + 4];
        for (at, value) in [(0, SIGNATURE), (4, command), (8, data.len() as u32 - 8), (12, window), (16, id), (20, flags)] {
            data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (i, unit) in tip.encode_utf16().enumerate() {
            data[TIP + i * 2..TIP + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        data
    }

    #[test]
    fn parses_an_add_with_tip() {
        let (command, icon) = parse(&message(0, 0x1234, 7, NIF_TIP, "Probe")).unwrap();
        assert_eq!(command, TrayCommand::Add);
        assert_eq!((icon.window, icon.id, icon.tip.as_str()), (0x1234, 7, "Probe"));
    }

    #[test]
    fn rejects_a_wrong_signature() {
        let mut data = message(0, 1, 1, 0, "");
        data[0] = 0;
        assert_eq!(parse(&data), None);
    }

    #[test]
    fn rejects_a_short_buffer() {
        assert_eq!(parse(&message(0, 1, 1, 0, "")[..20]), None);
    }

    #[test]
    fn reads_the_guid_only_when_nif_guid_is_set() {
        let mut data = message(1, 1, 1, 0, "");
        data[GUID..GUID + 16].copy_from_slice(&[9; 16]);
        assert_eq!(parse(&data).unwrap().1.guid, None);
        data[20..24].copy_from_slice(&NIF_GUID.to_le_bytes());
        assert_eq!(parse(&data).unwrap(), (TrayCommand::Modify, TrayIcon { window: 1, id: 1, flags: NIF_GUID, guid: Some([9; 16]), ..Default::default() }));
    }

    #[test]
    fn apply_treats_a_repeated_add_as_a_change() {
        let mut icons = Vec::new();
        let (_, added) = parse(&message(0, 5, 1, NIF_TIP, "Old")).unwrap();
        assert!(apply(&mut icons, TrayCommand::Add, added.clone()));
        let (_, again) = parse(&message(0, 5, 1, NIF_TIP, "Again")).unwrap();
        assert!(apply(&mut icons, TrayCommand::Add, again), "a repeated add after a host restart succeeds");
        assert_eq!((icons.len(), icons[0].tip.as_str()), (1, "Again"));
        let (_, changed) = parse(&message(1, 5, 1, NIF_TIP, "New")).unwrap();
        assert!(apply(&mut icons, TrayCommand::Modify, changed));
        assert_eq!(icons[0].tip, "New");
        let (_, untouched) = parse(&message(1, 5, 1, 0, "")).unwrap();
        assert!(apply(&mut icons, TrayCommand::Modify, untouched));
        assert_eq!(icons[0].tip, "New", "a change without NIF_TIP keeps the tip");
        assert!(apply(&mut icons, TrayCommand::Delete, added.clone()));
        assert!(icons.is_empty());
        assert!(!apply(&mut icons, TrayCommand::Delete, added));
    }

    #[test]
    fn only_set_version_reads_the_version() {
        let with_union = |command: u32, value: u32| {
            let mut data = message(command, 5, 1, NIF_TIP, "x");
            data[VERSION..VERSION + 4].copy_from_slice(&value.to_le_bytes());
            parse(&data).unwrap()
        };
        let mut icons = Vec::new();
        let (command, icon) = with_union(0, 10000);
        assert!(apply(&mut icons, command, icon));
        assert_eq!(icons[0].version, 0, "on Add the shared bytes are the balloon timeout");
        let (command, icon) = with_union(4, 4);
        assert!(apply(&mut icons, command, icon));
        assert_eq!(icons[0].version, 4);
        let (command, icon) = with_union(1, 10000);
        assert!(apply(&mut icons, command, icon));
        assert_eq!(icons[0].version, 4, "Modify keeps the version");
        let (command, icon) = with_union(0, 10000);
        assert!(apply(&mut icons, command, icon));
        assert_eq!(icons[0].version, 4, "a repeated Add keeps the version");
    }

    fn put_units(data: &mut [u8], at: usize, text: &str) {
        for (i, unit) in text.encode_utf16().enumerate() {
            data[at + i * 2..at + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }

    fn state(command: u32, flags: u32, state: u32) -> Vec<u8> {
        let mut data = message(command, 5, 1, flags, "");
        data[TIP + 256..TIP + 260].copy_from_slice(&state.to_le_bytes());
        data[TIP + 260..TIP + 264].copy_from_slice(&1u32.to_le_bytes());
        data
    }

    #[test]
    fn parses_the_hidden_state() {
        let mut icons = Vec::new();
        let (command, icon) = parse(&state(0, NIF_STATE, 1)).unwrap();
        assert!(icon.hidden);
        assert!(apply(&mut icons, command, icon));
        let (command, icon) = parse(&state(1, NIF_STATE, 0)).unwrap();
        assert!(apply(&mut icons, command, icon));
        assert!(!icons[0].hidden);
        let (command, icon) = parse(&state(1, NIF_STATE, 1)).unwrap();
        assert!(apply(&mut icons, command, icon));
        assert!(icons[0].hidden);
        let (command, icon) = parse(&state(1, 0, 0)).unwrap();
        assert!(apply(&mut icons, command, icon));
        assert!(icons[0].hidden, "no NIF_STATE keeps the state");
    }

    #[test]
    fn parses_a_balloon() {
        let mut data = message(1, 5, 1, NIF_INFO, "");
        put_units(&mut data, TIP + 264, "Done");
        put_units(&mut data, VERSION + 4, "Backup");
        assert_eq!(parse(&data).unwrap().1.info, Some(("Backup".into(), "Done".into())));
        let mut data = message(1, 5, 1, 0, "");
        put_units(&mut data, TIP + 264, "Done");
        assert_eq!(parse(&data).unwrap().1.info, None);
        assert_eq!(parse(&message(1, 5, 1, NIF_INFO, "")).unwrap().1.info, None, "empty text is no balloon");
    }

    #[test]
    fn a_balloon_is_taken_once() {
        let mut icons = Vec::new();
        let mut data = message(0, 5, 1, NIF_INFO, "");
        put_units(&mut data, TIP + 264, "Done");
        put_units(&mut data, VERSION + 4, "Backup");
        let (command, icon) = parse(&data).unwrap();
        let key = (icon.window, icon.id, icon.guid);
        assert!(apply(&mut icons, command, icon));
        let (icon, title, text) = take_balloon(&mut icons, key.0, key.1, key.2).unwrap();
        assert_eq!((icon.window, title.as_str(), text.as_str()), (5, "Backup", "Done"));
        assert!(take_balloon(&mut icons, key.0, key.1, key.2).is_none(), "taken, so not sent again");
        let (command, icon) = parse(&message(1, 5, 1, 0, "")).unwrap();
        assert!(apply(&mut icons, command, icon));
        assert!(take_balloon(&mut icons, key.0, key.1, key.2).is_none(), "a change without NIF_INFO has none");
    }

    #[test]
    fn drop_dead_removes_icons_of_closed_windows() {
        let at = |window| TrayIcon { window, id: 1, ..Default::default() };
        let mut icons = vec![at(1), at(2)];
        assert!(drop_dead(&mut icons, |window| window == 2));
        assert_eq!(icons, [at(2)]);
        assert!(!drop_dead(&mut icons, |window| window == 2));
    }
}
