//! What should be: which window belongs to which workspace, what is in view and where, what lies on top, and who has the
//! keyboard. This is the only record of it. Nothing outside this file can change it but through the functions here, and
//! after each of them `settle` brings every rule back, so that no two parts of it can disagree. The window in use is
//! not even kept: it is the one used last on the workspace in front of the user.
//!
//! No Windows calls and no clocks here. `wm.rs` tells it what has happened, and makes Windows look like it.

use crate::gfx::Rect;
use crate::tile::{Gaps, Key, Side, Tabs, Tree, beyond, towards};
use std::collections::{BTreeMap, HashMap};

/// A workspace is a number: the monitor's times 100, plus 1 to 10. The special ones, such as the scratchpad, count from here.
pub const SPECIAL: i32 = 900_000;
pub const NAMES: [&str; 2] = ["scratch", "console"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Full {
    No,
    /// Fills the workspace; the bar stays.
    Work,
    /// Fills the monitor.
    Screen,
    /// The program covers the monitor by itself, as games do.
    Own,
}

pub struct Item {
    place: i32,
    float: bool,
    /// Popped out: above everything, and on whatever workspace its monitor shows.
    pinned: bool,
    /// Whether it floated before it was popped out, and where.
    before: Option<(bool, Rect)>,
    /// It has come along like that, and nobody has used it on this workspace.
    passing: bool,
    small: bool,
    full: Full,
    /// Rises with every use; the highest was used last.
    used: u64,
    /// Hover changes the keyboard and recent order, not the order of overlapping windows.
    raised: u64,
    /// Where it goes while it floats.
    spot: Rect,
    /// What it covers by itself, as games and films do. While it is minimised this says that it did; empty for any other.
    cover: Rect,
    /// How small its program lets it become.
    least: (i32, i32),
    /// Windows does not let us move it.
    locked: bool,
    /// Windows keeps it above this one, whatever anybody wants.
    owner: Option<Key>,
    /// The layout it was taken from, and who was where without it.
    old: Option<(Tree, Vec<(Key, Rect)>)>,
}

impl Item {
    /// When it was last brought forward on the workspace it is on.
    fn turn(&self) -> u64 {
        if self.passing { 0 } else { self.raised + 1 }
    }
    pub fn hovered(&self) -> bool {
        self.used != self.raised
    }
    pub fn pinned(&self) -> bool {
        self.pinned
    }
    pub fn passing(&self) -> bool {
        self.passing
    }
    pub fn place(&self) -> i32 {
        self.place
    }
    pub fn float(&self) -> bool {
        self.float
    }
    pub fn small(&self) -> bool {
        self.small
    }
    pub fn full(&self) -> Full {
        self.full
    }
    pub fn used(&self) -> u64 {
        self.used
    }
    pub fn spot(&self) -> Rect {
        self.spot
    }
    pub fn least(&self) -> (i32, i32) {
        self.least
    }
    pub fn locked(&self) -> bool {
        self.locked
    }
}

/// What is known of a window when it comes.
pub struct New {
    pub place: i32,
    pub float: bool,
    pub small: bool,
    pub own: bool,
    pub spot: Rect,
    /// The window it belongs to, as a dialog does.
    pub owner: Option<Key>,
    /// It becomes the one in use.
    pub takes: bool,
}

#[derive(Default)]
struct Space {
    tree: Tree,
    /// Windows here float; switched by the `layout` command.
    loose: Option<bool>,
}

#[derive(Clone)]
pub struct Monitor {
    id: i32,
    pub name: String,
    pub area: Rect,
    pub main: bool,
    pub scale: f32,
    active: i32,
    former: i32,
    special: Option<i32>,
}

impl Monitor {
    pub fn id(&self) -> i32 {
        self.id
    }
    pub fn active(&self) -> i32 {
        self.active
    }
    pub fn former(&self) -> i32 {
        self.former
    }
    pub fn special(&self) -> Option<i32> {
        self.special
    }
    pub fn place(&self) -> i32 {
        self.id * 100 + self.active
    }
    /// One of its workspaces, 1 to 10.
    pub fn slot(&self, n: i32) -> i32 {
        self.id * 100 + n
    }
    /// Where a new window goes, and what has the user's attention.
    pub fn front(&self) -> i32 {
        self.special.unwrap_or(self.place())
    }
}

/// A monitor as Windows describes it.
pub struct Found {
    pub name: String,
    pub area: Rect,
    pub main: bool,
    pub scale: f32,
}

/// The measures of the layout.
#[derive(Clone, Copy)]
pub struct Look {
    pub gaps: Gaps,
    /// Room kept free at the top and bottom of each monitor, in logical pixels.
    pub top: f32,
    pub bottom: f32,
    pub tile: bool,
}

/// What a command asks of Windows besides showing the desk as it is now.
#[derive(Default, Debug, PartialEq)]
pub struct Go {
    /// A workspace leaves and another arrives on this monitor, by a step in shares of its size.
    pub slide: Option<(usize, (f32, f32))>,
    pub close: Option<Key>,
    /// A special workspace has nothing to show.
    pub empty: Option<usize>,
    /// Nothing glides; a tab only comes to the front.
    pub still: bool,
    /// The pointer goes along to the window in use.
    pub warp: bool,
}

/// Where a floating window lay on a monitor that has gone, counted from that one's corner, and where it is meanwhile.
#[derive(Clone)]
struct Strayed {
    id: i32,
    was: Rect,
    now: Rect,
}

pub struct Desk {
    items: BTreeMap<Key, Item>,
    spaces: HashMap<i32, Space>,
    monitors: Vec<Monitor>,
    at: usize,
    clock: u64,
    /// Rises when the user asks for a window, also for the one that is in use already.
    wish: u64,
    /// The last switcher's use stamp, so its stacking rule lasts only while that use is current.
    switched: Option<u64>,
    look: Look,
    tight: bool,
    /// A tile in the user's hand, in no layout for now, and where the hand has it. Where it floats is another matter.
    hand: Option<Key>,
    held: Rect,
    /// Names of every monitor seen; the index is its number.
    known: Vec<String>,
    /// Workspaces that wait on another monitor for their own to return: where, and where from.
    guests: Vec<(i32, i32)>,
    /// What each monitor showed when it was last there: its workspace, the one before and the special one.
    showed: HashMap<i32, (i32, i32, Option<i32>)>,
    /// Floating windows that are away from their monitor until it returns.
    strayed: BTreeMap<Key, Strayed>,
    /// What monitors showed before they took in the workspace in use of another that went: their number, that and this.
    lent: Vec<(i32, i32, i32)>,
}

impl Desk {
    pub fn new(look: Look) -> Desk {
        Desk {
            items: BTreeMap::new(),
            spaces: HashMap::new(),
            monitors: Vec::new(),
            at: 0,
            clock: 0,
            wish: 0,
            switched: None,
            look,
            tight: false,
            hand: None,
            held: Rect::default(),
            known: Vec::new(),
            guests: Vec::new(),
            showed: HashMap::new(),
            strayed: BTreeMap::new(),
            lent: Vec::new(),
        }
    }

    // ---- what is ----

    pub fn get(&self, k: Key) -> Option<&Item> {
        self.items.get(&k)
    }
    pub fn has(&self, k: Key) -> bool {
        self.items.contains_key(&k)
    }
    pub fn items(&self) -> impl Iterator<Item = (Key, &Item)> {
        self.items.iter().map(|(k, i)| (*k, i))
    }
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }
    /// The monitor in use.
    pub fn at(&self) -> usize {
        self.at
    }
    pub fn here(&self) -> &Monitor {
        &self.monitors[self.at]
    }
    /// The window in use, which has the keyboard unless something of the shell's is open.
    pub fn focus(&self) -> Option<Key> {
        self.monitors.get(self.at).and_then(|m| self.last(m.front(), |_| true))
    }

    /// The same, with a number that rises when the user asks for it once more.
    pub fn wanted(&self) -> (Option<Key>, u64) {
        (self.focus(), self.wish)
    }

    /// Windows for the switcher: the one in use first, then the last use of each window or dialog family.
    pub fn recent(&self) -> Vec<Key> {
        let focus = self.focus();
        let mut families = BTreeMap::new();
        for (k, w) in self.items().filter(|(_, w)| self.switchable(w.place)) {
            let root = self.owners(k, true).last().unwrap();
            // Prefer one that is already up. Of those, use the last active dialog or its window.
            let choice = (focus == Some(k), !w.small, w.used, k == root, k);
            let (used, best) = families.entry(root).or_insert((w.used, choice));
            *used = (*used).max(w.used);
            *best = (*best).max(choice);
        }
        let mut order: Vec<_> = families.into_values().map(|(used, (focused, .., k))| (focused, used, k)).collect();
        order.sort_unstable();
        order.into_iter().rev().map(|(.., k)| k).collect()
    }

    fn switchable(&self, place: i32) -> bool {
        if place < SPECIAL { self.home(place).is_some() } else { self.shows(place).is_some() }
    }

    /// The window of a workspace used last. One that is popped out comes along everywhere, and is not what a workspace was used
    /// for until it is used there.
    fn last(&self, place: i32, wants: impl Fn(Key) -> bool) -> Option<Key> {
        self.items
            .iter()
            .filter(|(k, w)| w.place == place && !w.small && !w.passing && wants(**k))
            .max_by_key(|(k, w)| (w.used, **k))
            .map(|(k, _)| *k)
    }

    /// The monitor that shows a workspace right now.
    pub fn shows(&self, place: i32) -> Option<usize> {
        self.monitors.iter().position(|m| m.place() == place || m.special == Some(place))
    }

    /// The monitor a workspace belongs to; for a special one, the monitor it is open on or would open on.
    fn home(&self, place: i32) -> Option<usize> {
        if place >= SPECIAL {
            return self.shows(place).or(Some(self.at));
        }
        self.monitors.iter().position(|m| m.id == place / 100)
    }

    pub fn under(&self, x: i32, y: i32) -> Option<usize> {
        self.monitors.iter().position(|m| m.area.has(x, y))
    }

    /// A screen-local shortcut need not give the window underneath it the keyboard.
    pub fn command_monitor(&self, pointer: Option<(i32, i32)>) -> usize {
        pointer.and_then(|(x, y)| self.under(x, y)).unwrap_or(self.at)
    }

    /// The same, or the nearest one where there is none, as below the edge of the screen.
    fn near(&self, x: i32, y: i32) -> Option<usize> {
        let far = |m: &Monitor| {
            ((x - x.clamp(m.area.x, m.area.right() - 1)) as i64).pow(2)
                + ((y - y.clamp(m.area.y, m.area.bottom() - 1)) as i64).pow(2)
        };
        self.under(x, y).or_else(|| (0..self.monitors.len()).min_by_key(|i| far(&self.monitors[*i])))
    }

    pub fn work(&self, m: usize) -> Rect {
        let m = &self.monitors[m];
        let (t, b) = ((self.look.top * m.scale).round() as i32, (self.look.bottom * m.scale).round() as i32);
        Rect { y: m.area.y + t, h: m.area.h - t - b, ..m.area }
    }

    fn gaps(&self, scale: f32) -> Gaps {
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let g = self.look.gaps;
        let (inner, outer) = if self.tight { (0, 0) } else { (px(g.inner), px(g.outer)) };
        Gaps { inner, outer, border: px(g.border), tabs: px(g.tabs) }
    }

    fn loose(&self, place: i32) -> bool {
        self.spaces.get(&place).and_then(|s| s.loose).unwrap_or(!self.look.tile)
    }

    /// Whether the layout says where it goes.
    pub fn tiled(&self, k: Key) -> bool {
        self.sits(k) && !self.loose(self.items[&k].place)
    }

    /// The window of its group whose tab is in front of it.
    pub fn behind(&self, k: Key) -> Option<Key> {
        let groups = self.spaces.get(&self.items.get(&k)?.place)?.tree.tabs(self.gaps(1.0));
        groups.iter().find(|t| t.keys.contains(&k)).map(|t| t.keys[t.shown]).filter(|o| *o != k)
    }

    /// Whether it has a place in its workspace's layout.
    fn sits(&self, k: Key) -> bool {
        self.items
            .get(&k)
            .is_some_and(|w| !w.float && !w.small && !w.locked && w.full != Full::Own && self.hand != Some(k))
    }

    /// Whether a window can be seen now, unless others lie over it.
    pub fn seen(&self, k: Key) -> bool {
        let Some(w) = self.items.get(&k).filter(|w| !w.small && self.shows(w.place).is_some()) else { return false };
        w.full != Full::No
            || !self.tiled(k)
            || self.spaces.get(&w.place).is_none_or(|s| s.tree.shares().iter().any(|s| s.0 == k))
    }

    /// Where every window in view goes, and on which monitor.
    pub fn plan(&self) -> Vec<(Key, Rect, usize)> {
        let mut out = Vec::new();
        for (i, m) in self.monitors.iter().enumerate() {
            for place in [Some(m.place()), m.special].into_iter().flatten() {
                out.extend(self.lay(place, i).into_iter().map(|(k, r)| (k, r, i)));
            }
        }
        out
    }

    /// Where the windows of a workspace go when a monitor shows it.
    fn lay(&self, place: i32, i: usize) -> Vec<(Key, Rect)> {
        let (work, m) = (self.work(i), &self.monitors[i]);
        let gaps = self.gaps(m.scale);
        let loose = self.loose(place);
        let frames: HashMap<Key, (Rect, bool)> = self
            .spaces
            .get(&place)
            .map(|s| s.tree.frames(gaps).into_iter().map(|(k, r, v)| (k, (r, v))).collect())
            .unwrap_or_default();
        let one = |(k, w): (&Key, &Item)| {
            let tile = frames.get(k).filter(|_| !loose);
            let r = match w.full {
                Full::Own => w.cover,
                Full::Screen => m.area,
                Full::Work => work.grow(-gaps.outer - gaps.border),
                Full::No if self.hand == Some(*k) => self.held,
                Full::No => tile.map_or(w.spot, |t| t.0),
            };
            (tile.is_none_or(|t| t.1) || w.full != Full::No).then_some((*k, r))
        };
        self.items.iter().filter(|(_, w)| w.place == place && !w.small).filter_map(one).collect()
    }

    /// Where the tiles of workspaces out of sight will be when they are shown.
    pub fn later(&self) -> Vec<(Key, Rect)> {
        let hidden = self.spaces.keys().filter(|p| **p < SPECIAL && self.shows(**p).is_none());
        hidden
            .filter_map(|p| Some(self.lay(*p, self.home(*p)?)))
            .flatten()
            .filter(|(k, _)| self.tiled(*k) && self.items[k].full == Full::No)
            .collect()
    }

    /// Whether what fills the screen is in front of the tiles. A game stays as it is when a tile beside it is used.
    fn tops(&self, k: Key) -> bool {
        let w = &self.items[&k];
        !self.items.iter().any(|(j, o)| {
            o.place == w.place
                && !o.small
                && !o.float
                && !o.locked
                && !matches!(o.full, Full::Screen | Full::Own)
                && (o.turn(), *j) > (w.turn(), k)
        })
    }

    /// How high a window lies above others on its monitor. What fills the screen lies over what floats, unless that was used
    /// since: the window in use is always seen.
    fn level(&self, k: Key, focus: Option<Key>) -> i8 {
        let w = &self.items[&k];
        let own = match w.full {
            Full::Screen | Full::Own => {
                if self.tops(k) {
                    3
                } else {
                    0
                }
            }
            _ if w.float || w.locked || self.hand == Some(k) => {
                let over = self.items.iter().any(|(j, o)| {
                    o.place == w.place
                        && !o.small
                        && matches!(o.full, Full::Screen | Full::Own)
                        && (o.turn(), *j) > (w.turn(), k)
                });
                if over { 2 } else { 4 }
            }
            Full::Work => 1,
            Full::No => 0,
        };
        // Popped out is above everything, but not above a dialog that waits for an answer, or whatever else that floats is in use.
        if w.pinned {
            20
        } else if w.float && !w.small && matches!(w.full, Full::No | Full::Work) && focus == Some(k) {
            21
        } else if w.place >= SPECIAL {
            10 + own
        } else {
            own
        }
    }

    /// Every window in view from the ground up, and whether it lies above all ordinary windows.
    pub fn stack(&self) -> Vec<(Key, bool)> {
        // A dialog and its window go together: they lie where the higher one belongs, the dialog above.
        let family = |k: Key| {
            let owner =
                |k: &Key| self.items[k].owner.filter(|o| self.seen(*o) && self.items[o].place == self.items[k].place);
            std::iter::successors(Some(k), owner).take(8).collect::<Vec<Key>>()
        };
        let seen: Vec<(Key, Vec<Key>)> =
            self.items.keys().filter(|k| self.seen(**k)).map(|k| (*k, family(*k))).collect();
        let mut families: BTreeMap<Key, (u64, bool)> = BTreeMap::new();
        for (k, f) in &seen {
            let (used, dialogs) = families.entry(*f.last().unwrap()).or_default();
            *used = (*used).max(self.items[k].turn());
            *dialogs |= f.len() > 1;
        }
        let focus = match self.focus() {
            Some(k) if self.items[&k].hovered() => {
                seen.iter().map(|(k, _)| *k).max_by_key(|k| (self.items[k].turn(), *k))
            }
            other => other,
        };
        let switched = focus.filter(|k| self.switched == Some(self.items[k].raised) && self.tiled(*k));
        let target = std::cell::OnceCell::new();
        let level = |k| {
            let usual = self.level(k, focus);
            let w = &self.items[&k];
            let Some(tile) = switched.filter(|key| self.items[key].place == w.place) else { return usual };
            let base = if w.place >= SPECIAL { 10 } else { 0 };
            if w.full == Full::Own && usual == base {
                // A game that has already given way to a tile also stays below the floats.
                return base - 2;
            }
            if w.float
                && w.full == Full::No
                && !w.pinned
                && !w.locked
                && w.owner.is_none()
                && !families[&k].1
                && !target.get_or_init(|| self.rect(tile)).cut(w.spot).empty()
            {
                return base - 1;
            }
            usual
        };
        let mut all: Vec<_> = seen
            .iter()
            .map(|(k, f)| {
                (
                    f.iter().map(|o| level(*o)).max().unwrap(),
                    families[f.last().unwrap()].0,
                    f.len(),
                    self.items[k].turn(),
                    *k,
                )
            })
            .collect();
        all.sort();
        all.into_iter().map(|(l, .., k)| (k, l >= 4)).collect()
    }

    /// Whether a window covers this monitor.
    pub fn covered(&self, m: usize) -> bool {
        let Some(m) = self.monitors.get(m) else { return false };
        self.items.iter().any(|(k, w)| {
            !w.small
                && matches!(w.full, Full::Screen | Full::Own)
                && (w.place == m.place() || m.special == Some(w.place))
                && self.tops(*k)
        })
    }

    /// Whether there is anything on it.
    pub fn busy(&self, m: usize) -> bool {
        let Some(m) = self.monitors.get(m) else { return false };
        self.items.values().any(|w| !w.small && (w.place == m.place() || m.special == Some(w.place)))
    }

    /// The monitor's workspaces that hold windows, and the one in view.
    pub fn occupied(&self, m: &Monitor) -> Vec<i32> {
        (1..=10).filter(|s| *s == m.active || self.items.values().any(|w| w.place == m.slot(*s))).collect()
    }

    /// The tabs in view, for the shell to draw.
    pub fn tabs(&self) -> Vec<(Tabs, f32)> {
        let mut out = Vec::new();
        for m in &self.monitors {
            for place in [Some(m.place()), m.special].into_iter().flatten() {
                let covered = self.items.values().any(|w| w.place == place && w.full != Full::No);
                if let Some(s) = self.spaces.get(&place).filter(|_| !covered && !self.loose(place)) {
                    out.extend(s.tree.tabs(self.gaps(m.scale)).into_iter().map(|t| (t, m.scale)));
                }
            }
        }
        out
    }

    /// The gaps between the windows of a monitor that can be dragged, and whether each has its windows side by side.
    pub fn seams(&self, m: usize) -> Vec<(Rect, bool)> {
        let Some(m) = self.monitors.get(m) else { return Vec::new() };
        let place = m.front();
        let covered =
            self.items.values().any(|w| !w.small && (w.place == place || w.place == m.place()) && w.full != Full::No);
        self.spaces
            .get(&place)
            .filter(|_| !covered && !self.loose(place))
            .map_or(Vec::new(), |s| s.tree.seams(self.gaps(m.scale)))
    }

    /// The window that is laid out at a place of the screen, gaps included.
    pub fn laid_at(&self, x: i32, y: i32) -> Option<Key> {
        let m = &self.monitors[self.under(x, y)?];
        self.spaces.get(&m.front()).filter(|_| !self.loose(m.front())).and_then(|s| s.tree.at(x, y)).map(|a| a.0)
    }

    // ---- the rules ----

    /// Brings back everything that follows from the rest. Whatever has just been changed, afterwards all of this is true.
    fn settle(&mut self) {
        if self.monitors.is_empty() {
            return;
        }
        self.at = self.at.min(self.monitors.len() - 1);
        self.hand = self.hand.filter(|k| self.items.contains_key(k));
        // A special workspace is open once at most, and with the user before anywhere else.
        for i in 0..self.monitors.len() {
            let twice = |s: i32| {
                (0..self.monitors.len())
                    .any(|j| j != i && self.monitors[j].special == Some(s) && (j == self.at || j < i && i != self.at))
            };
            self.monitors[i].special = self.monitors[i].special.filter(|s| !twice(*s));
        }
        self.gather();
        // Twice, for a dialog that has followed its window may cover a monitor itself.
        for _ in 0..2 {
            // What covers a monitor by itself is where its program wants it.
            let focus = self.focus();
            let films: Vec<Key> = self.items.iter().filter(|(_, w)| w.full == Full::Own).map(|(k, _)| *k).collect();
            for k in films {
                let w = &self.items[&k];
                if w.place >= SPECIAL && self.shows(w.place).is_none() {
                    // It is out of sight, and that has no monitor.
                    continue;
                }
                let home = self.home(w.place);
                let to = match self.under(w.cover.x + w.cover.w / 2, w.cover.y + w.cover.h / 2) {
                    Some(m) if Some(m) != home && self.family(k) == k && w.place < SPECIAL => {
                        (if w.pinned { self.monitors[m].place() } else { self.monitors[m].front() }, w.cover)
                    }
                    m if m != home && home.is_some() => (w.place, self.monitors[home.unwrap()].area),
                    _ => continue,
                };
                let w = self.items.get_mut(&k).unwrap();
                if w.place != to.0 {
                    // Nobody has used it there yet. Yet when it is in use, the user is where it is.
                    w.passing = focus != Some(k);
                    if !w.passing {
                        self.at = self.monitors.iter().position(|m| m.front() == to.0).unwrap_or(self.at);
                    }
                }
                (w.place, w.cover) = to;
            }
            // What is popped out is where its monitor is.
            let popped: Vec<Key> = self.items.iter().filter(|(_, w)| w.pinned).map(|(k, _)| *k).collect();
            for k in popped {
                let place = self.items[&k].place;
                if let Some(to) = self.home(place).map(|i| self.monitors[i].place()).filter(|to| *to != place) {
                    let w = self.items.get_mut(&k).unwrap();
                    (w.place, w.passing) = (to, true);
                }
            }
            self.gather();
        }
        // A special workspace closes when its last window leaves, as in Hyprland.
        for i in 0..self.monitors.len() {
            self.monitors[i].special =
                self.monitors[i].special.filter(|s| self.items.values().any(|w| w.place == *s && !w.small));
        }
        // One that fills the workspace or the screen gives way once another tile is used: that could not be seen below it.
        let mut newest: BTreeMap<i32, u64> = BTreeMap::new();
        for (k, w) in self.items.iter().filter(|(_, w)| !w.small && !w.float && !w.locked && w.full != Full::Own) {
            let t = newest.entry(w.place).or_default();
            *t = (*t).max(if self.hand == Some(*k) { 0 } else { w.turn() });
        }
        for w in self.items.values_mut().filter(|w| !w.small && matches!(w.full, Full::Screen | Full::Work)) {
            if newest.get(&w.place).is_some_and(|t| *t > w.turn()) {
                w.full = Full::No;
            }
        }
        // The layouts have the room there is.
        let places: Vec<i32> = self.items.values().map(|w| w.place).chain(self.spaces.keys().copied()).collect();
        for place in places {
            let Some(i) = self.home(place) else { continue };
            let (work, gaps) = (self.work(i), self.gaps(self.monitors[i].scale));
            let more = 2 * (gaps.inner.max(gaps.outer) + gaps.border);
            let least = self
                .items
                .iter()
                .filter(|(_, w)| w.place == place && !w.float && w.least != (0, 0))
                .map(|(k, w)| (*k, (w.least.0 + more, w.least.1 + more)))
                .collect();
            let s = self.spaces.entry(place).or_default();
            s.tree.least = least;
            s.tree.place(work);
        }
        // Whoever has no place in a layout leaves it, and its return to it is prepared.
        let seated: Vec<(i32, Key)> =
            self.spaces.iter().flat_map(|(p, s)| s.tree.keys().into_iter().map(|k| (*p, k))).collect();
        for (place, k) in seated {
            let stays = self.items.get(&k).map(|w| w.place == place);
            if stays == Some(true) && self.sits(k) {
                continue;
            }
            let tree = &mut self.spaces.get_mut(&place).unwrap().tree;
            let before = tree.clone();
            tree.remove(k);
            if stays == Some(true) {
                let rest = tree.places();
                self.items.get_mut(&k).unwrap().old = Some((before, rest));
            }
        }
        // Whoever belongs into one gets a place. When nothing has been arranged since it left, that is the old one with all
        // around it; else the others stay, and it goes beside the one used last.
        let mut missing: Vec<(u64, Key)> = self
            .items
            .iter()
            .filter(|(k, w)| self.sits(**k) && self.spaces.get(&w.place).is_none_or(|s| !s.tree.has(**k)))
            .map(|(k, w)| (w.used, *k))
            .collect();
        missing.sort();
        for (_, k) in missing {
            let w = self.items.get_mut(&k).unwrap();
            let (place, old) = (w.place, w.old.take());
            let room = self.home(place).map(|i| self.work(i));
            let beside = self.last(place, |o| o != k && self.spaces.get(&place).is_some_and(|s| s.tree.has(o)));
            let tree = &mut self.spaces.entry(place).or_default().tree;
            match old.filter(|o| o.0.has(k) && tree.places() == o.1) {
                Some((mut was, _)) => {
                    was.least = std::mem::take(&mut tree.least);
                    was.show(k);
                    *tree = was;
                    if let Some(r) = room {
                        // The workspace may have moved to another monitor since.
                        tree.place(r);
                    }
                }
                None => tree.insert(k, beside, None),
            }
        }
        // Of several in one place, the one used last is in front.
        let last: Vec<(i32, Key)> =
            self.spaces.iter().filter_map(|(p, s)| Some((*p, self.last(*p, |k| s.tree.has(k))?))).collect();
        for (place, k) in last {
            self.spaces.get_mut(&place).unwrap().tree.show(k);
        }
        // What floats lies on the monitor of its workspace. The hand may carry it anywhere.
        let floats: Vec<Key> = self.items.keys().copied().filter(|k| self.hand != Some(*k)).collect();
        for k in floats {
            let w = &self.items[&k];
            let Some(m) = self.home(w.place).filter(|_| w.full != Full::Own && !w.locked && !w.spot.empty()) else {
                continue;
            };
            // A dialog may be taken to the other monitor.
            if self.family(k) != k && self.under(w.spot.x + w.spot.w / 2, w.spot.y + w.spot.h / 2).is_some() {
                continue;
            }
            let spot = self.onto(w.spot, m);
            self.items.get_mut(&k).unwrap().spot = spot;
        }
        // Whoever is in use was used last, also when it only took over from one that went.
        if let Some(k) = self.focus().filter(|k| self.items.values().any(|w| w.used > self.items[k].used)) {
            self.uses(k);
        }
    }

    /// The same place on another monitor, when its middle is not on that one.
    fn onto(&self, spot: Rect, m: usize) -> Rect {
        let (x, y) = (spot.x + spot.w / 2, spot.y + spot.h / 2);
        let to = self.monitors[m].area;
        if to.has(x, y) {
            return spot;
        }
        let from = self.under(x, y).map_or(to, |i| self.monitors[i].area);
        let (b, r) = (self.work(m), spot.shift(to.x - from.x, to.y - from.y));
        let (w, h) = (r.w.min(b.w), r.h.min(b.h));
        Rect::new(r.x.clamp(b.x, b.right() - w), r.y.clamp(b.y, b.bottom() - h), w, h)
    }

    /// Makes a window the one used last where it is. The window of a dialog comes right before it: it follows once that closes.
    fn uses(&mut self, k: Key) {
        self.mark(k, true);
    }

    fn mark(&mut self, k: Key, raise: bool) {
        if !self.items.contains_key(&k) {
            return;
        }
        let line: Vec<Key> = self.owners(k, false).collect();
        for k in line.into_iter().rev() {
            self.clock += 1;
            let w = self.items.get_mut(&k).unwrap();
            (w.used, w.passing) = (self.clock, false);
            if raise {
                w.raised = w.used;
            }
        }
    }

    /// A window, the one it belongs to, and so on.
    fn owners(&self, k: Key, include_small: bool) -> impl Iterator<Item = Key> + '_ {
        std::iter::successors(Some(k), move |k| {
            self.items[k].owner.filter(|o| self.items.get(o).is_some_and(|w| include_small || !w.small))
        })
        .take(8)
    }

    /// The window a dialog belongs to, or itself.
    fn family(&self, k: Key) -> Key {
        self.owners(k, false).last().unwrap()
    }

    /// A dialog is always where its window is: Windows hides them together.
    fn gather(&mut self) {
        let away: Vec<(Key, Key)> = self
            .items
            .iter()
            .filter(|(_, w)| w.owner.is_some())
            .map(|(k, _)| (*k, self.family(*k)))
            .filter(|(k, o)| self.items[k].place != self.items[o].place)
            .collect();
        for (k, o) in away {
            // The dialog of a window that is popped out is no more in use on the next workspace than that is.
            let (to, passing) = (self.items[&o].place, self.items[&o].passing);
            let w = self.items.get_mut(&k).unwrap();
            (w.place, w.old, w.pinned, w.passing) = (to, None, false, passing);
        }
    }

    // ---- what happens ----

    pub fn dress(&mut self, look: Look) {
        self.look = look;
        self.settle();
    }

    pub fn add(&mut self, k: Key, new: New) {
        if self.items.contains_key(&k) {
            return;
        }
        self.clock += 1;
        let full = if new.own { Full::Own } else { Full::No };
        // One that has not come forward leaves the one in use as it is.
        let used = if new.takes { self.clock } else { 0 };
        self.items.insert(
            k,
            Item {
                place: new.place,
                float: new.float,
                pinned: false,
                before: None,
                passing: false,
                small: new.small,
                full,
                used,
                raised: used,
                spot: new.spot,
                cover: if new.own { new.spot } else { Rect::default() },
                least: (0, 0),
                locked: false,
                owner: new.owner,
                old: None,
            },
        );
        self.settle();
        if new.takes {
            self.went(k);
        }
        self.settle();
    }

    pub fn remove(&mut self, k: Key) {
        self.items.remove(&k);
        self.strayed.remove(&k);
        if self.hand == Some(k) {
            self.hand = None;
        }
        self.settle();
    }

    /// The user, or a program on its own, went to this window. Its workspace comes into view if need be.
    pub fn went(&mut self, k: Key) -> Go {
        self.activate(k, true)
    }

    pub fn hover(&mut self, k: Key) -> Go {
        self.activate(k, false)
    }

    fn activate(&mut self, k: Key, raise: bool) -> Go {
        let Some(w) = self.items.get(&k) else { return Go::default() };
        if w.small {
            self.rise(k);
        }
        let place = self.items[&k].place;
        self.mark(k, raise);
        let slide = self.bring(place);
        self.settle();
        Go { slide, ..Default::default() }
    }

    /// The same, by a command: also when it is in use already, it gets the keyboard once more.
    pub fn take(&mut self, k: Key) -> Go {
        self.wish += 1;
        Go { warp: true, ..self.went(k) }
    }

    /// Commits the switcher without moving the pointer or bringing a minimised window to a different workspace.
    pub fn switch_to(&mut self, k: Key) -> Go {
        let Some(w) = self.items.get(&k).filter(|w| self.switchable(w.place)) else { return Go::default() };
        if w.small {
            let w = self.items.get_mut(&k).unwrap();
            w.small = false;
            if !w.cover.empty() {
                w.full = Full::Own;
            }
        }
        self.wish += 1;
        let go = self.went(k);
        self.switched = Some(self.items[&k].used);
        go
    }

    /// The workspace is in front of the user from now on.
    fn bring(&mut self, place: i32) -> Option<(usize, (f32, f32))> {
        if let Some(i) = self.monitors.iter().position(|m| m.front() == place) {
            self.at = i;
            return None;
        }
        if place >= SPECIAL {
            for m in &mut self.monitors {
                m.special = m.special.filter(|s| *s != place);
            }
            self.monitors[self.at].special = Some(place);
            return Some((self.at, (0.0, -0.2)));
        }
        let i = self.monitors.iter().position(|m| m.id == place / 100)?;
        let m = &mut self.monitors[i];
        let (slot, was) = (place % 100, m.active);
        if slot != was {
            m.former = was;
        }
        let special = m.special.take().is_some();
        (m.active, self.at) = (slot, i);
        Some((i, if slot == was && special { (0.0, 0.2) } else { (if slot > was { 0.12 } else { -0.12 }, 0.0) }))
    }

    /// Shows a workspace; the window used last on it is the one in use.
    pub fn visit(&mut self, place: i32) -> Go {
        self.wish += 1;
        let slide = self.bring(place);
        self.settle();
        Go { slide, warp: true, ..Default::default() }
    }

    /// The user is at this monitor now.
    pub fn attend(&mut self, m: usize) {
        self.at = m;
        self.settle();
    }

    /// It is minimised.
    pub fn sink(&mut self, k: Key) {
        if let Some(w) = self.items.get_mut(&k) {
            (w.small, w.full) = (true, Full::No);
            self.settle();
        }
    }

    /// It is no longer minimised. It comes back to the workspace in front of the user, but a film to the monitor it covered.
    pub fn rise(&mut self, k: Key) {
        let film = self
            .items
            .get(&k)
            .filter(|w| !w.cover.empty())
            .and_then(|w| self.under(w.cover.x + w.cover.w / 2, w.cover.y + w.cover.h / 2));
        let front = film.map_or(self.here(), |m| &self.monitors[m]).front();
        let Some(w) = self.items.get_mut(&k).filter(|w| w.small) else { return };
        if w.place != front {
            w.old = None;
        }
        (w.small, w.place) = (false, front);
        self.settle();
    }

    /// Windows had minimised it without being asked; it stays where it was.
    pub fn unsink(&mut self, k: Key) {
        if let Some(w) = self.items.get_mut(&k) {
            w.small = false;
            self.settle();
        }
    }

    /// The window in use is to be given the keyboard once more.
    pub fn insist(&mut self) {
        self.wish += 1;
    }

    /// Fills the workspace or the screen with a window, or gives it its place back.
    pub fn fill(&mut self, k: Key, to: Full) {
        let Some(w) = self.items.get_mut(&k).filter(|w| w.full != Full::Own && !w.locked) else { return };
        w.full = if w.full == to { Full::No } else { to };
        self.uses(k);
        self.settle();
    }

    /// How a workspace is laid out, to go back to it.
    pub fn layout(&self, place: i32) -> Tree {
        self.spaces.get(&place).map(|s| s.tree.clone()).unwrap_or_default()
    }

    /// Lays a workspace out like that again, unless windows have come or gone meanwhile.
    pub fn relayout(&mut self, place: i32, was: Tree) {
        let sorted = |t: &Tree| {
            let mut k = t.keys();
            k.sort();
            k
        };
        if let Some(s) = self.spaces.get_mut(&place).filter(|s| sorted(&s.tree) == sorted(&was)) {
            s.tree = was;
        }
        self.settle();
    }

    /// Its program covers the monitor by itself, or no longer does.
    pub fn own(&mut self, k: Key, on: bool, at: Rect) {
        let Some(w) = self.items.get_mut(&k) else { return };
        (w.full, w.cover) = if on { (Full::Own, at) } else { (Full::No, Rect::default()) };
        if !on && w.float {
            w.spot = at;
        }
        self.settle();
    }

    /// Windows does not let us move it, for it runs as administrator.
    pub fn lock(&mut self, k: Key, at: Rect) {
        let Some(place) = self.items.get(&k).map(|w| w.place) else { return };
        // It belongs to the monitor it is on, for it cannot be taken to another.
        let there = self.under(at.x + at.w / 2, at.y + at.h / 2).filter(|m| Some(*m) != self.home(place));
        let used = self.focus() == Some(k);
        let to = there.map_or(place, |m| self.monitors[m].front());
        let w = self.items.get_mut(&k).unwrap();
        (w.locked, w.float, w.spot, w.place) = (true, true, at, to);
        self.at = there.filter(|_| used).unwrap_or(self.at);
        self.settle();
    }

    pub fn needs(&mut self, k: Key, least: (i32, i32)) {
        if let Some(w) = self.items.get_mut(&k) {
            w.least = least;
            self.settle();
        }
    }

    /// Gives a window to another workspace. Neither the user nor the keyboard goes along.
    pub fn give(&mut self, k: Key, place: i32) {
        if self.items.get(&k).is_none_or(|w| w.place == place) {
            return;
        }
        // Its window and the dialogs of that go along. There it is the one used last.
        let root = self.family(k);
        let mut all: Vec<(bool, u64, Key)> =
            self.items.iter().filter(|(o, _)| self.family(**o) == root).map(|(o, w)| (*o == k, w.used, *o)).collect();
        all.sort();
        for (.., k) in all {
            self.clock += 1;
            let w = self.items.get_mut(&k).unwrap();
            (w.place, w.full, w.old, w.pinned, w.passing, w.used) = (place, Full::No, None, false, false, self.clock);
            w.raised = w.used;
            if let Some(m) = self.home(place) {
                let spot = self.onto(self.items[&k].spot, m);
                self.items.get_mut(&k).unwrap().spot = spot;
            }
        }
        self.settle();
    }

    pub fn set_float(&mut self, k: Key, float: bool, spot: Option<Rect>) {
        let Some(w) = self.items.get_mut(&k).filter(|w| !w.locked) else { return };
        (w.float, w.full, w.pinned) = (float, Full::No, w.pinned && float);
        w.spot = spot.unwrap_or(w.spot);
        self.settle();
    }

    pub fn set_pinned(&mut self, k: Key, pinned: bool, spot: Option<Rect>) {
        let Some(w) = self.items.get_mut(&k).filter(|w| !w.locked && w.owner.is_none()) else { return };
        if pinned && !w.pinned {
            w.before = Some((w.float, w.spot));
        }
        // Popped back in, it is as it was.
        let (float, spot) = match w.before.take_if(|_| !pinned) {
            Some((float, was)) => (float, was),
            None => (pinned, spot.unwrap_or(w.spot)),
        };
        (w.pinned, w.float, w.full, w.passing, w.spot) = (pinned, float, Full::No, false, spot);
        self.settle();
    }

    /// A window that floats, or fills its workspace, lies here now. It belongs to the monitor under its middle.
    pub fn moved(&mut self, k: Key, r: Rect) {
        let m = self.near(r.x + r.w / 2, r.y + r.h / 2);
        let place = m.map(|m| self.monitors[m].front());
        let home = self.items.get(&k).and_then(|w| self.home(w.place));
        let dialog = self.items.contains_key(&k) && self.family(k) != k;
        let Some(w) = self.items.get_mut(&k) else { return };
        w.spot = r;
        if dialog {
            return self.settle();
        }
        if let Some(p) = place.filter(|_| m != home) {
            (w.place, w.old) = (p, None);
            self.at = if self.hand.is_none() { m.unwrap() } else { self.at };
        }
        self.settle();
    }

    // ---- the hand ----

    /// Takes a tile out of the layout, into the hand.
    pub fn lift(&mut self, k: Key, at: Rect) {
        (self.hand, self.held) = (Some(k), at);
        self.settle();
    }

    pub fn carry(&mut self, k: Key, to: Rect) {
        if self.hand == Some(k) {
            self.held = to;
        } else if let Some(w) = self.items.get_mut(&k) {
            w.spot = to;
        }
    }

    /// What the hand has comes along when the user goes to another workspace or monitor meanwhile, and stays in use. A dialog
    /// brings its window.
    pub fn along(&mut self, k: Key) {
        let Some(w) = self.items.get(&k).filter(|w| !w.small) else { return };
        // One that is popped out belongs to the workspace below a special one.
        let front = if w.pinned { self.here().place() } else { self.here().front() };
        if w.place == front && (self.focus() == Some(k) || w.pinned && self.here().special().is_some()) {
            return;
        }
        for k in [self.family(k), k] {
            let w = self.items.get_mut(&k).unwrap();
            (w.place, w.old) = (front, None);
        }
        self.uses(k);
        self.settle();
    }

    /// Puts what is in the hand back to where it was.
    pub fn call_off(&mut self, k: Key, place: i32, spot: Rect) {
        self.hand = None;
        if self.items.contains_key(&k) {
            let root = self.family(k);
            self.items.get_mut(&root).unwrap().place = place;
            let w = self.items.get_mut(&k).unwrap();
            (w.place, w.spot) = (place, spot);
        }
        self.settle();
    }

    /// Puts a window into the layout next to the one at this point, on the side the point is nearest to.
    pub fn drop_at(&mut self, k: Key, x: i32, y: i32) {
        self.hand = None;
        let m = self.under(x, y).unwrap_or(self.at);
        let front = self.monitors[m].front();
        self.at = m;
        for s in self.spaces.values_mut() {
            if s.tree.has(k) {
                s.tree.remove(k);
            }
        }
        let Some(w) = self.items.get_mut(&k) else { return };
        (w.place, w.old) = (front, None);
        let tree = self.with(k, m, x, y);
        self.spaces.entry(front).or_default().tree = tree;
        self.uses(k);
        self.settle();
    }

    /// Where a window in the hand would go if it were let go of here.
    pub fn landing(&self, k: Key, x: i32, y: i32) -> Option<Rect> {
        let m = self.under(x, y)?;
        let mut t = self.with(k, m, x, y);
        t.place(self.work(m));
        t.frames(self.gaps(self.monitors[m].scale)).into_iter().find(|f| f.0 == k).map(|f| f.1)
    }

    /// The layout in front on a monitor with one more window in it, beside the one at this point.
    fn with(&self, k: Key, m: usize, x: i32, y: i32) -> Tree {
        let mut t = self.layout(self.monitors[m].front());
        if t.has(k) {
            t.remove(k);
        }
        let work = self.work(m);
        t.place(work);
        // On the bar, or at the very edge, it is the nearest window that is meant.
        let (x, y) = (x.clamp(work.x + 1, work.right() - 2), y.clamp(work.y + 1, work.bottom() - 2));
        match t.at(x, y) {
            Some((beside, r)) => {
                let (dx, dy) = ((x - r.x) as f32 / r.w as f32 - 0.5, (y - r.y) as f32 / r.h as f32 - 0.5);
                let side = match dx.abs() > dy.abs() {
                    true if dx < 0.0 => Side::Left,
                    true => Side::Right,
                    false if dy < 0.0 => Side::Up,
                    false => Side::Down,
                };
                t.insert(k, Some(beside), Some(side));
            }
            None => t.insert(k, None, None),
        }
        t
    }

    /// Whether the hand has it, and no layout.
    pub fn in_hand(&self, k: Key) -> bool {
        self.hand == Some(k)
    }

    /// Moves the splits around a tile: by the corner in the hand, or the nearest ones.
    pub fn resize(&mut self, k: Key, dx: i32, dy: i32, corner: Option<(bool, bool)>) {
        if self.tiled(k) {
            let place = self.items[&k].place;
            self.spaces.get_mut(&place).unwrap().tree.resize(k, dx, dy, corner);
        } else if let Some(w) = self.items.get_mut(&k).filter(|w| !w.locked) {
            w.spot = Rect { w: (w.spot.w + dx).max(160), h: (w.spot.h + dy).max(100), ..w.spot };
        }
        self.settle();
    }

    /// Lays a workspace out as it was before a restart, when all its tiles are back.
    pub fn relay(&mut self, place: i32, was: &HashMap<Key, Rect>) {
        let Some(s) = self.spaces.get_mut(&place) else { return };
        let keys = s.tree.keys();
        let wanted: Vec<(Key, Rect)> = keys.iter().filter_map(|k| Some((*k, *was.get(k)?))).collect();
        if wanted.len() > 1 && wanted.len() == keys.len() {
            s.tree.rebuild(&wanted);
        }
        self.settle();
    }

    // ---- monitors ----

    /// These monitors are there now. Workspaces of one that went wait on the main one until it returns, and the window in use
    /// stays so wherever it is.
    pub fn screens(&mut self, found: Vec<Found>) {
        if found.is_empty() {
            return;
        }
        let focus = self.focus();
        let was = self.monitors.get(self.at).map(|m| m.id);
        self.showed.extend(self.monitors.iter().map(|m| (m.id, (m.active, m.former, m.special))));
        let before: Vec<(i32, Rect)> = self.monitors.iter().map(|m| (m.id, m.area)).collect();
        self.monitors.clear();
        for s in found {
            let id = self.known.iter().position(|n| *n == s.name).unwrap_or_else(|| {
                self.known.push(s.name.clone());
                self.known.len() - 1
            }) as i32;
            let was = self.showed.get(&id).copied().unwrap_or((1, 1, None));
            self.monitors.push(Monitor {
                id,
                name: s.name,
                area: s.area,
                main: s.main,
                scale: s.scale,
                active: was.0,
                former: was.1,
                special: was.2,
            });
        }
        let main = self.monitors.iter().position(|m| m.main).unwrap_or(0);
        self.at = self.monitors.iter().position(|m| Some(m.id) == was).unwrap_or(main);
        // What lay somewhere on a monitor lies there still, wherever that is now, or on the main one while it is gone. That
        // may be smaller, so what is away from home gets back what it had there, unless it has been moved since.
        for (k, w) in self.items.iter_mut().filter(|(_, w)| !w.spot.empty()) {
            let away = self.strayed.get(k).filter(|s| s.now == w.spot).cloned();
            if let Some((s, m)) = away.as_ref().and_then(|s| Some((s, self.monitors.iter().find(|m| m.id == s.id)?))) {
                w.spot = s.was.shift(m.area.x, m.area.y);
                self.strayed.remove(k);
                continue;
            }
            let (x, y) = (w.spot.x + w.spot.w / 2, w.spot.y + w.spot.h / 2);
            let Some((id, from)) = before.iter().find(|b| b.1.has(x, y)) else { continue };
            let home = self.monitors.iter().find(|m| m.id == *id);
            match (home, away) {
                (Some(_), None) => drop(self.strayed.remove(k)),
                (None, None) => {
                    let _ =
                        self.strayed.insert(*k, Strayed { id: *id, was: w.spot.shift(-from.x, -from.y), now: w.spot });
                }
                _ => {}
            }
            let to = home.unwrap_or(&self.monitors[main]).area;
            w.spot = w.spot.shift(to.x - from.x, to.y - from.y);
        }
        // Those that waited go home.
        for (here, home) in std::mem::take(&mut self.guests) {
            if self.monitors.iter().any(|m| m.id == home / 100) {
                self.rehouse(here, home);
            } else {
                self.guests.push((here, home));
            }
        }
        if self.guests.is_empty() {
            for (id, before, since) in std::mem::take(&mut self.lent) {
                if let Some(m) = self.monitors.iter_mut().find(|m| m.id == id && m.active == since) {
                    m.active = before;
                }
            }
        }
        // Those that lost their monitor move in after the main one's own.
        let main = self.monitors[main].id;
        let mut lost: Vec<i32> = self
            .items
            .values()
            .map(|w| w.place)
            .filter(|p| *p < SPECIAL && !self.monitors.iter().any(|m| m.id == p / 100))
            .collect();
        lost.sort();
        lost.dedup();
        for home in lost {
            let used = |slot: i32| self.items.values().any(|w| w.place == main * 100 + slot);
            let slot = (1..=10).rev().find(|s| used(*s)).map_or(1, |s| s + 1);
            let slot = if slot > 10 { (1..=10).find(|s| !used(*s)).unwrap_or(10) } else { slot };
            self.rehouse(home, main * 100 + slot);
            // One that was a guest already keeps its first home.
            match self.guests.iter_mut().find(|g| g.0 == home) {
                Some(g) => g.0 = main * 100 + slot,
                None => self.guests.push((main * 100 + slot, home)),
            }
        }
        // What fills a monitor fills the one its workspace is on now. The scratchpad and the console belong to none.
        for k in self.items.iter().filter(|(_, w)| !w.cover.empty()).map(|(k, _)| *k).collect::<Vec<_>>() {
            let w = &self.items[&k];
            let (x, y) = (w.cover.x + w.cover.w / 2, w.cover.y + w.cover.h / 2);
            let there =
                || before.iter().find(|b| b.1.has(x, y)).and_then(|b| self.monitors.iter().position(|m| m.id == b.0));
            let m = if w.place < SPECIAL { self.home(w.place) } else { there() };
            let area = m.or(self.monitors.iter().position(|m| m.main)).map(|m| self.monitors[m].area);
            self.items.get_mut(&k).unwrap().cover = area.unwrap_or_default();
        }
        if let Some(p) = focus.map(|k| self.items[&k].place).filter(|p| *p < SPECIAL) {
            if self.shows(p).is_none() {
                if let Some(m) = self.monitors.iter_mut().find(|m| m.id == p / 100) {
                    if !self.lent.iter().any(|l| l.0 == m.id) {
                        self.lent.push((m.id, m.active, p % 100));
                    }
                    (m.former, m.active) = (m.active, p % 100);
                }
            }
            self.at = self.shows(p).unwrap_or(self.at);
        }
        self.settle();
        if let Some((k, m)) =
            focus.and_then(|k| Some((k, self.monitors.iter().position(|m| m.front() == self.items[&k].place)?)))
        {
            self.at = m;
            if self.focus() != Some(k) {
                self.uses(k);
            }
        }
        for (k, s) in self.strayed.iter_mut() {
            s.now = self.items.get(k).map_or(s.now, |w| w.spot);
        }
    }

    /// Gives a whole workspace another number.
    fn rehouse(&mut self, from: i32, to: i32) {
        if from == to {
            return;
        }
        let empty = !self.items.values().any(|w| w.place == to);
        if let Some(s) = self.spaces.remove(&from).filter(|_| empty) {
            self.spaces.insert(to, s);
        }
        for w in self.items.values_mut().filter(|w| w.place == from) {
            w.place = to;
        }
        let Some(m) = self.home(to) else { return };
        for k in self
            .items
            .iter()
            .filter(|(_, w)| w.place == to && w.full != Full::Own && !w.spot.empty())
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
        {
            let spot = self.onto(self.items[&k].spot, m);
            self.items.get_mut(&k).unwrap().spot = spot;
        }
    }

    /// What each monitor is to show, by its name; from before a restart.
    pub fn reopen(&mut self, views: &[(String, i32)]) {
        for (name, slot) in views {
            if let Some(m) = self.monitors.iter_mut().find(|m| m.name == *name) {
                m.active = (*slot).clamp(1, 10);
            }
        }
        self.settle();
    }

    // ---- commands ----

    /// The monitor beside the one in use.
    fn beside(&self, side: Side) -> Option<usize> {
        let all: Vec<(Key, Rect, u64)> = self.monitors.iter().enumerate().map(|(i, m)| (i as Key, m.area, 0)).collect();
        towards(self.here().area, side, &all).map(|i| i as usize)
    }

    fn neighbour(&self, k: Key, side: Side) -> Option<Key> {
        let w = self.items.get(&k)?;
        let i = self.shows(w.place)?;
        if self.tiled(k) {
            let used = |k: Key| self.items.get(&k).map_or(0, |w| w.used);
            let shares: Vec<(Key, Rect, u64)> =
                self.spaces[&w.place].tree.shares().into_iter().map(|(k, r)| (k, r, used(k))).collect();
            let own = shares.iter().find(|s| s.0 == k)?.1;
            return towards(own, side, &shares);
        }
        let front = self.monitors[i].front();
        let all = self.lay(front, i);
        let own = all.iter().find(|a| a.0 == k)?.1;
        let others: Vec<(Key, Rect, u64)> =
            all.into_iter().filter(|a| a.0 != k).map(|(k, r)| (k, r, self.items[&k].used)).collect();
        beyond(own, side, &others)
    }

    /// Takes a window to another workspace, and the user with it when `follow` is set.
    fn send(&mut self, k: Key, place: i32, follow: bool) -> Go {
        if self.items[&k].place == place {
            return Go::default();
        }
        self.give(k, place);
        if follow {
            return self.take(k);
        }
        Go::default()
    }

    /// Carries out a command such as `focus left` or `move 3 silent`. `None` when it is not one.
    pub fn run(&mut self, line: &str) -> Option<Go> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let word = |i: usize| words.get(i).copied().unwrap_or_default();
        let number = |i: usize| word(i).parse::<i32>().ok();
        let side = Side::parse(word(1));
        let used = self.focus();
        let place = self.here().front();
        let go = match (word(0), side, used) {
            ("focus", Some(s), _) => match used.and_then(|k| self.neighbour(k, s)) {
                Some(k) => self.take(k),
                None => match self.beside(s) {
                    Some(m) => self.visit(self.monitors[m].front()),
                    None => Go::default(),
                },
            },
            ("focus", None, _) => {
                // Around the windows in view, in the order they lie.
                let mut all: Vec<(i32, i32, Key)> =
                    self.lay(place, self.at).into_iter().map(|(k, r)| (r.x, r.y, k)).collect();
                all.sort();
                if all.is_empty() {
                    return Some(Go::default());
                }
                let step = if word(1) == "previous" { all.len() - 1 } else { 1 };
                let i = all.iter().position(|a| Some(a.2) == used).map_or(0, |i| (i + step) % all.len());
                self.take(all[i].2)
            }
            ("swap", Some(s), Some(k)) => match self.neighbour(k, s).filter(|o| self.tiled(k) && self.tiled(*o)) {
                Some(o) => {
                    self.spaces.get_mut(&place).unwrap().tree.swap(k, o);
                    self.settle();
                    Go { warp: true, ..Default::default() }
                }
                None => match self.beside(s) {
                    Some(m) => self.send(k, self.monitors[m].front(), true),
                    None => Go::default(),
                },
            },
            ("move", Some(s), Some(k)) => match self.beside(s) {
                Some(m) => self.send(k, self.monitors[m].front(), true),
                None => Go::default(),
            },
            ("move", None, Some(k)) => {
                let to = match NAMES.iter().position(|n| *n == word(1)) {
                    Some(n) => SPECIAL + n as i32,
                    None => self.here().slot(number(1).unwrap_or(1).clamp(1, 10)),
                };
                self.send(k, to, word(2) != "silent" && to < SPECIAL)
            }
            ("workspace", Some(s), _) => {
                // The whole workspace goes to the monitor beside this one.
                let Some(to) = self.beside(s).filter(|_| place < SPECIAL) else { return Some(Go::default()) };
                let id = self.monitors[to].id;
                let free = |n: i32| !self.items.values().any(|w| w.place == id * 100 + n);
                if let Some(slot) = Some(place % 100).filter(|n| free(*n)).or((1..=10).find(|n| free(*n))) {
                    self.rehouse(place, id * 100 + slot);
                    let own = self.here().id;
                    let left = (1..=10).find(|n| self.items.values().any(|w| w.place == own * 100 + n)).unwrap_or(1);
                    self.monitors[self.at].active = left;
                    let m = &mut self.monitors[to];
                    (m.active, m.special) = (slot, None);
                    let go = self.visit(id * 100 + slot);
                    return Some(go);
                }
                Go::default()
            }
            ("workspace", None, _) => {
                let m = self.here();
                let all = self.occupied(m);
                let i = all.iter().position(|s| *s == m.active).unwrap_or(0);
                let slot = match word(1) {
                    "next" => all[(i + 1) % all.len()],
                    "previous" => all[(i + all.len() - 1) % all.len()],
                    "former" => m.former,
                    _ => number(1).unwrap_or(1).clamp(1, 10),
                };
                let to = m.slot(slot);
                self.visit(to)
            }
            ("monitor", s, _) => {
                let n = self.monitors.len();
                let to =
                    s.map_or(Some((self.at + if word(1) == "previous" { n - 1 } else { 1 }) % n), |s| self.beside(s));
                match to {
                    Some(m) => self.visit(self.monitors[m].front()),
                    None => Go::default(),
                }
            }
            ("special", ..) => {
                let n = NAMES.iter().position(|n| *n == word(1)).unwrap_or(0);
                let to = SPECIAL + n as i32;
                if self.here().special == Some(to) {
                    self.monitors[self.at].special = None;
                    let below = self.here().place();
                    Go { slide: Some((self.at, (0.0, 0.2))), ..self.visit(below) }
                } else if self.items.values().any(|w| w.place == to && !w.small) {
                    if let Some(m) = self.monitors.iter_mut().find(|m| m.special == Some(to)) {
                        // It comes over from the other monitor.
                        m.special = None;
                    }
                    self.visit(to)
                } else {
                    // Open but empty, it would only swallow the next window unseen.
                    Go { empty: Some(n), ..Default::default() }
                }
            }
            ("close", _, Some(k)) => Go { close: Some(k), ..Default::default() },
            ("minimise", _, Some(k)) => {
                self.sink(k);
                self.wish += 1;
                Go::default()
            }
            ("float", _, Some(k)) => {
                let (w, at) = (&self.items[&k], self.rect(k));
                let work = self.work(self.home(w.place).unwrap_or(self.at));
                // It goes where it floated before. The first time it keeps its middle and becomes a little smaller, so that it
                // reads as lifted.
                let mine = w.float || w.spot.w > 0 && w.spot.w < work.w * 9 / 10 && w.spot != at;
                let (float, spot) = (!w.float, if mine { w.spot } else { at.grow(-at.w.min(at.h) / 12) });
                // One that comes out of the layout shows its title.
                let (sw, sh) = (spot.w.min(work.w), spot.h.min(work.h));
                let spot = if float {
                    Rect::new(spot.x.clamp(work.x, work.right() - sw), spot.y.clamp(work.y, work.bottom() - sh), sw, sh)
                } else {
                    spot
                };
                self.set_float(k, float, Some(spot));
                self.uses(k);
                self.settle();
                Go { warp: true, ..Default::default() }
            }
            ("pop", _, Some(k)) => {
                let (pinned, a) = (!self.items[&k].pinned, self.work(self.at));
                if pinned && place >= SPECIAL {
                    // It belongs to the workspace below, or it would go with the special one.
                    self.items.get_mut(&k).unwrap().place = self.here().place();
                }
                let (sw, sh) = (1300.min(a.w - 80), 900.min(a.h - 80));
                let mut spot = Rect::new(a.x + (a.w - sw) / 2, a.y + (a.h - sh) / 2, sw, sh);
                // A second one does not lie exactly on the first.
                while self.items.iter().any(|(j, w)| *j != k && w.pinned && (w.spot.x, w.spot.y) == (spot.x, spot.y))
                    && spot.bottom() + 48 <= a.bottom()
                {
                    spot = spot.shift(48, 48);
                }
                self.set_pinned(k, pinned, pinned.then_some(spot));
                self.uses(k);
                self.settle();
                Go { warp: true, ..Default::default() }
            }
            ("full" | "maximise", _, Some(k)) => {
                self.fill(k, if word(0) == "full" { Full::Screen } else { Full::Work });
                Go { warp: true, ..Default::default() }
            }
            ("split", _, Some(k)) => {
                if let Some(s) = self.spaces.get_mut(&place) {
                    s.tree.turn(k);
                }
                self.settle();
                Go { warp: true, ..Default::default() }
            }
            ("resize", _, Some(k)) => {
                self.resize(k, number(1).unwrap_or(0), number(2).unwrap_or(0), None);
                Go { warp: true, ..Default::default() }
            }
            ("group", s, Some(k)) if self.tiled(k) => {
                let into = s.and_then(|s| self.neighbour(k, s));
                let t = &mut self.spaces.get_mut(&place).unwrap().tree;
                let mates = t.mates(k);
                let i = mates.iter().position(|m| *m == k).unwrap_or(0);
                let to = match (word(1), number(1)) {
                    _ if s.is_some() => {
                        if let Some(o) = into {
                            t.join(k, o);
                        }
                        None
                    }
                    ("out", _) => {
                        t.leave(k);
                        None
                    }
                    ("next", _) => mates.get((i + 1) % mates.len().max(1)),
                    ("previous", _) => mates.get((i + mates.len().max(1) - 1) % mates.len().max(1)),
                    (_, Some(n)) => mates.get((n as usize).wrapping_sub(1)),
                    _ => {
                        t.group(k);
                        None
                    }
                };
                match to.copied() {
                    Some(o) => Go { still: true, warp: false, ..self.take(o) },
                    None => {
                        self.uses(k);
                        self.settle();
                        Go { warp: true, ..Default::default() }
                    }
                }
            }
            ("layout", ..) => {
                let loose = !self.loose(place);
                if loose {
                    // Everything floats from where it is.
                    for (k, r) in self.lay(place, self.at) {
                        if self.sits(k) {
                            self.items.get_mut(&k).unwrap().spot = r;
                        }
                    }
                }
                self.spaces.entry(place).or_default().loose = Some(loose);
                self.settle();
                Go { warp: true, ..Default::default() }
            }
            ("gaps", ..) => {
                self.tight = !self.tight;
                self.settle();
                Go { warp: true, ..Default::default() }
            }
            ("window", ..) => match word(1).parse::<Key>().ok().filter(|k| self.items.contains_key(k)) {
                Some(k) if word(2) == "close" => Go { close: Some(k), ..Default::default() },
                Some(k) if word(2) == "minimise" => {
                    self.sink(k);
                    Go::default()
                }
                Some(k) => self.take(k),
                None => Go::default(),
            },
            // Known, but there is no window for it to act on.
            (
                "swap" | "move" | "close" | "minimise" | "float" | "pop" | "full" | "maximise" | "split" | "resize"
                | "group",
                ..,
            ) => Go::default(),
            _ => return None,
        };
        Some(go)
    }

    /// Where a window is now, or would be.
    pub fn rect(&self, k: Key) -> Rect {
        let Some(w) = self.items.get(&k) else { return Rect::default() };
        self.home(w.place).and_then(|i| self.lay(w.place, i).into_iter().find(|l| l.0 == k)).map_or(w.spot, |l| l.1)
    }

    /// Every rule that must hold, for the tests. Says which one does not.
    #[cfg(test)]
    pub fn check(&self) -> Result<(), String> {
        let bad = |s: String| Err(s);
        for (k, w) in &self.items {
            let homes: Vec<i32> = self.spaces.iter().filter(|(_, s)| s.tree.has(*k)).map(|(p, _)| *p).collect();
            if homes != if self.sits(*k) { vec![w.place] } else { vec![] } {
                return bad(format!(
                    "{k} belongs to {} (sits {}) and is in the layouts of {homes:?}",
                    w.place,
                    self.sits(*k)
                ));
            }
            if self.home(w.place).is_none() {
                return bad(format!("{k} is on {}, which has no monitor", w.place));
            }
            if w.place != self.items[&self.family(*k)].place {
                return bad(format!("{k} is not where its window is"));
            }
            if w.pinned && (!w.float || w.place != self.monitors[self.home(w.place).unwrap()].place()) {
                return bad(format!("{k} is popped out, but not where its monitor is"));
            }
        }
        for (p, s) in &self.spaces {
            if let Some(k) = s.tree.keys().iter().find(|k| !self.items.contains_key(k)) {
                return bad(format!("the layout of {p} holds {k}, which is gone"));
            }
        }
        for m in &self.monitors {
            if m.special.is_some_and(|s| !self.items.values().any(|w| w.place == s && !w.small)) {
                return bad("an empty special workspace is open".into());
            }
        }
        for s in 0..NAMES.len() as i32 {
            if self.monitors.iter().filter(|m| m.special == Some(SPECIAL + s)).count() > 1 {
                return bad("a special workspace is open twice".into());
            }
        }
        for (k, r, i) in self.plan() {
            if self.hand != Some(k) && self.family(k) == k && !self.monitors[i].area.has(r.x + r.w / 2, r.y + r.h / 2) {
                return bad(format!("{k} belongs to monitor {i} and lies at {r:?}"));
            }
            if !self.seen(k) {
                return bad(format!("{k} is in the plan and not in view"));
            }
        }
        if let Some(f) = self.focus() {
            if !self.seen(f) {
                return bad(format!("{f} is in use and cannot be seen"));
            }
            let order: Vec<Key> = self.stack().into_iter().map(|s| s.0).collect();
            let (at, r) = (order.iter().position(|k| *k == f).unwrap(), self.rect(f));
            let over = order[at + 1..].iter().find(|k| {
                self.items[k].place == self.items[&f].place
                    && self.rect(**k).cut(r) == r
                    && !self.items[k].float
                    && self.items[k].owner.is_none()
            });
            if let Some(o) = over {
                let all: Vec<String> = self
                    .items
                    .iter()
                    .filter(|(_, w)| w.place == self.items[&f].place)
                    .map(|(k, w)| {
                        format!(
                            "{k}: float {} pinned {} small {} {:?} used {} {:?}",
                            w.float,
                            w.pinned,
                            w.small,
                            w.full,
                            w.used,
                            self.rect(*k)
                        )
                    })
                    .collect();
                return bad(format!(
                    "{f} is in use and lies wholly below {o}\n{}\n{:?}",
                    all.join("\n"),
                    self.spaces.get(&self.items[&f].place).map(|s| s.tree.clone())
                ));
            }
        } else if self.items.values().any(|w| w.place == self.here().front() && !w.small && !w.passing) {
            return bad("there are windows, and none is in use".into());
        }
        Ok(())
    }
}

