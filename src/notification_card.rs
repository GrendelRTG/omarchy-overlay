//! Shell mode's notification card, drawn by the overlay because Explorer, which draws
//! Windows' own toasts, is not running. New toasts show for six seconds without taking
//! the focus; the list stays until Esc or a click elsewhere. It sits at the top right of
//! the primary monitor's work area, under the bar, in the bar's colours and font.
use super::*;
use crate::notifications::{aumid_matches, balloon_toast, drop_balloon, merge_card, push_balloon, Request, Source, Toast, CARD_ROWS};
use crate::tray_list::{Balloon, TrayEntry};
use std::sync::mpsc::Sender;

const CLASS: &str = "OmarchyOverlay.NotificationCard";
const HIDE_TIMER: usize = 1;
/// Logical pixels at 96 DPI.
const WIDTH: i32 = 360;
const GAP: i32 = 8;
const PAD: i32 = 10;
/// Width of the × that dismisses a toast.
const CLOSE: i32 = 36;
const DENIED: &str = "Notification access is off for apps. Turn it on under Privacy → Notifications in Settings (needs Explorer).";

enum Row {
    Toast(Toast),
    More(usize),
    ClearAll,
    Note(&'static str),
}
struct Card {
    hwnd: HWND,
    rows: Vec<Row>,
    /// The oldest rows left out so the card fits the work area; they sit before the last row.
    hidden: Vec<Row>,
    /// The list (focused, stays open) rather than new toasts (not focused, timed).
    list: bool,
    dpi: i32,
    /// Height of one text line in the bar's font, in pixels.
    line: i32,
}
thread_local! {
    static CARD: RefCell<Option<Card>> = const { RefCell::new(None) };
    /// Tray balloons, newest first, kept in memory only for the list.
    static BALLOONS: RefCell<Vec<Toast>> = const { RefCell::new(Vec::new()) };
    /// The toasts the list last showed, for a balloon that arrives while it is open.
    static LISTED: RefCell<Vec<Toast>> = const { RefCell::new(Vec::new()) };
    static REQUESTS: RefCell<Option<Sender<Request>>> = const { RefCell::new(None) };
}

/// Where the card's × and "Clear all" send their requests: the notification thread.
pub unsafe fn connect(requests: Sender<Request>) {
    REQUESTS.with_borrow_mut(|slot| *slot = Some(requests));
}
fn send(request: Request) {
    REQUESTS.with_borrow(|slot| {
        if let Some(requests) = slot {
            let _ = requests.send(request);
        }
    });
}

/// New toasts, newest first, and how many more arrived than are shown. A card of new
/// toasts still on screen takes them in, so a burst split across polls keeps its count.
pub unsafe fn show_new(toasts: &[Toast], more: usize) {
    if toasts.is_empty() {
        return;
    }
    // (list open, the toasts and "+N" on a visible card of new toasts)
    let (list_open, shown, shown_more) = CARD.with_borrow(|card| match card {
        Some(c) if IsWindowVisible(c.hwnd) != 0 => {
            let shown = c.rows.iter().filter_map(|r| if let Row::Toast(t) = r { Some(t.clone()) } else { None }).collect();
            let more = c.rows.iter().map(|r| if let Row::More(n) = r { *n } else { 0 }).sum();
            (c.list, shown, more)
        }
        _ => (false, vec![], 0),
    });
    // An open list is left alone; it already has every toast.
    if list_open {
        return;
    }
    let (toasts, more) = merge_card(&shown, shown_more, toasts, more, CARD_ROWS);
    let mut rows: Vec<Row> = toasts.into_iter().map(Row::Toast).collect();
    if more > 0 {
        rows.push(Row::More(more));
    }
    show(rows, false);
}
/// A tray balloon: kept for the list and shown as one new row.
pub unsafe fn show_balloon(balloon: Balloon) {
    let row = balloon_toast(balloon);
    BALLOONS.with_borrow_mut(|list| push_balloon(list, row.clone()));
    if list_open() {
        let toasts = LISTED.with_borrow(|t| t.clone());
        show_list(&toasts);
    } else {
        show_new(&[row], 0);
    }
}
fn list_open() -> bool {
    CARD.with_borrow(|card| card.as_ref().is_some_and(|c| c.list && unsafe { IsWindowVisible(c.hwnd) } != 0))
}
/// Opens the list now, and asks for a fresh history that `refresh_list` then shows.
pub unsafe fn open_list(toasts: &[Toast]) {
    show_list(toasts);
    send(Request::List);
}
/// An open list takes in a new history; a closed one stays closed.
pub unsafe fn refresh_list(toasts: &[Toast]) {
    if list_open() {
        show_list(toasts);
    }
}
/// Every balloon, then every toast, each newest first, ending with "Clear all".
unsafe fn show_list(toasts: &[Toast]) {
    LISTED.with_borrow_mut(|t| *t = toasts.to_vec());
    let balloons = BALLOONS.with_borrow(|list| list.clone());
    let mut rows: Vec<Row> = balloons.into_iter().chain(toasts.iter().cloned()).map(Row::Toast).collect();
    rows.push(if rows.is_empty() { Row::Note("No notifications") } else { Row::ClearAll });
    show(rows, true);
}
/// The user has not let apps read notifications.
pub unsafe fn show_denied() {
    show(vec![Row::Note(DENIED)], false);
}

unsafe fn window() -> HWND {
    if let Some(hwnd) = CARD.with_borrow(|card| card.as_ref().map(|c| c.hwnd)) {
        return hwnd;
    }
    let name = wide(CLASS);
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_HAND),
        lpszClassName: name.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&class);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        name.as_ptr(),
        wide("Omarchy Overlay notifications").as_ptr(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
    if hwnd.is_null() {
        log("Notifications: could not create the card window.");
    } else {
        crate::desktops::follow(hwnd);
    }
    hwnd
}
fn row_height(row: &Row, line: i32, pad: i32) -> i32 {
    match row {
        Row::Toast(_) => 3 * line + 2 * pad,
        Row::Note(_) => 4 * line + 2 * pad,
        Row::More(_) | Row::ClearAll => line + 2 * pad,
    }
}
/// How many leading rows of `heights` fit in `max` pixels together with the last row, which is
/// always kept (the history's "Clear all"); the rows between are the oldest and are dropped.
fn leading_rows_that_fit(heights: &[i32], max: i32) -> usize {
    let Some((last, rest)) = heights.split_last() else {
        return 0;
    };
    let mut used = *last;
    rest.iter().take_while(|h| {
        used += **h;
        used <= max
    }).count()
}
unsafe fn show(mut rows: Vec<Row>, list: bool) {
    let hwnd = window();
    if hwnd.is_null() {
        return;
    }
    let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) == 0 {
        return;
    }
    let (mut dpi, mut unused) = (96u32, 96u32);
    GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
    let dpi = dpi.max(96) as i32;
    let unit = |v: i32| v * dpi / 96;
    // The line height comes from the bar's font, so a larger bar font gets taller rows.
    let font = bar::font(dpi as u32);
    let dc = GetDC(null_mut());
    let old = SelectObject(dc, font as HGDIOBJ);
    let mut metrics: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut metrics);
    SelectObject(dc, old);
    ReleaseDC(null_mut(), dc);
    DeleteObject(font as HGDIOBJ);
    let line = metrics.tmHeight.max(unit(14));
    let heights: Vec<i32> = rows.iter().map(|r| row_height(r, line, unit(PAD))).collect();
    let keep = leading_rows_that_fit(&heights, info.rcWork.bottom - info.rcWork.top - 2 * unit(GAP));
    let hidden: Vec<Row> = if keep + 1 < rows.len() { rows.drain(keep..rows.len() - 1).collect() } else { Vec::new() };
    let height: i32 = rows.iter().map(|r| row_height(r, line, unit(PAD))).sum();
    let width = unit(WIDTH);
    CARD.with_borrow_mut(|card| *card = Some(Card { hwnd, rows, hidden, list, dpi, line }));
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        info.rcWork.right - width - unit(GAP),
        info.rcWork.top + unit(GAP),
        width,
        height,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    InvalidateRect(hwnd, null(), 0);
    if list {
        KillTimer(hwnd, HIDE_TIMER);
        // Focused, so Esc reaches it and a click elsewhere closes it.
        SetForegroundWindow(hwnd);
    } else {
        SetTimer(hwnd, HIDE_TIMER, 6000, None);
    }
}
unsafe fn hide(hwnd: HWND) {
    KillTimer(hwnd, HIDE_TIMER);
    ShowWindow(hwnd, SW_HIDE);
}
unsafe fn paint(card: &Card) {
    let p = theme::current();
    let mut ps: PAINTSTRUCT = zeroed();
    let screen = BeginPaint(card.hwnd, &mut ps);
    let mut r: RECT = zeroed();
    GetClientRect(card.hwnd, &mut r);
    let dc = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, r.right.max(1), r.bottom.max(1));
    let old_bitmap = SelectObject(dc, bitmap as HGDIOBJ);
    SetDCBrushColor(dc, p.background);
    FillRect(dc, &r, GetStockObject(DC_BRUSH) as HBRUSH);
    let font = bar::font(card.dpi as u32);
    let old_font = SelectObject(dc, font as HGDIOBJ);
    SetBkMode(dc, TRANSPARENT as i32);
    let unit = |v: i32| v * card.dpi / 96;
    let (pad, line) = (unit(PAD), card.line);
    let draw = |text: &str, color: u32, mut area: RECT, format: u32| {
        let text = wide(text);
        SetTextColor(dc, color);
        DrawTextW(dc, text.as_ptr(), (text.len() - 1) as i32, &mut area, format | DT_NOPREFIX);
    };
    let single = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
    let mut top = 0;
    for (index, row) in card.rows.iter().enumerate() {
        let height = row_height(row, line, pad);
        if index > 0 {
            SetDCBrushColor(dc, p.border);
            FillRect(dc, &RECT { left: pad, top, right: r.right - pad, bottom: top + 1 }, GetStockObject(DC_BRUSH) as HBRUSH);
        }
        let text_line = |n: i32, right: i32| RECT { left: pad, top: top + pad + n * line, right, bottom: top + pad + (n + 1) * line };
        match row {
            Row::Toast(toast) => {
                let right = r.right - unit(CLOSE);
                draw(&toast.app, p.muted, text_line(0, right), single);
                draw(&toast.title, p.text, text_line(1, right), single);
                draw(&toast.body.replace('\n', " "), p.muted, text_line(2, right), single);
                let close = RECT { left: right, top, right: r.right, bottom: top + height };
                draw("×", p.muted, close, single | DT_CENTER);
            }
            Row::More(count) => draw(&format!("+{count} more"), p.muted, text_line(0, r.right - pad), single),
            Row::ClearAll => draw("Clear all", p.accent, text_line(0, r.right - pad), single),
            Row::Note(text) => {
                let area = RECT { bottom: top + height - pad, ..text_line(0, r.right - pad) };
                draw(text, p.text, area, DT_WORDBREAK | DT_END_ELLIPSIS);
            }
        }
        top += height;
    }
    SetDCBrushColor(dc, p.border);
    FrameRect(dc, &r, GetStockObject(DC_BRUSH) as HBRUSH);
    BitBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old_font);
    DeleteObject(font as HGDIOBJ);
    SelectObject(dc, old_bitmap);
    DeleteObject(bitmap as HGDIOBJ);
    DeleteDC(dc);
    EndPaint(card.hwnd, &ps);
}
/// Brings forward the app's window: the one whose AppUserModelID is the toast's, or
/// whose exe the toast's ID names. Nothing happens when no window matches.
unsafe fn focus_app(aumid: &str) {
    let found = tasks::collect().into_iter().find(|task| {
        native_status::window_app(task.hwnd).0.is_some_and(|id| id.eq_ignore_ascii_case(aumid))
            || process_path(task.hwnd)
                .and_then(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
                .is_some_and(|stem| aumid_matches(aumid, &stem))
    });
    if let Some(task) = found {
        tasks::activate(&task, false);
    }
}
/// A click at `(x, y)`: the × dismisses its toast, the rest of a toast row brings its app
/// forward, "Clear all" clears the history; every click but a × closes the card.
unsafe fn click(hwnd: HWND, x: i32, y: i32) {
    enum Action {
        Remove(usize, Toast),
        Focus(String),
        Balloon(TrayEntry),
        ClearAll,
        Hide,
    }
    let action = CARD.with_borrow(|card| {
        let card = card.as_ref()?;
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let pad = PAD * card.dpi / 96;
        let mut top = 0;
        for (index, row) in card.rows.iter().enumerate() {
            top += row_height(row, card.line, pad);
            if y < top {
                return Some(match row {
                    Row::Toast(t) if x >= r.right - CLOSE * card.dpi / 96 => Action::Remove(index, t.clone()),
                    Row::Toast(Toast { source: Source::Balloon(entry), .. }) => Action::Balloon(entry.clone()),
                    Row::Toast(t) => Action::Focus(t.aumid.clone()),
                    Row::ClearAll => Action::ClearAll,
                    Row::More(_) | Row::Note(_) => Action::Hide,
                });
            }
        }
        None
    });
    match action {
        Some(Action::Remove(index, toast)) => {
            match toast.source {
                Source::Toast(id) => send(Request::Remove(id)),
                Source::Balloon(_) => {
                    BALLOONS.with_borrow_mut(|list| drop_balloon(list, &toast));
                }
            }
            let taken = CARD.with_borrow_mut(|card| card.as_mut().map(|c| (std::mem::take(&mut c.rows), std::mem::take(&mut c.hidden), c.list)));
            let Some((mut rows, hidden, list)) = taken else {
                return;
            };
            rows.remove(index);
            // Put the hidden rows back so an older one takes the removed row's place.
            let last = rows.len().saturating_sub(1);
            rows.splice(last..last, hidden);
            if rows.iter().any(|row| matches!(row, Row::Toast(_))) {
                show(rows, list);
            } else {
                hide(hwnd);
            }
        }
        Some(Action::Focus(aumid)) => {
            hide(hwnd);
            focus_app(&aumid);
        }
        Some(Action::Balloon(entry)) => {
            hide(hwnd);
            shell_tray::balloon_click(&entry);
        }
        Some(Action::ClearAll) => {
            send(Request::ClearAll);
            BALLOONS.with_borrow_mut(Vec::clear);
            hide(hwnd);
        }
        Some(Action::Hide) | None => hide(hwnd),
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let painted = CARD.with(|cell| match cell.try_borrow().ok().as_ref().and_then(|c| c.as_ref()) {
                Some(card) => {
                    paint(card);
                    true
                }
                None => false,
            });
            if painted {
                return 0;
            }
        }
        // New toasts never take the focus from the app being used.
        WM_MOUSEACTIVATE if !CARD.with_borrow(|card| card.as_ref().is_some_and(|c| c.list)) => {
            return MA_NOACTIVATE as isize;
        }
        WM_LBUTTONUP => {
            click(hwnd, (l & 0xffff) as i16 as i32, ((l >> 16) & 0xffff) as i16 as i32);
            return 0;
        }
        WM_TIMER if w == HIDE_TIMER => {
            hide(hwnd);
            return 0;
        }
        WM_KEYDOWN if w as u16 == VK_ESCAPE => {
            hide(hwnd);
            return 0;
        }
        // The list closes on a click elsewhere.
        WM_ACTIVATE
            if (w & 0xffff) as u32 == WA_INACTIVE && CARD.with_borrow(|card| card.as_ref().is_some_and(|c| c.list)) =>
        {
            hide(hwnd);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}

#[cfg(test)]
mod tests {
    use super::leading_rows_that_fit;

    #[test]
    fn keeps_the_newest_rows_and_the_last_one() {
        assert_eq!(leading_rows_that_fit(&[10, 10, 10, 5], 100), 3, "all fit");
        assert_eq!(leading_rows_that_fit(&[10, 10, 10, 5], 25), 2, "the last row's 5 is reserved");
        assert_eq!(leading_rows_that_fit(&[10, 10, 10, 5], 4), 0, "even the last row alone is kept");
        assert_eq!(leading_rows_that_fit(&[5], 1), 0);
        assert_eq!(leading_rows_that_fit(&[], 1), 0);
    }
}
