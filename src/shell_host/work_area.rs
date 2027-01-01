//! Screen-edge arithmetic for app bars (probe P3): what part of a monitor bars leave free,
//! and where a new bar goes.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// Windows' `ABE_*` edge number (0 left, 1 top, 2 right, 3 bottom).
pub fn edge(abe: u32) -> Option<Edge> {
    [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom].get(abe as usize).copied()
}

/// An auto-hide bar: it owns one edge of one monitor and reserves no work area.
#[derive(Debug, Clone, Copy)]
pub struct AutoHide {
    pub window: u32,
    pub edge: Edge,
    pub monitor: Rect,
}

/// Claims (`on`) or releases an edge for `window`; false when another window holds the edge.
pub fn set_auto_hide(list: &mut Vec<AutoHide>, window: u32, edge: Edge, monitor: Rect, on: bool) -> bool {
    let holder = auto_hide_bar(list, edge, monitor);
    if holder != 0 && holder != window {
        return false;
    }
    list.retain(|bar| !(bar.edge == edge && bar.monitor == monitor));
    if on {
        list.push(AutoHide { window, edge, monitor });
    }
    true
}

/// The window holding `edge` of `monitor` as an auto-hide bar, or 0.
pub fn auto_hide_bar(list: &[AutoHide], edge: Edge, monitor: Rect) -> u32 {
    list.iter().find(|bar| bar.edge == edge && bar.monitor == monitor).map_or(0, |bar| bar.window)
}

/// The monitor minus each bar's thickness on its edge.
pub fn work_area(monitor: Rect, bars: &[(Edge, i32)]) -> Rect {
    let mut free = monitor;
    for &(edge, thickness) in bars {
        match edge {
            Edge::Left => free.left += thickness,
            Edge::Top => free.top += thickness,
            Edge::Right => free.right -= thickness,
            Edge::Bottom => free.bottom -= thickness,
        }
    }
    free
}

/// The edges and thicknesses of the bars `placed` on `monitor` (each bar is monitor, edge, thickness).
pub fn on_monitor(placed: &[(Rect, Edge, i32)], monitor: Rect) -> Vec<(Edge, i32)> {
    placed.iter().filter(|bar| bar.0 == monitor).map(|&(_, edge, thickness)| (edge, thickness)).collect()
}

/// The rect a new bar of `thickness` on `edge` gets, inside what the `taken` bars leave.
pub fn place(monitor: Rect, taken: &[(Edge, i32)], edge: Edge, thickness: i32) -> Rect {
    let free = work_area(monitor, taken);
    match edge {
        Edge::Left => Rect { right: free.left + thickness, ..free },
        Edge::Top => Rect { bottom: free.top + thickness, ..free },
        Edge::Right => Rect { left: free.right - thickness, ..free },
        Edge::Bottom => Rect { top: free.bottom - thickness, ..free },
    }
}

/// The monitor `window` covers completely; one spanning monitors counts on the first it covers (a maximized window leaves the bar's strip, so it does not).
pub fn full_screen_monitor(window: Rect, monitors: &[Rect]) -> Option<Rect> {
    monitors.iter().copied().find(|m| window.left <= m.left && window.top <= m.top && window.right >= m.right && window.bottom >= m.bottom)
}

/// The monitors to tell when full screen moves from `before` to `now`, and whether it started there.
pub fn full_screen_notices(before: Option<Rect>, now: Option<Rect>) -> Vec<(Rect, bool)> {
    if before == now {
        return Vec::new();
    }
    before.map(|m| (m, false)).into_iter().chain(now.map(|m| (m, true))).collect()
}

/// Where an image of `size` goes to cover `monitor` like Windows' "Fill" wallpaper: scaled
/// to the larger of the two ratios, centred, the overflow cropped evenly.
pub fn cover((width, height): (i32, i32), monitor: Rect) -> Rect {
    let (screen_width, screen_height) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    // Integer cross-multiplication picks the larger ratio without rounding.
    let (scaled_width, scaled_height) = if screen_width as i64 * height as i64 >= screen_height as i64 * width as i64 {
        (screen_width, (height as i64 * screen_width as i64 / width.max(1) as i64) as i32)
    } else {
        ((width as i64 * screen_height as i64 / height.max(1) as i64) as i32, screen_height)
    };
    let left = monitor.left + (screen_width - scaled_width) / 2;
    let top = monitor.top + (screen_height - scaled_height) / 2;
    Rect { left, top, right: left + scaled_width, bottom: top + scaled_height }
}