/// Decides, from facts alone, what a change of the window in front means: whether the user or a program went there, or whether
/// Windows only picked it because the one before is gone. There is one of these, and one place that acts on it.
#[derive(Default, Debug)]
pub struct Keyboard {
    /// Who should have it, and the number of the wish for it.
    want: (Key, u64),
    /// Asked for, and Windows has not shown it yet.
    owed: bool,
    tries: u8,
    /// Who was last seen to have it.
    seen: Key,
}

/// Zero stands for no window: the bare desktop.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    /// Who should have it: something of the shell's that is open, or else the window in use.
    pub want: (Key, u64),
    /// Who is in front, as Windows says. Zero when nobody is, between two windows.
    pub now: Key,
    /// That is the bare desktop.
    pub desktop: bool,
    /// That is a window of the desk, and not minimised.
    pub known: bool,
    /// That is one of the shell's own.
    pub ours: bool,
    /// The one before is still there to be seen.
    pub there: bool,
    /// Some window has just gone. Windows then puts the next in front, even when that one was not in front itself.
    pub passing: bool,
    /// Windows has said so itself, or it still is after a while. When a program with several windows comes forward, another of
    /// them is in front for a moment.
    pub sure: bool,
    /// A mouse button is down.
    pub button: bool,
    /// Something of the shell's is open, and the user types into it. Only the user can go elsewhere then.
    pub held: bool,
}

