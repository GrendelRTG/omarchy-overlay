//! Session-local binary tiling tree. Window identities never enter portable profiles.
use crate::layout::Rect;
#[derive(Clone, Debug)]
enum Node {
    Leaf(isize),
    Split {
        vertical: bool,
        ratio: f64,
        a: Box<Node>,
        b: Box<Node>,
    },
}
#[derive(Clone, Default, Debug)]
pub struct Tree {
    root: Option<Node>,
    /// Full-screen windows. They keep their place in the tree but take no room until they return.
    held: Vec<isize>,
}
impl Node {
    fn prune(self, keep: &impl Fn(isize) -> bool) -> Option<Self> {
        match self {
            Self::Leaf(key) => keep(key).then_some(Self::Leaf(key)),
            Self::Split {
                vertical,
                ratio,
                a,
                b,
            } => match (a.prune(keep), b.prune(keep)) {
                (Some(a), Some(b)) => Some(Self::Split {
                    vertical,
                    ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (a, b) => a.or(b),
            },
        }
    }
    fn minimum(&self, gap: i32) -> (i32, i32) {
        match self {
            Self::Leaf(_) => (240, 140),
            Self::Split { vertical, a, b, .. } => {
                let (aw, ah) = a.minimum(gap);
                let (bw, bh) = b.minimum(gap);
                if *vertical {
                    (aw + bw + gap, ah.max(bh))
                } else {
                    (aw.max(bw), ah + bh + gap)
                }
            }
        }
    }
    fn render(&self, area: Rect, gap: i32, out: &mut Vec<(isize, Rect)>) -> bool {
        match self {
            Self::Leaf(key) => {
                out.push((*key, area));
                true
            }
            Self::Split {
                vertical,
                ratio,
                a,
                b,
            } => {
                let (amin, bmin, length) = if *vertical {
                    (a.minimum(gap).0, b.minimum(gap).0, area.w)
                } else {
                    (a.minimum(gap).1, b.minimum(gap).1, area.h)
                };
                let available = length - gap;
                if available < amin + bmin {
                    return false;
                }
                let cut = ((available as f64 * ratio).round() as i32).clamp(amin, available - bmin);
                let mut left = area;
                let mut right = area;
                if *vertical {
                    left.w = cut;
                    right.x += cut + gap;
                    right.w = available - cut;
                } else {
                    left.h = cut;
                    right.y += cut + gap;
                    right.h = available - cut;
                }
                a.render(left, gap, out) && b.render(right, gap, out)
            }
        }
    }
    fn insert(&mut self, target: isize, key: isize, vertical: bool) -> bool {
        match self {
            Self::Leaf(old) if *old == target => {
                *self = Self::Split {
                    vertical,
                    ratio: 0.5,
                    a: Box::new(Self::Leaf(*old)),
                    b: Box::new(Self::Leaf(key)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { a, b, .. } => {
                a.insert(target, key, vertical) || b.insert(target, key, vertical)
            }
        }
    }
    fn contains(&self, key: isize) -> bool {
        self.any(&|k| k == key)
    }
    fn any(&self, test: &impl Fn(isize) -> bool) -> bool {
        match self {
            Self::Leaf(key) => test(*key),
            Self::Split { a, b, .. } => a.any(test) || b.any(test),
        }
    }
    fn first(&self) -> isize {
        match self {
            Self::Leaf(key) => *key,
            Self::Split { a, .. } => a.first(),
        }
    }
    /// Changes the split the user sees beside `key`, so a split whose other side only holds
    /// full-screen windows is passed over.
    fn parent_change(&mut self, key: isize, flip: bool, delta: f64, held: &[isize]) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split {
                vertical,
                ratio,
                a,
                b,
            } => {
                if a.contains(key) && a.parent_change(key, flip, delta, held)
                    || b.contains(key) && b.parent_change(key, flip, delta, held)
                {
                    return true;
                }
                let others = |node: &Self| node.any(&|k| k != key && !held.contains(&k));
                if a.contains(key) && !others(a) && others(b)
                    || b.contains(key) && !others(b) && others(a)
                {
                    if flip {
                        *vertical = !*vertical;
                    } else {
                        *ratio = (*ratio + delta).clamp(0.1, 0.9);
                    }
                    true
                } else {
                    false
                }
            }
        }
    }
    fn swap(&mut self, x: isize, y: isize) {
        match self {
            Self::Leaf(k) => {
                if *k == x {
                    *k = y;
                } else if *k == y {
                    *k = x;
                }
            }
            Self::Split { a, b, .. } => {
                a.swap(x, y);
                b.swap(x, y);
            }
        }
    }
    fn adopt(&mut self, rects: &[(isize, Rect)]) -> Option<Rect> {
        match self {
            Self::Leaf(k) => rects.iter().find(|(key, _)| key == k).map(|(_, r)| *r),
            Self::Split {
                vertical,
                ratio,
                a,
                b,
            } => {
                // A side with only full-screen windows has no rectangle; the ratio waits for it.
                let (x, y) = match (a.adopt(rects), b.adopt(rects)) {
                    (Some(x), Some(y)) => (x, y),
                    (x, y) => return x.or(y),
                };
                *ratio = if *vertical {
                    x.w as f64 / (x.w + y.w) as f64
                } else {
                    x.h as f64 / (x.h + y.h) as f64
                };
                Some(Rect {
                    x: x.x.min(y.x),
                    y: x.y.min(y.y),
                    w: (x.x + x.w).max(y.x + y.w) - x.x.min(y.x),
                    h: (x.y + x.h).max(y.y + y.h) - x.y.min(y.y),
                })
            }
        }
    }
}
impl Tree {
    fn visible(&self) -> Option<Node> {
        self.root.clone()?.prune(&|key| !self.held.contains(&key))
    }
    pub fn holds_any(&self, keys: impl IntoIterator<Item = isize>) -> bool {
        let root = self.root.as_ref();
        keys.into_iter().any(|key| root.is_some_and(|node| node.contains(key)))
    }
    pub fn rects(&self, area: Rect, gap: i32) -> Vec<(isize, Rect)> {
        let Some(inner) = crate::layout::tile(area, 1, gap, 0.5).first().copied() else {
            return vec![];
        };
        let mut out = vec![];
        if let Some(root) = self.visible() {
            if !root.render(inner, gap, &mut out) {
                return vec![];
            }
        }
        out
    }
    fn fits(&self, area: Rect, gap: i32) -> bool {
        self.visible().is_none() || !self.rects(area, gap).is_empty()
    }
    /// `keys` are the windows to tile. `held` are the full-screen ones, which keep their place.
    pub fn sync(&mut self, keys: &[isize], held: &[isize], focus: Option<isize>, area: Rect, gap: i32) {
        let returned = std::mem::take(&mut self.held);
        self.root = self
            .root
            .take()
            .and_then(|node| node.prune(&|key| keys.contains(&key) || held.contains(&key)));
        self.held = held.iter().copied().filter(|key| !keys.contains(key)).collect();
        // Windows opened meanwhile may have left no room in a returning window's old place;
        // it then enters like a new one.
        if !self.fits(area, gap) {
            self.root = self.root.take().and_then(|node| node.prune(&|key| !returned.contains(&key)));
        }
        // If the work area shrank, rebuild rather than overlap windows or invent tiny panes.
        if !self.fits(area, gap) {
            self.root = None;
        }
        for &key in keys {
            if self.root.as_ref().is_some_and(|node| node.contains(key)) {
                continue;
            }
            let Some(root) = &self.root else {
                self.root = Some(Node::Leaf(key));
                continue;
            };
            let mut candidates = self.rects(area, gap);
            if self.visible().is_none() {
                // Every window here is full screen: the new one takes the other half of its tile.
                candidates.push((root.first(), area));
            }
            let focus = focus
                .filter(|key| candidates.iter().any(|(k, _)| k == key))
                .or_else(|| candidates.last().map(|(k, _)| *k));
            candidates.sort_by_key(|(k, r)| {
                (
                    Some(*k) != focus,
                    std::cmp::Reverse(i64::from(r.w) * i64::from(r.h)),
                )
            });
            for (target, r) in candidates {
                let vertical = if r.w >= r.h && r.w >= 480 + gap {
                    true
                } else if r.h >= 280 + gap {
                    false
                } else if r.w >= 480 + gap {
                    true
                } else {
                    continue;
                };
                self.root.as_mut().unwrap().insert(target, key, vertical);
                break;
            }
        }
    }
    pub fn change(&mut self, key: isize, flip: bool, delta: f64, area: Rect, gap: i32) -> bool {
        let mut next = self.clone();
        if !next
            .root
            .as_mut()
            .is_some_and(|node| node.parent_change(key, flip, delta, &self.held))
            || next.rects(area, gap).is_empty()
        {
            return false;
        }
        *self = next;
        true
    }
    pub fn swap(&mut self, x: isize, y: isize) {
        if let Some(root) = &mut self.root {
            root.swap(x, y);
        }
    }
    pub fn adopt(&mut self, rects: &[(isize, Rect)]) {
        if let Some(root) = &mut self.root {
            root.adopt(rects);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn area() -> Rect {
        Rect {
            x: -1920,
            y: 40,
            w: 1920,
            h: 1040,
        }
    }
    #[test]
    fn splits_focused_pane_retains_siblings_and_collapses_closed_windows() {
        let mut t = Tree::default();
        t.sync(&[1, 2], &[], None, area(), 10);
        let first = t.rects(area(), 10);
        t.sync(&[1, 2, 3], &[], Some(2), area(), 10);
        let r = t.rects(area(), 10);
        assert_eq!(r[0], first[0]);
        assert_eq!(r.len(), 3);
        assert_eq!(r[1].1.x, r[2].1.x);
        assert!(r[2].1.y > r[1].1.y);
        t.sync(&[1, 2], &[], None, area(), 10);
        assert_eq!(t.rects(area(), 10), first);
    }
    #[test]
    fn flip_ratios_mouse_sizes_and_swaps_are_retained() {
        let mut t = Tree::default();
        t.sync(&[1, 2], &[], None, area(), 10);
        assert!(t.change(1, true, 0., area(), 10));
        let r = t.rects(area(), 10);
        assert_eq!(r[0].1.x, r[1].1.x);
        assert!(t.change(1, false, 0.1, area(), 10));
        assert!(t.rects(area(), 10)[0].1.h > r[0].1.h);
        t.swap(1, 2);
        assert_eq!(t.rects(area(), 10)[0].0, 2);
        let mut resized = t.rects(area(), 10);
        resized[0].1.h += 30;
        resized[1].1.y += 30;
        resized[1].1.h -= 30;
        t.adopt(&resized);
        assert_eq!(t.rects(area(), 10), resized);
    }
    #[test]
    fn overflow_remains_outside_tree_and_small_screens_do_not_overlap() {
        let mut t = Tree::default();
        let small = Rect {
            x: 0,
            y: 0,
            w: 600,
            h: 400,
        };
        t.sync(&(1..=30).collect::<Vec<_>>(), &[], None, small, 10);
        let r = t.rects(small, 10);
        assert!(r.len() < 30);
        for (_, r) in r {
            assert!(r.w >= 240 && r.h >= 140);
        }
    }
    /// Windows 1 and 2 side by side, with 3 opened while `focus` was in front.
    fn three(focus: isize) -> Tree {
        let mut t = Tree::default();
        t.sync(&[1, 2], &[], None, area(), 10);
        t.sync(&[1, 2, 3], &[], Some(focus), area(), 10);
        t
    }
    #[test]
    fn a_window_back_from_full_screen_gets_its_own_tile() {
        for focus in [1, 2] {
            for full in [1, 2, 3] {
                let mut t = three(focus);
                let before = t.rects(area(), 10);
                let rest: Vec<_> = [1, 2, 3].into_iter().filter(|k| *k != full).collect();
                t.sync(&rest, &[full], Some(full), area(), 10);
                assert_eq!(t.rects(area(), 10).len(), 2, "the others fill the screen");
                assert!(t.rects(area(), 10).iter().all(|(k, _)| *k != full));
                // The order the windows are listed in does not matter.
                t.sync(&[rest[0], rest[1], full], &[], Some(full), area(), 10);
                assert_eq!(t.rects(area(), 10), before, "focus {focus}, full screen {full}");
            }
        }
    }
    #[test]
    fn a_window_closed_while_full_screen_gives_up_its_place() {
        let mut t = three(1);
        t.sync(&[1, 2], &[3], None, area(), 10);
        t.sync(&[1, 2], &[], None, area(), 10);
        assert!(!t.holds_any([3]));
        assert_eq!(t.rects(area(), 10).len(), 2);
    }
    #[test]
    fn a_window_opened_beside_only_full_screen_ones_is_tiled() {
        let mut t = Tree::default();
        t.sync(&[1], &[], None, area(), 10);
        t.sync(&[2], &[1], Some(1), area(), 10);
        assert_eq!(t.rects(area(), 10).len(), 1);
        t.sync(&[1, 2], &[], Some(1), area(), 10);
        let r = t.rects(area(), 10);
        assert_eq!((r[0].0, r[1].0), (1, 2));
        assert!(r[0].1.x < r[1].1.x);
    }
    #[test]
    fn a_return_that_no_longer_fits_moves_only_the_returning_window() {
        // 840 wide holds three columns of 240 and no more.
        let narrow = Rect { x: 0, y: 0, w: 840, h: 200 };
        let wide = Rect { x: 0, y: 0, w: 1200, h: 200 };
        let mut t = Tree::default();
        t.sync(&[1, 2, 3, 4], &[], None, wide, 10);
        assert_eq!(t.rects(wide, 10).len(), 4);
        t.sync(&[1, 2, 3], &[4], None, narrow, 10);
        let before = t.rects(narrow, 10);
        assert_eq!(before.len(), 3);
        t.sync(&[1, 2, 3, 4], &[], None, narrow, 10);
        assert_eq!(t.rects(narrow, 10), before);
    }
    #[test]
    fn resizing_and_flipping_beside_a_full_screen_window_change_the_split_on_screen() {
        // 2 and 3 share the right half. With 3 full screen, 2 sits directly beside 1.
        let mut t = three(2);
        let before = t.rects(area(), 10);
        t.sync(&[1, 2], &[3], None, area(), 10);
        assert!(t.change(2, false, 0.1, area(), 10));
        let mut r = t.rects(area(), 10);
        assert!(r[0].1.w > before[0].1.w);
        r[0].1.w += 30;
        r[1].1.x += 30;
        r[1].1.w -= 30;
        t.adopt(&r);
        assert_eq!(t.rects(area(), 10), r);
        t.sync(&[1, 2, 3], &[], None, area(), 10);
        let after = t.rects(area(), 10);
        assert_eq!(after[0], r[0], "1 keeps its new width");
        assert_eq!(after[1].1.h, before[1].1.h, "2 and 3 still share the height as before");
        assert_eq!(after[1].1.x, after[2].1.x);
    }
}
