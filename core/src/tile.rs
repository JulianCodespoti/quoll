//! Which window goes where: Hyprland's dwindle layout and its tab groups. No Windows calls here.

use crate::gfx::Rect;
use std::collections::HashMap;

/// A window handle; to the layout just a number.
pub type Key = isize;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

impl Side {
    pub fn parse(s: &str) -> Option<Side> {
        Some(match s {
            "left" => Side::Left,
            "right" => Side::Right,
            "up" => Side::Up,
            "down" => Side::Down,
            _ => return None,
        })
    }
    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gaps {
    /// Around each window, so that two windows are twice this apart.
    pub inner: i32,
    /// Between windows and the edge of the screen.
    pub outer: i32,
    pub border: i32,
    /// Height of the tabs above a group, with the space below them.
    pub tabs: i32,
}

/// One place in the layout. It holds one window, or several behind tabs.
#[derive(Clone, Default, Debug)]
struct Leaf {
    keys: Vec<Key>,
    shown: usize,
    tabs: bool,
}

#[derive(Clone, Debug)]
enum Node {
    Leaf(Leaf, Rect),
    /// `ratio` runs from 0.1 to 1.9; at 1 both halves are equal.
    Split {
        across: bool,
        ratio: f32,
        kids: Box<[Node; 2]>,
        area: Rect,
    },
}

/// A group's tabs: where they go, whose they are, and which one is in front.
#[derive(Clone, PartialEq, Debug)]
pub struct Tabs {
    pub area: Rect,
    pub keys: Vec<Key>,
    pub shown: usize,
}

#[derive(Clone, Default, Debug)]
pub struct Tree {
    root: Option<Node>,
    area: Rect,
    /// How small the places of some windows may become, gaps included. Their programs do not let them shrink further.
    pub least: HashMap<Key, (i32, i32)>,
}

impl Node {
    fn area(&self) -> Rect {
        match self {
            Node::Leaf(_, a) | Node::Split { area: a, .. } => *a,
        }
    }

    /// The least room everything in here gets by with. Those that make no demands are not squeezed to nothing for it.
    fn need(&self, least: &HashMap<Key, (i32, i32)>) -> (i32, i32) {
        match self {
            Node::Leaf(l, _) => {
                l.keys.iter().filter_map(|k| least.get(k)).fold((240, 170), |a, b| (a.0.max(b.0), a.1.max(b.1)))
            }
            Node::Split { across, kids, .. } => {
                let (a, b) = (kids[0].need(least), kids[1].need(least));
                if *across { (a.0 + b.0, a.1.max(b.1)) } else { (a.0.max(b.0), a.1 + b.1) }
            }
        }
    }

    /// Turns splits that could not fit even with the whole screen to themselves.
    fn fit(&mut self, whole: Rect, least: &HashMap<Key, (i32, i32)>) {
        if let Node::Split { across, kids, .. } = self {
            kids.iter_mut().for_each(|k| k.fit(whole, least));
            let (a, b) = (kids[0].need(least), kids[1].need(least));
            let beside = a.0 + b.0 <= whole.w && a.1.max(b.1) <= whole.h;
            let stacked = a.1 + b.1 <= whole.h && a.0.max(b.0) <= whole.w;
            if beside != stacked {
                *across = beside;
            }
        }
    }

    fn place(&mut self, to: Rect, least: &HashMap<Key, (i32, i32)>) {
        match self {
            Node::Leaf(_, a) => *a = to,
            Node::Split { across, ratio, kids, area } => {
                *area = to;
                let (a, b) =
                    if least.is_empty() { ((0, 0), (0, 0)) } else { (kids[0].need(least), kids[1].need(least)) };
                let beside = a.0 + b.0 <= to.w && a.1.max(b.1) <= to.h;
                let stacked = a.1 + b.1 <= to.h && a.0.max(b.0) <= to.w;
                // Too narrow for both beside each other, but not one above the other; or the other way round.
                if beside != stacked {
                    *across = beside;
                }
                let share = |span: i32, a: i32, b: i32| {
                    let wish = (span as f32 * *ratio / 2.0).round() as i32;
                    if a + b <= span {
                        wish.clamp(a, span - b)
                    } else {
                        (span as f32 * a as f32 / (a + b) as f32).round().clamp(span as f32 / 5.0, span as f32 * 0.8)
                            as i32
                    }
                };
                let (one, two) = if *across {
                    let w = share(to.w, a.0, b.0);
                    (Rect { w, ..to }, Rect { x: to.x + w, w: to.w - w, ..to })
                } else {
                    let h = share(to.h, a.1, b.1);
                    (Rect { h, ..to }, Rect { y: to.y + h, h: to.h - h, ..to })
                };
                kids[0].place(one, least);
                kids[1].place(two, least);
            }
        }
    }