#[derive(PartialEq, Debug)]
pub enum Verdict {
    /// All is well, or somebody has it who may keep it.
    Fine,
    /// Windows is to give it to this one; zero is the desktop. Then the question is to be asked again.
    Give(Key),
    /// The user or a program went to this window.
    Went(Key),
    /// The user clicked the bare desktop.
    Desktop,
    /// It has gone to a window that is not ours to arrange.
    Away,
    /// Nobody has it for the moment. Ask again.
    Wait,
}

/// How often Windows is asked for the same thing. Where an administrator's window has the keyboard, asking is no use.
const TRIES: u8 = 6;

impl Keyboard {
    pub fn judge(&mut self, f: Facts) -> Verdict {
        if f.want != self.want {
            (self.want, self.owed, self.tries) = (f.want, true, 0);
        }
        let want = self.want.0;
        if f.now == want || want == 0 && f.desktop {
            (self.owed, self.tries, self.seen) = (false, 0, f.now);
            return Verdict::Fine;
        }
        if f.now == 0 && self.tries >= TRIES {
            return Verdict::Wait;
        }
        let new = f.now != self.seen && f.now != 0;
        // The hand on a window outweighs what was asked for before.
        let clicked = new && f.button && !f.ours;
        if self.owed && !clicked {
            if self.tries < TRIES {
                self.tries += 1;
                return Verdict::Give(want);
            }
            // Windows will not have it, as below a question about rights.
            self.owed = false;
        }
        if !new {
            return if f.now == 0 { Verdict::Wait } else { Verdict::Fine };
        }
        if f.held && !clicked && !f.ours && self.tries < TRIES {
            // A program has come forward on its own. It is not what the user is typing for.
            (self.owed, self.tries) = (true, self.tries + 1);
            return Verdict::Give(want);
        }
        if f.known && f.there && !f.passing && !f.sure && !clicked {
            return Verdict::Wait;
        }
        self.seen = f.now;
        if f.ours {
            return Verdict::Fine;
        }
        if (!f.there || f.passing) && !clicked && (f.known || f.desktop) {
            // Windows took the next best.
            (self.owed, self.tries) = (true, 1);
            return Verdict::Give(want);
        }
        if f.known {
            self.owed = false;
            return Verdict::Went(f.now);
        }
        if f.desktop { Verdict::Desktop } else { Verdict::Away }
    }

