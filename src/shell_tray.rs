//! Shell mode's tray icons: the list the shell host sends, the clicks passed on to the
//! icons' apps and the menu of the icons that do not fit on the bar.
use super::*;
use crate::tray_list::{encode_click, overflow_click, trusted_sender, ClickKind, TrayEntry, CLICK, REQUEST};

thread_local! {
    static ENTRIES: RefCell<Vec<TrayEntry>> = const { RefCell::new(Vec::new()) };
    /// Senders whose tray messages were refused, so each is logged once.
    static REFUSED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// The open "+N" menu and the item a right button was released on.
    static OVERFLOW: std::cell::Cell<(HMENU, Option<usize>)> = const { std::cell::Cell::new((null_mut(), None)) };
}

/// Whether a tray list or balloon whose `wParam` is `sender` came from the host.
pub unsafe fn from_host(sender: HWND) -> bool {
    let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
    let mut pid = 0;
    GetWindowThreadProcessId(sender, &mut pid);
    if trusted_sender(sender as usize, tray as usize, pid, GetCurrentProcessId()) {
        return true;
    }
    if REFUSED.with_borrow_mut(|refused| refused.insert(sender as usize)) {
        log(&format!("tray: refused a tray message from window {sender:?} (process {pid}); the tray window is {tray:?}"));
    }
    false
}

/// Keeps the host's list and repaints the bar, which builds its tray items from it.
pub unsafe fn set(entries: Vec<TrayEntry>) {
    ENTRIES.with_borrow_mut(|list| *list = entries);
    bar::redraw();
}

pub fn entries() -> Vec<TrayEntry> {
    ENTRIES.with_borrow(|list| list.clone())
}

/// The entry an inline tray icon's bar action stands for.
pub fn entry_for(action: usize) -> Option<TrayEntry> {
    let index = crate::bar_model::tray_index(action)?;
    ENTRIES.with_borrow(|list| list.get(index).cloned())
}

/// Asks the host to send the list again; under Explorer there is no host to ask.
pub unsafe fn request() {
    if !crate::binds::shell_mode() {
        return;
    }
    let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
    if !tray.is_null() {
        PostMessageW(tray, RegisterWindowMessageW(wide(REQUEST).as_ptr()), 0, 0);
    }
}

/// Passes a click on the icon to its app, left or right.
pub unsafe fn click(entry: &TrayEntry, right: bool) {
    ask_host(entry, if right { ClickKind::Right } else { ClickKind::Left });
}

/// Tells the icon's app its balloon was clicked.
pub unsafe fn balloon_click(entry: &TrayEntry) {
    ask_host(entry, ClickKind::Balloon);
}

/// Asks the host to post the click. Only the icon's key (window, ID, callback) goes: the list may be forged, so the
/// overlay (maybe elevated) never posts to a window or callback from it; the host uses its own records.
unsafe fn ask_host(entry: &TrayEntry, kind: ClickKind) {
    let host = host_requests();
    if host.is_null() {
        log("tray: no shell host to pass the click to");
        return;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(host, &mut pid);
    // The host lets the app take the foreground in turn; it can only pass on what it was given.
    AllowSetForegroundWindow(pid);
    let data = encode_click(entry.window, entry.id, entry.callback, kind);
    let copy = COPYDATASTRUCT { dwData: CLICK, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
    let mut result = 0;
    if SendMessageTimeoutW(host, WM_COPYDATA, 0, &copy as *const _ as LPARAM, SMTO_ABORTIFHUNG, 500, &mut result) == 0 {
        log("tray: the shell host did not answer a click");
    }
}

/// Lists `entries` by the first line of each tip; the item clicked gets that click, left
/// or right, as its inline icon would.
pub unsafe fn overflow_menu(owner: HWND, entries: &[TrayEntry], at: POINT) {
    let menu = CreatePopupMenu();
    for (index, entry) in entries.iter().enumerate() {
        let line = entry.tip.lines().next().unwrap_or_default();
        let label = if line.is_empty() { "Tray icon".into() } else { line.replace('&', "&&") };
        AppendMenuW(menu, MF_STRING, index + 1, wide(&label).as_ptr());
    }
    OVERFLOW.set((menu, None));
    SetForegroundWindow(owner);
    // Without TPM_RIGHTBUTTON the right button does not choose; WM_MENURBUTTONUP reports it.
    let chosen = TrackPopupMenu(menu, TPM_RETURNCMD, at.x, at.y, 0, owner, null());
    let (_, right_item) = OVERFLOW.replace((null_mut(), None));
    DestroyMenu(menu);
    PostMessageW(owner, WM_NULL, 0, 0);
    if let Some((index, right)) = overflow_click(chosen as usize, right_item) {
        if let Some(entry) = entries.get(index) {
            click(entry, right);
        }
    }
}

/// The owner's `WM_MENURBUTTONUP`: a right button released on an item of the open "+N"
/// menu closes it, and `overflow_menu` passes a right click to that item's app.
pub unsafe fn menu_right_button(item: usize, menu: HMENU) {
    let (open, _) = OVERFLOW.get();
    if !open.is_null() && open == menu {
        OVERFLOW.set((open, Some(item)));
        EndMenu();
    }
}