    fn each<'a>(&'a self, f: &mut impl FnMut(&'a Leaf, Rect)) {
        match self {
            Node::Leaf(l, a) => f(l, *a),
            Node::Split { kids, .. } => kids.iter().for_each(|k| k.each(f)),
        }
    }

    fn splits(&self, f: &mut impl FnMut(bool, Rect, Rect)) {
        if let Node::Split { across, kids, area, .. } = self {
            f(*across, *area, kids[1].area());
            kids.iter().for_each(|k| k.splits(f));
        }
    }

    fn find(&mut self, wants: &impl Fn(&Leaf, Rect) -> bool) -> Option<&mut Node> {
        let here = match self {
            Node::Leaf(l, a) => return wants(l, *a).then_some(self),
            Node::Split { kids, .. } => kids,
        };
        let [a, b] = &mut **here;
        a.find(wants).or_else(|| b.find(wants))
    }

    fn leaf(&mut self, key: Key) -> Option<&mut Leaf> {
        match self.find(&|l, _| l.keys.contains(&key))? {
            Node::Leaf(l, _) => Some(l),
            _ => None,
        }
    }

    /// The node without `key`, or nothing when it held only that.
    fn without(self, key: Key) -> Option<Node> {
        match self {
            Node::Leaf(mut l, a) => {
                if let Some(i) = l.keys.iter().position(|k| *k == key) {
                    l.keys.remove(i);
                    if i < l.shown || l.shown == l.keys.len() {
                        l.shown = l.shown.saturating_sub(1);
                    }
                }
                (!l.keys.is_empty()).then_some(Node::Leaf(l, a))
            }
            Node::Split { across, ratio, kids, area } => {
                let [a, b] = *kids;
                match (a.without(key), b.without(key)) {
                    (Some(a), Some(b)) => Some(Node::Split { across, ratio, kids: Box::new([a, b]), area }),
                    (a, b) => a.or(b),
                }
            }
        }
    }

    /// Moves the split beside `key`: the nearest one in each direction. With `corner` (left, top) the
    /// edge nearest that corner moves. Returns whether `key` is in here and what is still to do.
    fn resize(&mut self, key: Key, by: (i32, i32), corner: Option<(bool, bool)>) -> Option<(i32, i32)> {
        match self {
            Node::Leaf(l, _) => l.keys.contains(&key).then_some(by),
            Node::Split { across, ratio, kids, area } => {
                let (second, mut left) = match kids[0].resize(key, by, corner) {
                    Some(d) => (false, d),
                    None => (true, kids[1].resize(key, by, corner)?),
                };
                let (d, span, near) = if *across {
                    (&mut left.0, area.w, corner.map(|c| c.0))
                } else {
                    (&mut left.1, area.h, corner.map(|c| c.1))
                };
                if *d != 0 && near.is_none_or(|near| near == second) {
                    // Neither side becomes too small to be of use.
                    // A program that needs more room than its share has moved the edge; it goes on from there.
                    let real =
                        if *across { kids[0].area().w } else { kids[0].area().h } as f32 * 2.0 / span.max(1) as f32;
                    if (real - *ratio).abs() * span as f32 > 4.0 {
                        *ratio = real;
                    }
                    let least = (if *across { 220.0 } else { 150.0 } * 2.0 / span.max(1) as f32).clamp(0.1, 1.0);
                    *ratio = (*ratio + *d as f32 * 2.0 / span.max(1) as f32).clamp(least, 2.0 - least);
                    *d = 0;
                }
                Some(left)
            }
        }
    }