    /// Whom to ask Windows for right now, when that has just changed.
    pub fn due(&mut self, want: (Key, u64)) -> Option<Key> {
        if want == self.want {
            return None;
        }
        (self.want, self.owed, self.tries) = (want, true, 1);
        Some(want.0)
    }

    /// Who was last seen to have it.
    pub fn seen(&self) -> Key {
        self.seen
    }

    /// Lets whoever has it keep it, though something else should have it from now on.
    pub fn leave(&mut self, want: (Key, u64)) {
        (self.want, self.owed) = (want, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % n.max(1)
        }
    }

    fn screen(name: &str, x: i32, main: bool) -> Found {
        Found { name: name.into(), area: Rect::new(x, 0, 2560, 1440), main, scale: 1.0 }
    }

    fn desk() -> Desk {
        let mut d = Desk::new(Look {
            gaps: Gaps { inner: 5, outer: 10, border: 2, tabs: 30 },
            top: 44.0,
            bottom: 0.0,
            tile: true,
        });
        d.screens(vec![screen("left", -2560, false), screen("right", 0, true)]);
        d
    }

    fn new(place: i32, float: bool, takes: bool) -> New {
        New { place, float, small: false, own: false, spot: Rect::new(300, 300, 800, 500), owner: None, takes }
    }

