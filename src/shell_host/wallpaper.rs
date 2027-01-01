//! How a wallpaper picture is laid out on a monitor, from the registry's style pair.
use crate::work_area::{contain, cover, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

/// The style for the `WallpaperStyle` and `TileWallpaper` values of `HKCU\Control Panel\Desktop`;
/// anything unknown or missing is Fill, Windows' default.
pub fn style(wallpaper_style: &str, tile: &str) -> Style {
    match (wallpaper_style.trim(), tile.trim()) {
        ("0", "1") => Style::Tile,
        ("0", _) => Style::Center,
        ("2", _) => Style::Stretch,
        ("6", _) => Style::Fit,
        ("22", _) => Style::Span,
        _ => Style::Fill,
    }
}

/// Where the picture is drawn for `monitor` (the caller clips to the monitor). Tile returns
/// the monitor itself: the area a texture brush fills.
pub fn placements(style: Style, picture: (i32, i32), monitor: Rect, screen: Rect) -> Vec<Rect> {
    let (width, height) = picture;
    vec![match style {
        Style::Stretch | Style::Tile => monitor,
        Style::Center => {
            let left = monitor.left + (monitor.right - monitor.left - width) / 2;
            let top = monitor.top + (monitor.bottom - monitor.top - height) / 2;
            Rect { left, top, right: left + width, bottom: top + height }
        }
        Style::Fit => contain(picture, monitor),
        Style::Fill => cover(picture, monitor),
        Style::Span => cover(picture, screen),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_style_comes_from_the_registry_pair() {
        assert_eq!(style("10", "0"), Style::Fill);
        assert_eq!(style("6", "0"), Style::Fit);
        assert_eq!(style("2", "0"), Style::Stretch);
        assert_eq!(style("0", "0"), Style::Center);
        assert_eq!(style("22", "0"), Style::Span);
        assert_eq!(style("0", "1"), Style::Tile);
        assert_eq!(style("", ""), Style::Fill);
    }

    #[test]
    fn each_style_places_the_picture() {
        let m = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let screen = Rect { left: 0, top: 0, right: 3840, bottom: 1080 };
        assert_eq!(placements(Style::Stretch, (100, 100), m, screen), vec![m]);
        assert_eq!(placements(Style::Center, (100, 50), m, screen), vec![Rect { left: 910, top: 515, right: 1010, bottom: 565 }]);
        assert_eq!(placements(Style::Fit, (1000, 1000), m, screen), vec![Rect { left: 420, top: 0, right: 1500, bottom: 1080 }]);
        assert_eq!(placements(Style::Tile, (32, 32), m, screen), vec![m]);
        assert_eq!(placements(Style::Span, (3840, 1080), m, screen), vec![screen]);
    }
}