/// Where an image of `size` goes to fit inside `monitor` like Windows' "Fit" wallpaper: scaled
/// to the smaller of the two ratios and centred, the rest left as bars.
pub fn contain((width, height): (i32, i32), monitor: Rect) -> Rect {
    let (screen_width, screen_height) = (monitor.right - monitor.left, monitor.bottom - monitor.top);
    let (scaled_width, scaled_height) = if screen_width as i64 * height as i64 <= screen_height as i64 * width as i64 {
        (screen_width, (height as i64 * screen_width as i64 / width.max(1) as i64) as i32)
    } else {
        ((width as i64 * screen_height as i64 / height.max(1) as i64) as i32, screen_height)
    };
    let left = monitor.left + (screen_width - scaled_width) / 2;
    let top = monitor.top + (screen_height - scaled_height) / 2;
    Rect { left, top, right: left + scaled_width, bottom: top + scaled_height }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect { left, top, right, bottom }
    }
    const SCREEN: Rect = rect(0, 0, 1920, 1080);

    #[test]
    fn a_top_bar_takes_its_height() {
        assert_eq!(work_area(SCREEN, &[(Edge::Top, 30)]), rect(0, 30, 1920, 1080));
    }

    #[test]
    fn two_bars_stack() {
        assert_eq!(place(SCREEN, &[(Edge::Top, 30)], Edge::Top, 20), rect(0, 30, 1920, 50));
    }

    #[test]
    fn a_bar_only_shrinks_its_own_monitor() {
        let second = rect(1920, 0, 3840, 1080);
        let placed = [(SCREEN, Edge::Top, 30)];
        assert_eq!(work_area(SCREEN, &on_monitor(&placed, SCREEN)), rect(0, 30, 1920, 1080));
        assert_eq!(work_area(second, &on_monitor(&placed, second)), second);
    }

    #[test]
    fn cover_fills_the_monitor_and_crops_the_overflow_evenly() {
        // 1000x500 on 1920x1080: the height decides (x2.16), so 120 pixels overflow each side.
        assert_eq!(cover((1000, 500), SCREEN), rect(-120, 0, 2040, 1080));
        assert_eq!(cover((1000, 500), rect(1920, 0, 3840, 1080)), rect(1800, 0, 3960, 1080));
    }

    #[test]
    fn one_auto_hide_bar_per_edge_per_monitor() {
        let left = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let right = Rect { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let mut list = Vec::new();
        assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, true));
        assert!(!set_auto_hide(&mut list, 8, Edge::Bottom, left, true), "the edge is taken");
        assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, true), "the owner may claim it again");
        assert!(set_auto_hide(&mut list, 8, Edge::Bottom, right, true), "another monitor's edge is free");
        assert!(!set_auto_hide(&mut list, 8, Edge::Bottom, left, false), "only the owner may let go");
        assert_eq!(auto_hide_bar(&list, Edge::Bottom, left), 7);
        assert!(set_auto_hide(&mut list, 7, Edge::Bottom, left, false));
        assert_eq!(auto_hide_bar(&list, Edge::Bottom, left), 0);
    }

    #[test]
    fn a_window_is_full_screen_when_it_covers_its_monitor() {
        let a = rect(0, 0, 1920, 1080);
        let b = rect(1920, 0, 3840, 1080);
        assert_eq!(full_screen_monitor(a, &[a, b]), Some(a));
        assert_eq!(full_screen_monitor(rect(-8, -8, 1928, 1088), &[a, b]), Some(a));
        assert_eq!(full_screen_monitor(rect(0, 30, 1920, 1080), &[a, b]), None, "a maximized window is not full screen");
        assert_eq!(full_screen_monitor(b, &[a, b]), Some(b));
    }

    #[test]
    fn bars_hear_when_full_screen_starts_and_ends() {
        let a = rect(0, 0, 1920, 1080);
        let b = rect(1920, 0, 3840, 1080);
        assert_eq!(full_screen_notices(None, Some(a)), vec![(a, true)]);
        assert_eq!(full_screen_notices(Some(a), Some(b)), vec![(a, false), (b, true)]);
        assert_eq!(full_screen_notices(Some(a), None), vec![(a, false)]);
        assert!(full_screen_notices(Some(a), Some(a)).is_empty());
    }

    #[test]
    fn edges_follow_windows_numbers() {
        assert_eq!((edge(1), edge(3), edge(4)), (Some(Edge::Top), Some(Edge::Bottom), None));
    }

    #[test]
    fn contain_leaves_bars_and_survives_an_empty_picture() {
        assert_eq!(contain((1000, 1000), SCREEN), rect(420, 0, 1500, 1080));
        assert_eq!(contain((4000, 1000), SCREEN), rect(0, 300, 1920, 780));
        let _ = contain((0, 0), SCREEN);
    }
}