    const COMMANDS: [&str; 52] = [
        "focus left",
        "focus right",
        "focus up",
        "focus down",
        "focus next",
        "focus previous",
        "swap left",
        "swap right",
        "swap up",
        "move left",
        "move right",
        "move 1",
        "move 2",
        "move 3 silent",
        "move 4 silent",
        "move scratch",
        "move console",
        "workspace left",
        "workspace right",
        "workspace 1",
        "workspace 2",
        "workspace 3",
        "workspace 4",
        "workspace next",
        "workspace previous",
        "workspace former",
        "monitor next",
        "monitor left",
        "special scratch",
        "special console",
        "minimise",
        "float",
        "float",
        "pop",
        "full",
        "maximise",
        "split",
        "resize 100 0",
        "resize 0 -100",
        "resize -300 0",
        "group",
        "group",
        "group left",
        "group right",
        "group out",
        "group next",
        "group 2",
        "layout",
        "gaps",
        "workspace 5",
        "monitor right",
        "nonsense",
    ];

    /// One thing that may happen on a desk, commands and all else.
    fn act(d: &mut Desk, dice: &mut Dice, next: &mut Key) -> String {
        let keys: Vec<Key> = d.items().map(|i| i.0).collect();
        let some = |dice: &mut Dice| (!keys.is_empty()).then(|| keys[dice.roll(keys.len())]);
        match dice.roll(100) {
            0..=9 if keys.len() < 12 => {
                *next += 1;
                let own = dice.roll(20) == 0;
                let n = New {
                    place: d.here().front(),
                    float: dice.roll(4) == 0,
                    small: dice.roll(15) == 0,
                    own,
                    spot: Rect::new(dice.roll(4000) as i32 - 2560, 200, 700, 400),
                    owner: d.focus().filter(|_| dice.roll(8) == 0),
                    takes: dice.roll(5) > 0,
                };
                d.add(*next, n);
                format!("new {next}")
            }
            10..=16 => some(dice).map_or(String::new(), |k| {
                d.remove(k);
                format!("remove {k}")
            }),
            17..=24 => some(dice).map_or(String::new(), |k| {
                d.went(k);
                assert_eq!(d.focus(), Some(k), "went to {k}");
                format!("went {k}")
            }),
            25..=28 => some(dice).map_or(String::new(), |k| {
                if d.get(k).unwrap().small() {
                    d.rise(k)
                } else {
                    d.sink(k)
                }
                format!("small {k}")
            }),
            29..=31 => some(dice).map_or(String::new(), |k| {
                let on = d.get(k).unwrap().full() != Full::Own;
                let x = d.monitors()[dice.roll(d.monitors().len())].area;
                if !d.get(k).unwrap().small() {
                    d.own(k, on, x);
                }
                format!("own {k} {on}")
            }),
            32..=35 => some(dice).filter(|k| !d.get(*k).unwrap().small()).map_or(String::new(), |k| {
                let (x, y) = (dice.roll(5000) as i32 - 2500, dice.roll(1440) as i32);
                // The hand takes hold of a window by going to it.
                d.went(k);
                if d.tiled(k) {
                    d.lift(k, d.rect(k));
                    d.check().unwrap();
                    d.carry(k, Rect::new(x, y, 600, 400));
                    let from = d.get(k).unwrap().place();
                    if dice.roll(3) == 0 {
                        let to = d.here().slot(1 + dice.roll(4) as i32);
                        if dice.roll(2) == 0 {
                            d.attend(dice.roll(d.monitors().len()));
                        }
                        d.visit(to);
                        d.along(k);
                        assert!(
                            d.focus() == Some(k),
                            "what the hand has is in use: {k} at {} not {:?} from {from} to {to} {:?}",
                            d.items[&k].place,
                            d.focus(),
                            d.items
                                .iter()
                                .filter(|(_, w)| w.place == d.here().front())
                                .map(|(k, w)| (*k, w.turn(), w.owner, w.small))
                                .collect::<Vec<_>>()
                        );
                        d.check().unwrap();
                        assert!(
                            d.plan().iter().any(|p| p.0 == k),
                            "what the hand has is seen: {k} from {from} to {to}, now {} family {} {:?}",
                            d.get(k).unwrap().place(),
                            d.family(k),
                            d.monitors().iter().map(|m| (m.place(), m.special())).collect::<Vec<_>>()
                        );
                    }
                    match dice.roll(3) {
                        0 => d.call_off(k, from, Rect::new(300, 300, 500, 500)),
                        1 => d.remove(k),
                        _ => d.drop_at(k, x, y),
                    }
                } else {
                    d.moved(k, Rect::new(x, y, 600, 400));
                }
                format!("drag {k} to {x} {y}")
            }),
            36 => some(dice).map_or(String::new(), |k| {
                d.needs(k, (dice.roll(1500) as i32, dice.roll(900) as i32));
                format!("needs {k}")
            }),
            37 => some(dice).map_or(String::new(), |k| {
                let to = [1, 2, 101, 103, SPECIAL][dice.roll(5)];
                if to >= SPECIAL || d.monitors().iter().any(|m| m.id() == to / 100) {
                    d.give(k, to);
                }
                format!("give {k} to {to}")
            }),
            38 => {
                d.attend(dice.roll(d.monitors().len()));
                "attend".into()
            }
            39 => {
                // A monitor goes or comes back.
                let all = [
                    vec![screen("left", -2560, false), screen("right", 0, true)],
                    vec![screen("left", 0, true)],
                    vec![screen("right", 0, true)],
                ];
                let n = dice.roll(3);
                let focus = d.focus();
                d.screens(all.into_iter().nth(n).unwrap());
                if focus.is_some_and(|k| {
                    d.get(k).unwrap().place() < SPECIAL && !d.get(k).unwrap().pinned && d.here().special().is_none()
                }) {
                    assert_eq!(
                        d.focus(),
                        focus,
                        "the window in use stays so when monitors change: in front is {}, {:?}",
                        d.here().front(),
                        d.items
                            .iter()
                            .filter(|(k, _)| Some(**k) == focus || Some(**k) == d.focus())
                            .map(|(k, w)| (*k, w.place, w.float, w.pinned, w.passing, w.full, w.used, w.owner, w.spot))
                            .collect::<Vec<_>>()
                    );
                }
                format!("screens {n}")
            }
            _ => {
                let c = COMMANDS[dice.roll(COMMANDS.len())];
                d.run(c);
                c.into()
            }
        }
    }