    /// Turns the split that holds `key` from side by side to stacked, or back.
    fn turn(&mut self, key: Key) {
        if let Node::Split { across, kids, .. } = self {
            for k in kids.iter_mut() {
                match k {
                    Node::Leaf(l, _) if l.keys.contains(&key) => {
                        *across = !*across;
                        return;
                    }
                    _ => k.turn(key),
                }
            }
        }
    }
}

impl Tree {
    pub fn place(&mut self, area: Rect) {
        self.area = area;
        if let Some(r) = &mut self.root {
            if !self.least.is_empty() {
                r.fit(area, &self.least);
            }
            r.place(area, &self.least);
        }
    }

    fn settle(&mut self) {
        self.place(self.area);
    }

    pub fn has(&self, key: Key) -> bool {
        self.keys().contains(&key)
    }

    /// Every window, also those behind tabs.
    pub fn keys(&self) -> Vec<Key> {
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            r.each(&mut |l, _| out.extend(&l.keys));
        }
        out
    }

    /// The windows in view with the whole share of the screen each one has, gaps included.
    pub fn shares(&self) -> Vec<(Key, Rect)> {
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            r.each(&mut |l, a| out.push((l.keys[l.shown], a)));
        }
        out
    }

    /// The share of every window, also of those behind tabs.
    pub fn places(&self) -> Vec<(Key, Rect)> {
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            r.each(&mut |l, a| out.extend(l.keys.iter().map(|k| (*k, a))));
        }
        out
    }

    /// Where every window belongs, and whether it is in view.
    pub fn frames(&self, g: Gaps) -> Vec<(Key, Rect, bool)> {
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            r.each(&mut |l, a| {
                let mut f = self.inset(a, g);
                if l.tabs {
                    f.y += g.tabs;
                    f.h -= g.tabs;
                }
                let f = f.grow(-g.border);
                out.extend(l.keys.iter().enumerate().map(|(i, k)| (*k, f, i == l.shown)));
            });
        }
        out
    }

    pub fn tabs(&self, g: Gaps) -> Vec<Tabs> {
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            r.each(&mut |l, a| {
                if l.tabs {
                    out.push(Tabs {
                        area: Rect { h: g.tabs, ..self.inset(a, g) },
                        keys: l.keys.clone(),
                        shown: l.shown,
                    });
                }
            });
        }
        out
    }

    /// The gaps between windows, and whether what lies on both sides is side by side.
    pub fn seams(&self, g: Gaps) -> Vec<(Rect, bool)> {
        let mut out = Vec::new();
        if let Some(r) = self.root.as_ref().filter(|_| g.inner > 1) {
            r.splits(&mut |across, whole, second| {
                let a = self.inset(whole, g);
                // From one window to the other, the coloured edge of each included.
                let half = g.inner + g.border;
                out.push((
                    if across {
                        Rect::new(second.x - half, a.y, 2 * half, a.h)
                    } else {
                        Rect::new(a.x, second.y - half, a.w, 2 * half)
                    },
                    across,
                ));
            });
        }
        out
    }

    fn inset(&self, a: Rect, g: Gaps) -> Rect {
        let gap = |edge: bool| if edge { g.outer } else { g.inner };
        let (l, t) = (gap(a.x == self.area.x), gap(a.y == self.area.y));
        let (r, b) = (gap(a.right() == self.area.right()), gap(a.bottom() == self.area.bottom()));
        Rect::new(a.x + l, a.y + t, a.w - l - r, a.h - t - b)
    }

    /// Adds a window beside another. It takes the right or lower half of that window's place, unless
    /// `side` says otherwise; a group takes it in as a tab.
    pub fn insert(&mut self, key: Key, beside: Option<Key>, side: Option<Side>) {
        let area = self.area;
        let new = |tabs| Leaf { keys: vec![key], shown: 0, tabs };
        let Some(root) = &mut self.root else {
            self.root = Some(Node::Leaf(new(false), area));
            return;
        };
        let mut last = 0;
        root.each(&mut |l, _| last = l.keys[l.shown]);
        let mut at = last;
        root.each(&mut |l, _| {
            if beside.is_some_and(|b| l.keys.contains(&b)) {
                at = l.keys[l.shown]
            }
        });
        let node = root.find(&|l, _| l.keys.contains(&at)).unwrap();
        if let (Node::Leaf(l, _), None) = (&mut *node, side) {
            if l.tabs {
                l.shown += 1;
                l.keys.insert(l.shown, key);
                return;
            }
        }
        let area = node.area();
        let across = side.map_or(area.w > area.h, Side::across);
        let old = std::mem::replace(node, Node::Leaf(Leaf::default(), area));
        let new = Node::Leaf(new(false), area);
        let kids = if matches!(side, Some(Side::Left | Side::Up)) { [new, old] } else { [old, new] };
        *node = Node::Split { across, ratio: 1.0, kids: Box::new(kids), area };
        self.settle();
    }

    /// Lays the windows out as they lay before, given where each was. Those that shared a place come back behind tabs.
    pub fn rebuild(&mut self, wanted: &[(Key, Rect)]) {
        fn build(mut set: Vec<(Key, Rect)>, area: Rect) -> Node {
            let first = set[0].1;
            if set.iter().all(|w| w.1 == first) {
                let keys: Vec<Key> = set.iter().map(|w| w.0).collect();
                return Node::Leaf(Leaf { tabs: keys.len() > 1, keys, shown: 0 }, area);
            }
            for across in [true, false] {
                let (from, to) =
                    (|r: &Rect| if across { r.x } else { r.y }, |r: &Rect| if across { r.right() } else { r.bottom() });
                set.sort_by_key(|w| from(&w.1));
                // A line that no window crosses.
                let cut = (1..set.len())
                    .find(|i| set[..*i].iter().map(|w| to(&w.1)).max() <= set[*i..].iter().map(|w| from(&w.1)).min());
                if let Some(i) = cut {
                    let line = (set[..i].iter().map(|w| to(&w.1)).max().unwrap()
                        + set[i..].iter().map(|w| from(&w.1)).min().unwrap())
                        / 2;
                    let (start, span) = if across { (area.x, area.w) } else { (area.y, area.h) };
                    let ratio = ((line - start) as f32 * 2.0 / span.max(1) as f32).clamp(0.1, 1.9);
                    let rest = set.split_off(i);
                    let (a, b) = if across {
                        (Rect { w: line - start, ..area }, Rect { x: line, w: area.right() - line, ..area })
                    } else {
                        (Rect { h: line - start, ..area }, Rect { y: line, h: area.bottom() - line, ..area })
                    };
                    return Node::Split { across, ratio, kids: Box::new([build(set, a), build(rest, b)]), area };
                }
            }
            // They overlap, which tiles never do; side by side is as good as anything.
            let rest = set.split_off(set.len() / 2);
            Node::Split { across: true, ratio: 1.0, kids: Box::new([build(set, area), build(rest, area)]), area }
        }
        if !wanted.is_empty() {
            self.root = Some(build(wanted.to_vec(), self.area));
            self.settle();
        }
    }

    pub fn remove(&mut self, key: Key) {
        self.root = self.root.take().and_then(|r| r.without(key));
        self.settle();
    }

    /// Exchanges two places, with everything behind their tabs.
    pub fn swap(&mut self, a: Key, b: Key) {
        let Some(root) = &mut self.root else { return };
        let Some(one) = root.leaf(a).cloned() else {
            return;
        };
        if one.keys.contains(&b) {
            return;
        }
        let Some(other) = root.leaf(b) else { return };
        let two = std::mem::replace(other, Leaf { keys: vec![0], ..one.clone() });
        *root.leaf(a).unwrap() = two;
        *root.leaf(0).unwrap() = one;
    }

    pub fn resize(&mut self, key: Key, dx: i32, dy: i32, corner: Option<(bool, bool)>) {
        if let Some(r) = &mut self.root {
            let left = r.resize(key, (dx, dy), corner);
            // The corner in the hand lies at the edge of the screen, where nothing can move. The nearest split does.
            if let Some(left) = left.filter(|l| corner.is_some() && *l != (0, 0)) {
                r.resize(key, left, None);
            }
        }
        self.settle();
    }

    pub fn turn(&mut self, key: Key) {
        if let Some(r) = &mut self.root {
            r.turn(key);
        }
        self.settle();
    }

    /// The window whose place holds a point.
    pub fn at(&self, x: i32, y: i32) -> Option<(Key, Rect)> {
        self.shares().into_iter().find(|(_, r)| r.has(x, y))
    }

    // ---- groups ----

    /// Starts a group with one window, or breaks one up.
    pub fn group(&mut self, key: Key) {
        let Some(l) = self.root.as_mut().and_then(|r| r.leaf(key)) else {
            return;
        };
        if !l.tabs {
            l.tabs = true;
            return;
        }
        l.tabs = false;
        let (first, rest) =
            (l.keys[l.shown], l.keys.iter().copied().filter(|k| *k != l.keys[l.shown]).collect::<Vec<_>>());
        *l = Leaf { keys: vec![first], shown: 0, tabs: false };
        let mut last = first;
        for k in rest {
            self.insert(k, Some(last), None);
            last = k;
        }
    }

    /// Moves a window behind the tabs of another.
    pub fn join(&mut self, key: Key, into: Key) {
        let together = self.root.as_mut().and_then(|r| r.leaf(into)).is_none_or(|l| l.keys.contains(&key));
        if together {
            return;
        }
        self.remove(key);
        let l = self.root.as_mut().and_then(|r| r.leaf(into)).unwrap();
        l.tabs = true;
        l.keys.push(key);
        l.shown = l.keys.len() - 1;
    }

    /// Takes a window out of its group, to a place beside it.
    pub fn leave(&mut self, key: Key) {
        let Some(l) = self.root.as_mut().and_then(|r| r.leaf(key)) else {
            return;
        };
        let Some(other) = l.keys.iter().copied().find(|k| *k != key).filter(|_| l.tabs) else {
            l.tabs = false;
            return;
        };
        self.remove(key);
        // Beside the group rather than back into it.
        let l = self.root.as_mut().and_then(|r| r.leaf(other)).unwrap();
        l.tabs = false;
        self.insert(key, Some(other), None);
        self.root.as_mut().and_then(|r| r.leaf(other)).unwrap().tabs = true;
    }

    /// Brings a window to the front of its group.
    pub fn show(&mut self, key: Key) {
        if let Some(l) = self.root.as_mut().and_then(|r| r.leaf(key)) {
            l.shown = l.keys.iter().position(|k| *k == key).unwrap_or(0);
        }
    }

    /// The group around a window, in tab order; empty when it is not in one.
    pub fn mates(&mut self, key: Key) -> Vec<Key> {
        self.root.as_mut().and_then(|r| r.leaf(key)).filter(|l| l.tabs).map(|l| l.keys.clone()).unwrap_or_default()
    }
}