    #[test]
    fn a_million_things_happen_and_no_rule_is_ever_broken() {
        let rounds = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(400);
        for seed in 1..=rounds {
            let (mut d, mut dice, mut next, mut log) = (desk(), Dice((seed as u64 * 0x9E37_79B9) | 1), 0, Vec::new());
            for _ in 0..500 {
                let what = act(&mut d, &mut dice, &mut next);
                if !what.is_empty() {
                    log.push(what);
                }
                if let Err(e) = d.check() {
                    panic!(
                        "seed {seed}, after {} things: {e}\n{}",
                        log.len(),
                        log[log.len().saturating_sub(12)..].join("\n")
                    );
                }
            }
        }
    }

    #[test]
    fn commands_can_use_the_pointer_without_switching_keyboard_focus() {
        let mut d = desk();
        d.add(1, new(1, false, true));
        d.add(2, new(101, false, true));
        let before = d.wanted();
        let order = d.recent();
        let left = d.command_monitor(Some((-1, 400)));
        assert_eq!(d.monitors()[left].place(), 1);
        assert_eq!(d.command_monitor(Some((0, 400))), 1);
        assert_eq!(d.command_monitor(None), 1);
        assert_eq!(d.command_monitor(Some((42, -1))), 1);
        assert_eq!((d.wanted(), d.recent()), (before, order));

        d.attend(left);
        d.run("workspace 3");
        assert_eq!((d.here().place(), d.monitors()[1].place()), (3, 101));
        d.switch_to(2);
        assert_eq!((d.focus(), d.at()), (Some(2), 1));
        assert_eq!(d.command_monitor(Some((-10, 20))), left);
        assert_eq!(d.focus(), Some(2));
    }

    #[test]
    fn hovering_changes_recent_order_but_not_stacking() {
        let mut d = desk();
        d.add(1, new(101, false, true));
        d.add(2, new(101, true, true));
        d.add(3, New { spot: Rect::new(600, 350, 800, 500), ..new(101, true, true) });
        let before = d.stack();
        d.hover(2);
        assert_eq!(d.recent(), [2, 3, 1]);
        assert_eq!(d.stack(), before);
        d.hover(1);
        assert_eq!(d.focus(), Some(1));
        assert_eq!(d.stack(), before);
        d.hover(2);
        d.went(2);
        assert_eq!(d.stack().last(), Some(&(2, true)));
        d.switch_to(1);
        let selected = d.stack();
        d.add(4, new(1, false, false));
        d.hover(4);
        assert_eq!(d.focus(), Some(4));
        assert_eq!(d.stack().into_iter().filter(|(k, _)| *k != 4).collect::<Vec<_>>(), selected);
    }

    #[test]
    fn the_switcher_crosses_monitors_and_workspaces_in_use_order() {
        let mut d = desk();
        d.add(1, new(101, false, true));
        d.add(2, new(1, false, true));
        d.add(3, new(103, false, true));
        d.add(4, new(SPECIAL, true, true));
        d.add(5, new(1, false, false));

        assert_eq!(d.recent(), [4, 3, 2, 1, 5]);
        d.run("special scratch");
        d.sink(2);
        assert_eq!(d.recent(), [3, 2, 1, 5]);
        assert_eq!(d.switch_to(4), Go::default());
        assert_eq!(d.switch_to(99), Go::default());

        let wish = d.wanted().1;
        let go = d.switch_to(1);
        assert_eq!((go.warp, go.slide), (false, Some((1, (-0.12, 0.0)))));
        assert_eq!(d.wanted(), (Some(1), wish + 1));
        assert_eq!(d.recent(), [1, 3, 2, 5]);

        let go = d.switch_to(2);
        assert_eq!((go.warp, go.slide), (false, None));
        assert_eq!((d.at(), d.here().place(), d.focus()), (0, 1, Some(2)));
        assert!(!d.get(2).unwrap().small());
        assert_eq!(d.recent(), [2, 1, 3, 5]);
    }

    #[test]
    fn the_switcher_restores_a_minimised_tab_to_its_old_layout() {
        let mut d = desk();
        (1..=3).for_each(|k| d.add(k, new(102, false, true)));
        d.spaces.get_mut(&102).unwrap().tree.join(2, 1);
        d.went(2);
        d.run("resize 150 0");
        let (tab, other) = (d.rect(2), d.rect(3));

        assert_eq!(d.recent(), [2, 3, 1]);
        assert!(!d.seen(1));
        d.switch_to(1);
        assert_eq!(d.behind(2), Some(1));
        assert_eq!((d.rect(1), d.rect(3)), (tab, other));

        d.sink(2);
        d.visit(1);
        d.switch_to(2);
        assert_eq!((d.at(), d.here().place(), d.focus()), (1, 102, Some(2)));
        assert_eq!(d.behind(1), Some(2));
        assert_eq!((d.rect(2), d.rect(3)), (tab, other));
    }

    #[test]
    fn the_switcher_uses_one_entry_for_a_window_and_its_dialogs() {
        let mut d = desk();
        d.add(1, new(101, false, true));
        d.add(2, New { owner: Some(1), ..new(101, true, false) });
        d.add(3, new(101, false, true));
        assert_eq!(d.recent(), [3, 1]);

        d.went(2);
        d.went(3);
        assert_eq!(d.recent(), [3, 2]);
        d.switch_to(2);
        assert_eq!(d.focus(), Some(2));
        d.sink(2);
        assert_eq!(d.recent(), [1, 3]);
        d.sink(1);
        assert_eq!(d.recent(), [3, 1]);
    }

    #[test]
    fn switching_to_a_tile_lowers_only_overlapping_ordinary_floats() {
        let mut d = desk();
        d.add(1, new(101, false, true));
        d.add(2, new(101, false, true));
        let overlap = d.rect(1).grow(-60);
        d.add(3, New { spot: overlap, ..new(101, true, true) });
        // The float over the other tile should not disappear.
        d.add(4, New { spot: d.rect(2).grow(-60), ..new(101, true, false) });
        d.switch_to(1);
        assert!(d.stack().contains(&(4, true)));
        d.add(5, New { spot: overlap, ..new(101, true, false) });
        d.set_pinned(5, true, Some(overlap));
        d.add(6, New { owner: Some(5), spot: overlap, ..new(101, true, false) });
        let cover = Rect::new(0, 0, 2560, 1440);
        d.add(7, New { own: true, spot: cover, ..new(101, false, false) });

        d.switch_to(7);
        assert!(d.covered(1));
        d.switch_to(3);
        assert_eq!(d.stack().last(), Some(&(3, true)));
        d.switch_to(1);
        let stack = d.stack();
        let height = |k| stack.iter().position(|(key, _)| *key == k).unwrap();
        assert!(height(7) < height(3) && height(3) < height(1));
        assert!(!stack[height(3)].1);
        // A game can take away topmost status. The float must still be visible over its own tile.
        assert!(height(2) < height(4) && height(1) < height(4));
        assert!(height(1) < height(5) && height(5) < height(6));
        assert_eq!((d.get(7).unwrap().full(), d.rect(7), d.covered(1)), (Full::Own, cover, false));

        d.take(1);
        let stack = d.stack();
        assert_eq!(stack.iter().find(|(k, _)| *k == 3), Some(&(3, true)));
    }

    #[test]
    fn switching_out_of_a_game_does_not_need_to_move_or_minimise_it() {
        let mut d = desk();
        d.add(1, new(1, false, true));
        let cover = Rect::new(0, 0, 2560, 1440);
        d.add(2, New { own: true, spot: cover, ..new(101, true, true) });
        assert_eq!((d.at(), d.focus()), (1, Some(2)));
        let previous = d.recent()[1];
        assert!(!d.switch_to(previous).warp);
        assert_eq!((d.focus(), d.at(), d.rect(2)), (Some(1), 0, cover));
        assert!(d.covered(1));
        d.switch_to(2);
        assert_eq!((d.focus(), d.at(), d.rect(2)), (Some(2), 1, cover));

        // Switching to a tile on the same screen puts the game behind it.
        d.screens(vec![screen("right", 0, true)]);
        d.add(3, new(101, false, false));
        d.switch_to(2);
        d.switch_to(3);
        assert_eq!((d.focus(), d.rect(2)), (Some(3), cover));
        assert!(!d.covered(0));
    }

    #[test]
    fn the_switcher_restores_a_minimised_game_without_tiling_it() {
        let mut d = desk();
        let cover = Rect::new(5, 0, 2555, 1440);
        d.add(1, New { own: true, spot: cover, ..new(102, false, true) });
        d.sink(1);
        d.visit(1);

        let go = d.switch_to(1);
        assert!(!go.warp);
        assert_eq!((d.at(), d.here().place(), d.focus()), (1, 102, Some(1)));
        assert_eq!((d.get(1).unwrap().full(), d.rect(1), d.tiled(1)), (Full::Own, cover, false));
    }

    #[test]
    fn a_window_that_was_away_comes_back_to_where_it_was() {
        let mut d = desk();
        (1..5).for_each(|k| d.add(k, new(101, false, true)));
        d.run("resize 150 0");
        let was = |d: &Desk| (1..5).map(|k| d.rect(k)).collect::<Vec<_>>();
        let before = was(&d);
        for away in ["minimise", "film", "float", "hand"] {
            match away {
                "minimise" => {
                    d.sink(3);
                    d.take(3);
                }
                "film" => {
                    d.own(3, true, Rect::new(0, 0, 2560, 1440));
                    d.own(3, false, Rect::new(300, 200, 800, 500));
                }
                "float" => {
                    d.went(3);
                    d.run("float");
                    d.run("float");
                }
                _ => {
                    d.lift(3, d.rect(3));
                    d.call_off(3, d.get(3).unwrap().place(), Rect::new(300, 300, 500, 500));
                }
            }
            assert_eq!(was(&d), before, "{away}");
        }
        // But what has been arranged meanwhile stays.
        d.sink(3);
        d.went(1);
        d.run("swap right");
        let (one, two) = (d.rect(1), d.rect(2));
        d.take(3);
        assert!(d.rect(1).x == one.x && d.rect(2).x == two.x && d.seen(3));
    }

    #[test]
    fn a_window_floats_where_it_floated_before() {
        let mut d = desk();
        d.add(1, new(1, false, true));
        d.add(2, new(1, false, true));
        d.run("float");
        let was = d.rect(2);
        for _ in 0..3 {
            d.run("float");
            assert!(d.rect(2) != was);
            d.run("float");
            assert_eq!(d.rect(2), was);
        }
        d.run("float");
        // Carried over to the other tile. The hand has it somewhere above the screen for a moment.
        let at = d.rect(2);
        d.lift(2, at);
        d.carry(2, Rect::new(-1200, -249, 1258, 1370));
        assert_eq!(d.rect(2), Rect::new(-1200, -249, 1258, 1370));
        d.drop_at(2, 100 - 2560, 700);
        d.run("float");
        assert_eq!(d.rect(2), was);
    }

    #[test]
    fn a_window_let_go_of_on_the_bar_goes_to_the_top() {
        let mut d = desk();
        (1..4).for_each(|k| d.add(k, new(101, false, true)));
        for (x, y) in [(300, 0), (300, 20), (1900, 3), (2559, 0), (0, 1439)] {
            d.lift(1, Rect::new(x, y, 900, 600));
            let to = d.landing(1, x, y).unwrap();
            d.drop_at(1, x, y);
            assert_eq!(d.rect(1), to);
            assert!(to.grow(60).has(x, y), "let go of at {x} {y}, it lies at {to:?}");
        }
    }

    #[test]
    fn a_window_held_low_goes_to_the_monitor_it_is_over() {
        let mut d = desk();
        d.add(1, new(1, true, true));
        d.run("maximise");
        // Its middle is below the edge of the right monitor.
        d.moved(1, Rect::new(200, 1075, 2532, 1370));
        assert_eq!((d.get(1).unwrap().place(), d.at()), (101, 1));
        d.moved(1, Rect::new(-2000, 1075, 2532, 1370));
        assert_eq!((d.get(1).unwrap().place(), d.at()), (1, 0));
    }

    #[test]
    fn a_film_comes_back_on_its_monitor() {
        let mut d = desk();
        d.add(1, new(1, false, true));
        d.own(1, true, Rect::new(-2560, 0, 2560, 1440));
        d.sink(1);
        d.attend(1);
        d.add(2, new(101, false, true));
        d.run("move scratch");
        d.run("special scratch");
        d.take(1);
        assert_eq!((d.get(1).unwrap().place() < SPECIAL, d.at(), d.focus()), (true, 0, Some(1)));
        // Any other window comes to the user.
        d.own(1, false, Rect::new(-2000, 200, 900, 600));
        d.sink(1);
        d.attend(1);
        d.rise(1);
        assert_eq!(d.get(1).unwrap().place(), d.here().front());
    }

    #[test]
    fn a_film_stays_in_the_scratchpad() {
        let mut d = desk();
        d.add(1, new(1, false, true));
        d.run("move scratch");
        d.own(1, true, Rect::new(-2560, 0, 2560, 1440));
        // It is put away, the user goes to the other monitor and opens it there.
        d.run("special scratch");
        d.attend(1);
        d.add(2, new(101, false, true));
        assert_eq!(d.get(1).unwrap().place(), SPECIAL);
        d.run("special scratch");
        assert_eq!((d.get(1).unwrap().place(), d.rect(1), d.focus()), (SPECIAL, Rect::new(0, 0, 2560, 1440), Some(1)));
    }