/// The window next to `from` on one side. Of several, the one used last.
pub fn towards(from: Rect, side: Side, all: &[(Key, Rect, u64)]) -> Option<Key> {
    let overlap = |a0: i32, a1: i32, b0: i32, b1: i32| a1.min(b1) - a0.max(b0);
    all.iter()
        .filter(|(_, r, _)| {
            let touches = match side {
                Side::Left => (r.right() - from.x).abs() <= 2,
                Side::Right => (r.x - from.right()).abs() <= 2,
                Side::Up => (r.bottom() - from.y).abs() <= 2,
                Side::Down => (r.y - from.bottom()).abs() <= 2,
            };
            let beside = if side.across() {
                overlap(from.y, from.bottom(), r.y, r.bottom())
            } else {
                overlap(from.x, from.right(), r.x, r.right())
            };
            touches && beside > 0
        })
        .max_by_key(|(_, _, used)| *used)
        .map(|(k, _, _)| *k)
}

/// The nearest window on one side by its middle, for windows that float.
pub fn beyond(from: Rect, side: Side, all: &[(Key, Rect, u64)]) -> Option<Key> {
    let middle = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let (x, y) = middle(from);
    all.iter()
        .filter_map(|(k, r, _)| {
            let (mx, my) = middle(*r);
            let (ahead, aside) = match side {
                Side::Left => (x - mx, my - y),
                Side::Right => (mx - x, my - y),
                Side::Up => (y - my, mx - x),
                Side::Down => (my - y, mx - x),
            };
            (ahead > 0 && aside.abs() <= ahead * 2).then_some((ahead + aside.abs(), *k))
        })
        .min()
        .map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: Gaps = Gaps { inner: 6, outer: 12, border: 2, tabs: 24 };
    const SCREEN: Rect = Rect { x: 0, y: 42, w: 2560, h: 1398 };

    fn tree(n: isize) -> Tree {
        let mut t = Tree::default();
        t.place(SCREEN);
        for k in 1..=n {
            t.insert(k, Some(k - 1), None);
        }
        t
    }

    fn frame(t: &Tree, k: Key) -> Rect {
        t.frames(G).into_iter().find(|f| f.0 == k).unwrap().1
    }

    #[test]
    fn a_window_gets_the_room_its_program_insists_on() {
        let mut t = Tree::default();
        t.place(Rect::new(0, 0, 2560, 1400));
        (1..5).for_each(|k| t.insert(k, None, None));
        t.least.insert(3, (960, 520));
        t.place(Rect::new(0, 0, 2560, 1400));
        let at = |t: &Tree, k: Key| t.shares().into_iter().find(|s| s.0 == k).unwrap().1;
        assert!(at(&t, 3).w >= 960 && at(&t, 3).h >= 520, "{:?}", t.shares());
        // Nothing lies over anything else, and nothing is lost.
        assert_eq!(t.shares().iter().map(|s| s.1.w * s.1.h).sum::<i32>(), 2560 * 1400);
        // Where both do not fit beside each other, one goes below the other.
        t.least.insert(4, (960, 520));
        t.place(Rect::new(0, 0, 1500, 1400));
        assert!(
            t.shares().iter().filter(|s| s.0 == 3 || s.0 == 4).all(|s| s.1.w >= 960 && s.1.h >= 520),
            "{:?}",
            t.shares()
        );
        assert_eq!(t.shares().iter().map(|s| s.1.w * s.1.h).sum::<i32>(), 1500 * 1400);
    }

    #[test]
    fn windows_spiral_to_the_right_and_down_with_hyprlands_gaps() {
        let t = tree(1);
        // As measured under Hyprland: outer gap plus border on every side.
        assert_eq!(frame(&t, 1), Rect::new(14, 56, 2532, 1370));
        let t = tree(4);
        let (a, b, c, d) = (frame(&t, 1), frame(&t, 2), frame(&t, 3), frame(&t, 4));
        assert!(b.x > a.right() && c.y > b.bottom() && d.x > c.right());
        // Two inner gaps and two borders lie between neighbours.
        assert_eq!((b.x - a.right(), c.y - b.bottom(), d.x - c.right()), (16, 16, 16));
        assert_eq!(a.h, 1370);
        assert_eq!(d.right(), 2560 - 14);
    }

    #[test]
    fn shares_always_cover_the_screen_exactly() {
        // A long, fixed shuffle of every operation.
        let mut t = Tree::default();
        t.place(SCREEN);
        let mut seed = 7u32;
        let mut roll = |n: u32| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let mut next = 1;
        for step in 0..4000 {
            let keys = t.keys();
            let any = |r: u32| keys.get(r as usize % keys.len().max(1)).copied().unwrap_or(0);
            let (a, b) = (any(roll(97)), any(roll(89)));
            match roll(10) {
                0..=2 if keys.len() < 9 => {
                    let side = [None, None, Some(Side::Left), Some(Side::Up), Some(Side::Down)][roll(5) as usize];
                    t.insert(next, Some(a), side);
                    next += 1;
                }
                3 => t.remove(a),
                4 => t.swap(a, b),
                5 => t.resize(
                    a,
                    roll(900) as i32 - 450,
                    roll(900) as i32 - 450,
                    [None, Some((true, false))][roll(2) as usize],
                ),
                6 => t.turn(a),
                7 => t.group(a),
                8 => t.join(a, b),
                _ => t.leave(a),
            }
            let covered: i64 = t.shares().iter().map(|(_, r)| r.w as i64 * r.h as i64).sum();
            let whole = if t.keys().is_empty() { 0 } else { SCREEN.w as i64 * SCREEN.h as i64 };
            assert_eq!(covered, whole, "step {step}");
            let mut keys = t.keys();
            let n = keys.len();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), n, "a window appears twice, step {step}");
            assert!(!keys.contains(&0));
        }
    }

    #[test]
    fn resizing_moves_the_nearest_split() {
        let mut t = tree(3);
        let (a, b) = (frame(&t, 1), frame(&t, 2));
        // From the window on the right, growing by a positive step moves the split right, as in Hyprland.
        t.resize(2, 100, 0, None);
        assert_eq!((frame(&t, 1).w, frame(&t, 2).w), (a.w + 100, b.w - 100));
        t.resize(3, 0, 50, None);
        assert_eq!(frame(&t, 2).h, b.h + 50);
        // Nothing to move: the first window has no split above or below.
        t.resize(1, 0, 50, None);
        assert_eq!(frame(&t, 1).h, a.h);
        // At the outer edge of the screen the split goes along with the hand, whichever window it is on.
        for (key, corner) in [(1, (true, true)), (2, (false, true))] {
            let mut e = Tree::default();
            e.place(Rect::new(0, 0, 1000, 500));
            (1..3).for_each(|k| e.insert(k, None, None));
            e.resize(key, 60, 0, Some(corner));
            assert_eq!(e.shares()[0].1.w, 560, "{key}");
        }
        // The mouse at the top left corner of the lower right window moves both of its inner edges.
        let before = frame(&t, 3);
        t.resize(3, -40, -30, Some((true, true)));
        let after = frame(&t, 3);
        assert_eq!((after.w, after.h), (before.w + 40, before.h + 30));
    }

    #[test]
    fn a_layout_is_built_again_from_where_windows_were() {
        let g = Gaps { inner: 6, outer: 12, border: 2, tabs: 24 };
        let mut t = Tree::default();
        t.place(Rect::new(-2560, 40, 2560, 1400));
        for k in 1..=5 {
            t.insert(k, Some(k - 1), None);
        }
        t.resize(2, 180, -90, None);
        t.join(5, 4);
        let was = t.frames(g);
        let mut again = Tree::default();
        again.place(Rect::new(-2560, 40, 2560, 1400));
        let mut wanted: Vec<(Key, Rect)> = was.iter().map(|f| (f.0, f.1)).collect();
        wanted.reverse();
        again.rebuild(&wanted);
        for (k, r, _) in again.frames(g) {
            let old = was.iter().find(|f| f.0 == k).unwrap().1;
            assert!(
                (r.x - old.x).abs() <= 1
                    && (r.y - old.y).abs() <= 1
                    && (r.w - old.w).abs() <= 2
                    && (r.h - old.h).abs() <= 2,
                "{k}: {r:?} was {old:?}"
            );
        }
    }

    #[test]
    fn groups_hold_windows_behind_tabs() {
        let mut t = tree(2);
        t.group(2);
        t.insert(3, Some(2), None);
        assert_eq!(t.mates(2), [2, 3]);
        assert_eq!(t.shares().iter().map(|s| s.0).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(frame(&t, 2), frame(&t, 3));
        assert_eq!(frame(&t, 3).y, 56 + 24);
        assert_eq!(t.tabs(G)[0].area.y, 54);
        t.join(1, 3);
        assert_eq!((t.shares().len(), t.mates(1)), (1, vec![2, 3, 1]));
        t.leave(2);
        assert_eq!((t.shares().len(), t.mates(1)), (2, vec![3, 1]));
        t.group(1);
        assert_eq!((t.shares().len(), t.tabs(G).len()), (3, 0));
    }

    #[test]
    fn focus_goes_to_the_neighbour_used_last() {
        let t = tree(3);
        let all =
            |used: [u64; 3]| t.shares().into_iter().map(|(k, r)| (k, r, used[k as usize - 1])).collect::<Vec<_>>();
        let share = |k| t.shares().into_iter().find(|s| s.0 == k).unwrap().1;
        assert_eq!(towards(share(1), Side::Right, &all([0, 2, 1])), Some(2));
        assert_eq!(towards(share(1), Side::Right, &all([0, 1, 2])), Some(3));
        assert_eq!(towards(share(3), Side::Up, &all([9, 1, 2])), Some(2));
        assert_eq!(towards(share(1), Side::Left, &all([0, 1, 2])), None);
        assert_eq!(beyond(share(3), Side::Left, &all([0, 0, 0])), Some(1));
    }
}