    #[test]
    fn a_dialog_goes_where_its_window_goes() {
        let mut d = desk();
        d.add(1, new(103, false, true));
        d.run("workspace 1");
        d.add(2, new(101, false, true));
        d.run("pop");
        d.add(3, New { owner: Some(2), float: true, ..new(101, false, true) });
        assert_eq!(d.focus(), Some(3));
        // The window that is popped out comes along and its dialog with it, but whoever was in use there is so again.
        d.run("workspace 3");
        assert_eq!((d.get(2).unwrap().place(), d.get(3).unwrap().place(), d.focus()), (103, 103, Some(1)));
        d.went(3);
        assert_eq!(d.focus(), Some(3));
        d.run("move 4");
        assert_eq!((d.get(2).unwrap().place(), d.get(3).unwrap().place(), d.focus()), (104, 104, Some(3)));
        // When it closes, its window follows, not whatever was used in between.
        d.add(4, new(104, false, true));
        d.went(3);
        d.remove(3);
        assert_eq!(d.focus(), Some(2));
    }

    #[test]
    fn the_keyboard_goes_where_the_user_is() {
        let mut d = desk();
        d.add(1, new(101, false, true));
        d.add(2, new(101, false, true));
        d.add(3, new(1, false, true));
        assert_eq!((d.focus(), d.at()), (Some(3), 0));
        d.run("monitor next");
        assert_eq!(d.focus(), Some(2));
        // One that opens behind does not take it.
        d.add(4, new(101, false, false));
        assert_eq!(d.focus(), Some(2));
        // The window used before follows on the one that goes, not one that nobody has used.
        d.remove(2);
        assert_eq!(d.focus(), Some(1));
        d.run("workspace 3");
        assert_eq!(d.focus(), None);
        // What is popped out comes along, but is not in use there until it is used.
        d.run("workspace 1");
        d.run("pop");
        d.run("workspace 3");
        assert_eq!((d.focus(), d.get(1).unwrap().place()), (None, 103));
        d.went(1);
        assert_eq!(d.focus(), Some(1));
        // The scratchpad closes with its last window, and the one below goes on.
        d.run("workspace 1");
        d.went(1);
        d.add(5, new(101, false, true));
        d.run("move scratch");
        d.run("special scratch");
        assert_eq!(d.focus(), Some(5));
        d.run("minimise");
        assert_eq!((d.focus(), d.here().special()), (Some(1), None));
    }

    #[test]
    fn what_is_used_is_seen() {
        let mut d = desk();
        (1..4).for_each(|k| d.add(k, new(101, false, true)));
        for full in ["full", "maximise"] {
            d.went(1);
            d.run(full);
            assert_eq!(d.stack().last().unwrap().0, 1);
            d.run("focus right");
            assert!(d.focus() != Some(1) && d.get(1).unwrap().full() == Full::No, "{full}");
        }
        // A dialog opened over a window that fills the screen lies above it; one from before lies below.
        d.add(4, new(101, true, true));
        d.went(1);
        d.run("full");
        assert_eq!(d.stack().last().unwrap().0, 1);
        d.add(5, new(101, true, true));
        assert_eq!(d.stack().last().unwrap().0, 5);
        // The scratchpad lies above what floats, and what is popped out above everything.
        d.run("move scratch");
        d.run("special scratch");
        assert_eq!(d.stack().last().unwrap().0, 5);
        d.went(2);
        d.run("pop");
        d.run("special scratch");
        // But what floats and is in use lies above that: a dialog may wait for an answer.
        assert_eq!(d.stack().last().unwrap().0, 5);
        d.run("special scratch");
        assert_eq!(d.stack().last().unwrap().0, 2);
    }

    #[test]
    fn a_monitor_that_goes_and_comes_back_leaves_no_trace() {
        let mut d = desk();
        (1..4).for_each(|k| d.add(k, new(101, false, true)));
        d.run("workspace 2");
        d.add(4, new(102, true, true));
        d.attend(0);
        d.run("workspace 3");
        d.add(5, new(3, false, true));
        d.add(6, new(3, true, true));
        d.moved(6, Rect::new(-1600, 420, 700, 500));
        // A film on another workspace of the left one.
        d.run("workspace 5");
        d.add(7, new(5, false, true));
        d.own(7, true, Rect::new(-2560, 0, 2560, 1440));
        d.went(2);
        let was = |d: &Desk| {
            (
                d.plan(),
                d.focus(),
                d.at(),
                d.monitors().iter().map(|m| m.place()).collect::<Vec<_>>(),
                d.items.iter().map(|(k, w)| (*k, w.place, w.cover)).collect::<Vec<_>>(),
            )
        };
        let before = was(&d);
        d.screens(vec![screen("left", 0, true)]);
        assert_eq!(d.focus(), Some(2));
        assert!(d.seen(2));
        d.screens(vec![screen("left", -2560, false), screen("right", 0, true)]);
        assert_eq!(was(&d), before);
        // Both go, Windows makes do with a small screen, and they come back one after the other, in either order.
        for (first, second) in [(("left", 0), ("right", 0)), (("right", 0), ("left", 0))] {
            let small = Found { area: Rect::new(0, 0, 640, 480), ..screen("substitute", 0, true) };
            d.screens(vec![small]);
            d.screens(vec![screen(first.0, first.1, true)]);
            assert!(d.seen(d.focus().unwrap()), "after {}", second.0);
            d.screens(vec![screen("left", -2560, false), screen("right", 0, true)]);
            assert_eq!(was(&d), before, "{} first", first.0);
        }
        // The other one goes, and what floated on the left keeps its place on it.
        d.screens(vec![screen("right", 0, true)]);
        assert_eq!(d.get(6).unwrap().spot(), Rect::new(960, 420, 700, 500));
        d.screens(vec![screen("left", -2560, false), screen("right", 0, true)]);
        assert_eq!(was(&d), before);
    }

    /// Windows, as far as the keyboard goes: it picks the next window by itself when the one in front goes, is slow to do
    /// as it is told, and sometimes only does it the second time.
    struct World {
        order: Vec<Key>,
        front: Key,
        coming: Option<(Key, usize)>,
        button: bool,
        passing: bool,
        /// The one in front is not the one that comes forward, and Windows has not named it.
        glimpse: bool,
    }

    const DESKTOP: Key = -1;

    impl World {
        fn raise(&mut self, k: Key) {
            self.order.retain(|o| *o != k);
            self.order.insert(0, k);
        }
        fn go(&mut self, k: Key) {
            self.front = k;
            if k != DESKTOP {
                self.raise(k);
            }
        }
        fn end(&mut self, k: Key, dice: &mut Dice) {
            self.order.retain(|o| *o != k);
            if self.front == k {
                // At once or in a moment; whatever is next, on any monitor, or nothing.
                self.front = 0;
                let next = self.order.get(dice.roll(2)).copied().unwrap_or(DESKTOP);
                self.coming = Some((next, dice.roll(3)));
            } else if dice.roll(3) == 0 {
                self.coming = self.order.get(dice.roll(2)).map(|k| (*k, dice.roll(3)));
            }
        }
    }

    /// Lets the shell look and act until nothing changes. Returns how often it had to ask.
    fn converge(w: &mut World, d: &mut Desk, k: &mut Keyboard, dice: &mut Dice, open: Option<Key>) -> usize {
        for n in 0..60 {
            if let Some((c, wait)) = w.coming.take() {
                if wait == 0 { (w.glimpse, _) = (false, w.go(c)) } else { w.coming = Some((c, wait - 1)) }
            }
            let (focus, wish) = d.wanted();
            let want = (open.or(focus).unwrap_or(0), wish);
            let seen = k.seen();
            let there =
                seen == DESKTOP || Some(seen) == open || w.order.contains(&seen) && (d.seen(seen) || !d.has(seen));
            let f = Facts {
                want,
                now: if w.front == DESKTOP { DESKTOP } else { w.front },
                desktop: w.front == DESKTOP,
                known: d.get(w.front).is_some_and(|i| !i.small()),
                ours: Some(w.front) == open,
                there,
                passing: w.passing,
                sure: !w.glimpse,
                button: w.button,
                held: open.is_some(),
            };
            match k.judge(f) {
                Verdict::Fine | Verdict::Away => {
                    if w.coming.is_none() {
                        return n;
                    }
                }
                Verdict::Give(to) => {
                    let to = if to == 0 { DESKTOP } else { to };
                    match dice.roll(6) {
                        // It did not listen.
                        0 => {}
                        1 => w.coming = Some((to, dice.roll(2))),
                        _ => {
                            w.coming = None;
                            w.go(to);
                        }
                    }
                }
                Verdict::Went(to) => {
                    d.went(to);
                }
                Verdict::Desktop | Verdict::Wait => {}
            }
            w.button = false;
        }
        60
    }

    #[test]
    fn the_keyboard_ends_up_right_whatever_windows_does() {
        let rounds = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(400);
        let mut missed = 0;
        for seed in 1..=rounds {
            let (mut d, mut dice, mut next) = (desk(), Dice((seed as u64 * 0x9E37_79B9) | 1), 0);
            let (mut w, mut k) = (
                World { order: vec![], front: DESKTOP, coming: None, button: false, passing: false, glimpse: false },
                Keyboard::default(),
            );
            let mut log = Vec::new();
            for step in 0..200 {
                let before: Vec<Key> = d.items().map(|i| i.0).collect();
                let seen: Vec<Key> = before.iter().copied().filter(|k| d.seen(*k)).collect();
                match dice.roll(10) {
                    // The user clicks a window, or a program comes forward.
                    0..=2 if !seen.is_empty() => {
                        let to = seen[dice.roll(seen.len())];
                        w.button = dice.roll(2) == 0;
                        w.go(to);
                        if !w.button && dice.roll(3) == 0 {
                            // Another window of the same program is in front first.
                            w.front = seen[dice.roll(seen.len())];
                            (w.glimpse, w.coming) = (true, Some((to, dice.roll(3))));
                        }
                        log.push(format!("click {to}"));
                        converge(&mut w, &mut d, &mut k, &mut dice, None);
                        w.button = false;
                        assert_eq!(
                            d.focus(),
                            Some(to),
                            "seed {seed} step {step}: the click counts\n{}",
                            log.join("\n")
                        );
                    }
                    // A program ends on its own; Windows picks another before the shell hears of it, or after.
                    3 | 4 if !before.is_empty() => {
                        let gone = before[dice.roll(before.len())];
                        let used = d.focus();
                        w.end(gone, &mut dice);
                        d.remove(gone);
                        log.push(format!("end {gone}"));
                        w.passing = true;
                        converge(&mut w, &mut d, &mut k, &mut dice, None);
                        w.passing = false;
                        if used != Some(gone) {
                            assert_eq!(
                                d.focus(),
                                used,
                                "seed {seed} step {step}: {gone} ending changes nothing; front {} coming {:?}\n{}",
                                w.front,
                                w.coming,
                                log[log.len().saturating_sub(8)..].join("\n")
                            );
                        }
                    }
                    // Search opens and closes again.
                    5 => {
                        let used = d.focus();
                        let own = 1_000_000 + step as Key;
                        converge(&mut w, &mut d, &mut k, &mut dice, Some(own));
                        if !seen.is_empty() && dice.roll(2) == 0 {
                            // A program comes forward meanwhile, which changes nothing, or the user clicks a window.
                            let to = seen[dice.roll(seen.len())];
                            w.button = dice.roll(3) == 0;
                            let clicks = w.button;
                            w.go(to);
                            log.push(format!(
                                "{to} {} while search is open",
                                if clicks { "is clicked" } else { "comes forward" }
                            ));
                            converge(&mut w, &mut d, &mut k, &mut dice, Some(own));
                            if clicks {
                                w.order.retain(|o| *o != own);
                                assert_eq!(
                                    d.focus(),
                                    Some(to),
                                    "seed {seed} step {step}: the click counts\n{}",
                                    log.join("\n")
                                );
                                converge(&mut w, &mut d, &mut k, &mut dice, None);
                                continue;
                            }
                        }
                        missed += (w.front != own) as usize;
                        log.push("search".into());
                        converge(&mut w, &mut d, &mut k, &mut dice, None);
                        w.end(own, &mut dice);
                        assert_eq!(d.focus(), used, "seed {seed} step {step}: search changes nothing");
                    }
                    _ => {
                        let what = act(&mut d, &mut dice, &mut next);
                        log.push(what);
                        for (key, i) in d.items() {
                            if !w.order.contains(&key) && !i.small() {
                                w.order.push(key);
                            }
                        }
                        for o in w.order.clone() {
                            if d.get(o).is_none_or(|i| i.small()) {
                                w.end(o, &mut dice);
                            }
                        }
                    }
                }
                converge(&mut w, &mut d, &mut k, &mut dice, None);
                let want = d.focus().unwrap_or(DESKTOP);
                if w.front != want {
                    missed += 1;
                    // Windows may refuse four times in a row; then the next thing the user does brings it right.
                    assert!(
                        missed * 2000 < rounds * 200,
                        "seed {seed} step {step}: {} has the keyboard, not {want}\n{}",
                        w.front,
                        log.join("\n")
                    );
                }
            }
        }
        println!("Windows had its way {missed} times in {}", rounds * 200);
    }
}
