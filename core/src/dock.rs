//! The dock: pinned and running apps on a glass shelf. Icons grow under the pointer. It stays out on an
//! empty workspace and otherwise waits below the edge of the screen.

use crate::gfx::{Canvas, Color, Image, Rect};
use crate::glass::{self, Frost, Wall};
use crate::glide::Glide;
use crate::helper;
use crate::script::{Dock as Settings, Theme};
use crate::search::Catalog;
use crate::text::Style;
use crate::tile::Key;
use crate::ui::Kit;
use crate::win::{Id, Surface};
use crate::wm::Wm;
use crate::wnd;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// Room above and beside the shelf, for labels, grown icons and the shadow.
const ROOM: f32 = 60.0;
const GAP: f32 = 10.0;
const PAD: f32 = 12.0;
/// Between the shelf and the bottom of the screen.
const LIFT: f32 = 8.0;

pub struct Item {
    /// The app's identity: its name in the app list, or its program's path.
    pub key: String,
    pub name: String,
    pub picture: String,
    pub windows: Vec<Key>,
    pub pinned: bool,
    whole: Option<Rc<Image>>,
    sized: Option<(i32, Rc<Image>)>,
    /// Hops while the app starts.
    launched: Option<Instant>,
    /// Comes and goes: 0 is not there, 1 is.
    size: Glide,
    leaving: bool,
    /// How far it stands from its place, for one that is dragged past or let go.
    aside: Glide,
    /// The width of the mark below it, in logical pixels.
    mark: Glide,
    push: Glide,
}

impl Item {
    fn moving(&self) -> bool {
        [&self.size, &self.aside, &self.mark, &self.push].iter().any(|g| g.moving())
    }
}

pub struct View {
    pub area: Rect,
    inset: i32,
    scale: f32,
    surface: Option<Surface>,
    /// A line at the bottom of the screen that calls the dock.
    edge: Surface,
    frost: Frost,
    out: Glide,
    zoom: Glide,
    pointer: Option<i32>,
    left: Option<Instant>,
    stale: bool,
    /// Something was still moving in the last picture, so another one is due even if that has ended since.
    busy: bool,
    /// The name above the icon under the pointer, where its middle is and how clearly it shows.
    label: String,
    label_x: Glide,
    label_y: f32,
    label_on: Glide,
}

pub struct Dock {
    pub items: Vec<Item>,
    pub views: Vec<View>,
    pub set: Settings,
    pub pins: Vec<String>,
    windowed: bool,
    /// The app being dragged: which, where it was taken, where the pointer is.
    lift: Option<(usize, i32, i32)>,
    /// A menu is open above this monitor's dock, which keeps it out.
    pub held: Option<usize>,
}

/// What a click on the dock means.
pub enum Hit {
    Apps,
    Item(usize),
}

fn pins_file() -> std::path::PathBuf {
    helper::cache().join("pins.txt")
}

impl Dock {
    pub fn new(set: Settings, windowed: bool) -> Dock {
        let pins =
            std::fs::read_to_string(pins_file()).map(|t| t.lines().map(String::from).collect()).unwrap_or_default();
        Dock { items: Vec::new(), views: Vec::new(), set, pins, windowed, lift: None, held: None }
    }

    pub fn screens(&mut self, areas: &[(Rect, f32)]) {
        self.views = areas
            .iter()
            .enumerate()
            .map(|(i, (a, scale))| {
                let height = scale.ceil() as i32;
                let line = Rect::new(a.x, a.bottom() - height, a.w, height);
                let mut edge = Surface::new(Id::Edge(i as u8), line, self.windowed);
                // Barely there: enough for Windows to report the pointer.
                edge.canvas().px.fill(0x01000000);
                View {
                    area: *a,
                    inset: 0,
                    scale: *scale,
                    surface: None,
                    edge,
                    frost: Frost::default(),
                    out: Glide::still(0.0),
                    zoom: Glide::still(0.0),
                    pointer: None,
                    left: None,
                    stale: true,
                    busy: false,
                    label: String::new(),
                    label_x: Glide::still(0.0),
                    label_y: 0.0,
                    label_on: Glide::still(0.0),
                }
            })
            .collect();
        self.held = None;
        self.lift = None;
    }

    /// Matches the icons to the windows there are.
    pub fn sync<'a>(&mut self, wins: impl Iterator<Item = (Key, &'a str, Option<&'a str>)>, catalog: &Catalog) {
        if !pins_file().exists() && self.pins.is_empty() {
            self.pins =
                self.set.pinned.iter().filter_map(|n| catalog.named(n)).map(|i| catalog.apps[i].id.clone()).collect();
        }
        let mut old: Vec<Item> = std::mem::take(&mut self.items);
        let order: Vec<String> = old.iter().map(|o| o.key.clone()).collect();
        // What is there when the dock is first filled has always been there.
        let first = old.is_empty();
        let mut next: Vec<Item> = Vec::new();
        let mut put = |key: String, name: String, picture: String, pinned: bool| {
            let mut i = match old.iter().position(|o| o.key == key) {
                Some(i) => old.swap_remove(i),
                None => Item {
                    key,
                    name: String::new(),
                    picture: String::new(),
                    windows: Vec::new(),
                    pinned,
                    whole: None,
                    sized: None,
                    launched: None,
                    size: Glide::still(first as u8 as f32),
                    leaving: false,
                    aside: Glide::still(0.0),
                    mark: Glide::still(0.0),
                    push: Glide::still(0.0),
                },
            };
            i.leaving = false;
            i.size.go(1.0, 260.0);
            if i.picture != picture {
                (i.whole, i.sized) = (None, None);
            }
            (i.name, i.picture, i.pinned) = (name, picture, pinned);
            let had = std::mem::take(&mut i.windows).len();
            next.push(i);
            had
        };
        let mut had = Vec::new();
        for id in &self.pins {
            if let Some(n) = catalog.apps.iter().position(|a| a.id == *id) {
                had.push(put(id.clone(), catalog.apps[n].name.clone(), format!("app:{n}"), true));
            } else if std::path::Path::new(id).is_file() {
                // A program that no list knows was pinned while it ran.
                had.push(put(id.clone(), wnd::app_name(id), format!("exe:{id}"), true));
            }
        }
        let mut found: Vec<(String, Key)> = Vec::new();
        for (k, exe, id) in wins {
            let (key, name, picture) = match catalog.of(exe, id) {
                Some(n) => (catalog.apps[n].id.clone(), catalog.apps[n].name.clone(), format!("app:{n}")),
                None => (exe.to_lowercase(), wnd::app_name(exe), format!("exe:{exe}")),
            };
            if !self.pins.contains(&key) && !found.iter().any(|f| f.0 == key) {
                had.push(put(key.clone(), name, picture, false));
            }
            found.push((key, k));
        }
        for (key, k) in found {
            if let Some(i) = next.iter_mut().find(|i| i.key == key) {
                i.windows.push(k);
            }
        }
        for (i, had) in next.iter_mut().zip(had) {
            if i.windows.len() > had {
                i.launched = None;
            }
        }
        // Those that are gone shrink away where they stood.
        for (at, key) in order.iter().enumerate() {
            if let Some(n) = old.iter().position(|o| o.key == *key) {
                let mut i = old.swap_remove(n);
                i.leaving = true;
                i.windows.clear();
                i.size.go(0.0, 200.0);
                if i.size.moving() {
                    next.insert(at.min(next.len()), i);
                }
            }
        }
        self.items = next;
        self.lift = None;
        self.repaint();
    }

    /// Keep the hot edge at the physical edge, but lift the shelf clear of a bottom bar.
    pub fn inset(&mut self, height: f32) {
        for v in &mut self.views {
            v.inset = (height * v.scale).round() as i32;
            v.frost = Frost::default();
            v.stale = true;
        }
    }

    pub fn repaint(&mut self) {
        self.views.iter_mut().for_each(|v| v.stale = true);
    }

    /// Icons that were missing have arrived.
    pub fn refresh(&mut self) {
        for i in &mut self.items {
            if i.whole.is_none() {
                i.sized = None;
            }
        }
        self.repaint();
    }

    fn save(&mut self) {
        self.pins = self.items.iter().filter(|i| i.pinned && !i.leaving).map(|i| i.key.clone()).collect();
        let text: String = self.pins.iter().map(|p| format!("{p}\n")).collect();
        let _ = crate::rights::as_user(|| std::fs::write(pins_file(), text));
        self.repaint();
    }

    pub fn pin(&mut self, key: &str, on: bool) {
        if let Some(i) = self.items.iter_mut().find(|i| i.key == key) {
            i.pinned = on;
        }
        for i in self.items.iter_mut().filter(|i| !i.pinned && i.windows.is_empty()) {
            i.leaving = true;
            i.size.go(0.0, 200.0);
        }
        self.items.sort_by_key(|i| !i.pinned);
        self.save();
    }

    pub fn launching(&mut self, i: usize) {
        self.items[i].launched = (!crate::glide::calm()).then(Instant::now);
        self.repaint();
    }

    // ---- shape ----

    fn slot(&self, k: f32) -> f32 {
        (self.set.size + GAP) * k
    }

    /// The gap that sets running apps apart from pinned ones comes before this item.
    fn divide(&self) -> usize {
        match self.items.iter().position(|i| !i.pinned) {
            Some(0) | None => usize::MAX,
            Some(n) => n,
        }
    }

    /// Left edges and sizes of the apps button and every icon, in screen pixels, and the shelf around
    /// them. What lies under the pointer stays under it while the icons around it grow.
    fn shape(&self, v: usize) -> (Vec<(f32, f32)>, Rect) {
        let k = self.views[v].scale;
        let view = &self.views[v];
        let (slot, size) = (self.slot(k), self.set.size * k);
        let n = self.items.len() + 1;
        let extra = |i: usize| if i > 0 && i - 1 == self.divide() { GAP * 1.6 * k } else { 0.0 };
        // 1 for whatever is fully there; the apps button always is.
        let there = |i: usize| if i == 0 { 1.0 } else { self.items[i - 1].size.now() };
        let rest: f32 = (0..n).map(|i| slot * there(i) + extra(i)).sum::<f32>() - GAP * k;
        let start = view.area.x as f32 + (view.area.w as f32 - rest) / 2.0;
        let (zoom, grow) = (view.zoom.now(), (self.set.zoom - self.set.size) * k);
        let mut at = start;
        let mut sizes = Vec::with_capacity(n);
        let mut shift = 0.0;
        for i in 0..n {
            at += extra(i);
            let here = there(i);
            let d = view.pointer.map_or(f32::MAX, |p| p as f32 - (at + size * here / 2.0));
            let reach = slot * 2.4;
            let near = if d.abs() < reach { (d / reach * std::f32::consts::FRAC_PI_2).cos().powi(2) } else { 0.0 };
            let s = (size + grow * near * zoom) * here;
            // The part of this icon's growth that lies before the pointer pushes everything left.
            shift += (s - size * here) * (d / slot + 0.5).clamp(0.0, 1.0);
            sizes.push(s);
            at += slot * here;
        }
        let mut x = start - shift;
        let mut out = Vec::with_capacity(n);
        for (i, s) in sizes.iter().enumerate() {
            x += extra(i);
            out.push((x, *s));
            x += s + GAP * k * there(i);
        }
        let height = (self.set.size + PAD + 14.0) * k;
        let left = out[0].0 - PAD * k;
        let shelf = Rect::new(
            left as i32,
            view.area.bottom() - view.inset - ((LIFT * k) + height) as i32,
            (x - GAP * k + PAD * k - left) as i32,
            height as i32,
        );
        (out, shelf)
    }

    /// Where an icon's middle is, for a menu above it.
    pub fn anchor(&self, v: usize, i: usize) -> (i32, i32) {
        let (icons, shelf) = self.shape(v);
        let (x, s) = icons[(i + 1).min(icons.len() - 1)];
        ((x + s / 2.0) as i32, shelf.y)
    }

    fn find(&self, v: usize, x: i32) -> Option<Hit> {
        let k = self.views[v].scale;
        let (icons, _) = self.shape(v);
        let gap = GAP * k / 2.0;
        let i = icons.iter().position(|(l, s)| (x as f32) >= l - gap && (x as f32) < l + s + gap)?;
        if i > 0 && self.items[i - 1].leaving {
            return None;
        }
        Some(if i == 0 { Hit::Apps } else { Hit::Item(i - 1) })
    }

    /// Where each icon on a dock in view is, as text, for `tileshell state`.
    pub fn state(&self) -> String {
        let mut out = String::new();
        for (v, view) in self.views.iter().enumerate().filter(|(_, v)| v.surface.is_some()) {
            let (icons, shelf) = self.shape(v);
            for (i, (x, s)) in self.items.iter().zip(&icons[1..]) {
                out += &format!(
                    "dock {} {} {} {} windows {}\n",
                    v + 1,
                    (x + s / 2.0) as i32,
                    shelf.y + shelf.h / 2 - view.area.y,
                    i.name,
                    i.windows.len()
                );
            }
        }
        out
    }

    /// Where a view's window starts, in screen pixels.
    pub fn left(&self, v: usize) -> i32 {
        self.views[v].surface.as_ref().map_or(0, |s| s.x)
    }

    /// A point on the shelf, given as a share of its width.
    pub fn along(&self, v: usize, share: f32) -> i32 {
        let shelf = self.shape(v).1;
        shelf.x + (shelf.w as f32 * share) as i32
    }

    // ---- pointer ----

    /// The pointer is over a view, at `x` in screen pixels.
    pub fn point(&mut self, v: usize, x: Option<i32>) {
        let view = &mut self.views[v];
        match x {
            Some(x) => {
                view.left = None;
                view.pointer = Some(x);
                view.zoom.go(1.0, 140.0);
                if let Some(l) = &mut self.lift {
                    l.2 = x;
                }
            }
            None => {
                view.left = Some(Instant::now());
                view.zoom.go(0.0, 180.0);
            }
        }
        view.stale = true;
    }

    /// The app under the pointer that has windows.
    pub fn over(&self, v: usize, x: i32) -> Option<usize> {
        match self.find(v, x) {
            Some(Hit::Item(i)) if !self.items[i].windows.is_empty() => Some(i),
            _ => None,
        }
    }

    /// The pointer touched the edge of the screen.
    pub fn call(&mut self, v: usize) {
        self.views[v].left = Some(Instant::now() + Duration::from_millis(400));
    }

    pub fn window(&self, v: usize) -> Option<HWND> {
        self.views.get(v)?.surface.as_ref()?.hwnd
    }

    pub fn press(&mut self, v: usize, x: i32) {
        if let Some(Hit::Item(i)) = self.find(v, x) {
            self.lift = Some((i, x, x));
            self.items[i].push.go(1.0, 70.0);
            self.repaint();
        }
    }

    /// The button went up. A drag has changed the order; anything else is a click.
    pub fn release(&mut self, v: usize, x: i32) -> Option<Hit> {
        let k = self.views[v].scale;
        self.items.iter_mut().for_each(|i| i.push.go(0.0, 260.0));
        self.repaint();
        if let Some((i, from, to)) = self.lift.take().filter(|l| (l.2 - l.1).abs() > 6) {
            let (slot, by) = (self.slot(k), (to - from) as f32);
            let to = (i as i32 + (by / slot).round() as i32).clamp(0, self.items.len() as i32 - 1) as usize;
            // Those that stepped aside are at home there now, and the dragged one settles into its place.
            for i in &mut self.items {
                i.aside = Glide::still(0.0);
            }
            self.items[i].aside = Glide::still(by - (to as f32 - i as f32) * slot);
            self.items[i].aside.go(0.0, 240.0);
            if to != i {
                let mut item = self.items.remove(i);
                // Moving an app keeps it in the dock.
                item.pinned = true;
                self.items.insert(to, item);
                self.items.sort_by_key(|i| !i.pinned);
                self.save();
            }
            self.views[v].stale = true;
            return None;
        }
        self.find(v, x)
    }

    // ---- drawing ----

    /// One step. `out(v)` says whether a view belongs on screen by itself, `None` that it must hide.
    pub fn frame(
        &mut self,
        out: impl Fn(usize) -> Option<bool>,
        kit: &mut Kit,
        theme: &Theme,
        walls: &[&Wall],
        front: Key,
    ) -> bool {
        let mut moving = false;
        for v in 0..self.views.len() {
            let k = self.views[v].scale;
            kit.scale = k;
            let want = out(v);
            let view = &mut self.views[v];
            let called = view.pointer.is_some() && view.left.is_none()
                || view.left.is_some_and(|l| l.elapsed() < Duration::from_millis(280) || l > Instant::now());
            let show = want.is_some()
                && (want == Some(true)
                    || self.set.show == "always"
                    || called
                    || self.held == Some(v)
                    || self.lift.is_some());
            if want.is_some() != view.edge.shown() {
                if want.is_some() {
                    view.edge.present(Rect::new(0, 0, view.edge.w, view.edge.h))
                } else {
                    view.edge.hide()
                }
            }
            view.out.go(show as u8 as f32, if show { 240.0 } else { 200.0 });
            if !show && !view.out.moving() {
                if let Some(s) = view.surface.take() {
                    drop(s);
                    view.frost = Frost::default();
                    (view.pointer, view.left, view.label_on) = (None, None, Glide::still(0.0));
                }
                continue;
            }
            // While the pointer has only just left, someone has to notice when time is up.
            moving |= view.left.is_some() && want != Some(true) && show;
            let hopping = self.items.iter().any(|i| i.launched.is_some());
            let animated = view.zoom.moving()
                || view.label_x.moving()
                || view.label_on.moving()
                || hopping
                || self.items.iter().any(Item::moving);
            if view.surface.is_none() || view.stale || animated || view.busy {
                self.paint(v, kit, theme, walls[v.min(walls.len() - 1)], front);
                let view = &mut self.views[v];
                view.busy = animated
                    || view.zoom.moving()
                    || view.label_x.moving()
                    || view.label_on.moving()
                    || self.items.iter().any(Item::moving);
            } else if self.views[v].out.moving() {
                self.place(v, k, false);
            }
            moving |= animated || self.views[v].busy || self.views[v].out.moving();
        }
        // One that has shrunk to nothing is gone. The dock itself is drawn once more without it.
        let before = self.items.len();
        self.items.retain(|i| !i.leaving || i.size.moving());
        if self.items.len() != before {
            self.lift = None;
            self.repaint();
            moving = true;
        }
        for i in &mut self.items {
            if i.launched.is_some_and(|t| t.elapsed().as_secs_f32() > crate::glide::duration(4.2)) {
                i.launched = None;
                moving = true;
            }
        }
        moving
    }

    fn place(&mut self, v: usize, k: f32, painted: bool) {
        let view = &mut self.views[v];
        let Some(s) = &mut view.surface else { return };
        let t = view.out.now();
        s.y = view.area.bottom() - view.inset - s.h + ((1.0 - t) * (self.set.size + 40.0) * k) as i32;
        s.alpha = (t.clamp(0.0, 1.0) * 255.0) as u8;
        let part = if painted { Rect::new(0, 0, s.w, s.h) } else { Rect::new(0, 0, 1, 1) };
        s.present(part);
    }

    fn paint(&mut self, v: usize, kit: &mut Kit, theme: &Theme, wall: &Wall, front: Key) {
        let k = kit.scale;
        let (slot, divide) = (self.slot(k), self.divide());
        let (icons, shelf) = self.shape(v);
        let area = self.views[v].area;
        // As wide as the shelf can become.
        let most = ((self.items.len() + 1) as f32 * self.slot(k)
            + (2.0 * PAD + 2.0 * ROOM + 2.0 * GAP) * k
            + 3.0 * (self.set.zoom - self.set.size) * k) as i32;
        let w = most.min(area.w);
        let h = shelf.h + ((LIFT + ROOM + self.set.zoom - self.set.size) * k) as i32;
        let origin = (area.x + (area.w - w) / 2, area.bottom() - self.views[v].inset - h);
        let view = &mut self.views[v];
        let mut s = view
            .surface
            .take()
            .unwrap_or_else(|| Surface::new(Id::Dock(v as u8), Rect::new(origin.0, origin.1, w, h), self.windowed));
        s.resize(w, h);
        s.x = origin.0;
        let tall = Rect::new(0, shelf.y - origin.1, w, shelf.h);
        if (view.frost.w, view.frost.h) != (w, shelf.h) {
            let r = Rect::new(origin.0 - area.x, shelf.y - area.y, w, shelf.h);
            view.frost =
                wall.frost(r, (area.w, area.h), theme.color("panel"), theme.number("dock_light"), r.y, shelf.h);
        }
        let shelf = shelf.shift(-origin.0, -origin.1);
        let mut c = s.canvas();
        c.clear(Rect::new(0, 0, w, h));
        let radius = 22.0 * k;
        c.shadow(shelf.shift(0, (5.0 * k) as i32).grow(-(6.0 * k) as i32), 9.0 * k, 0.5);
        glass::pane(&mut c, shelf, radius, &view.frost, 0, tall.y, k);

        let base = shelf.bottom() as f32 - 14.0 * k;
        let hover = view.pointer.filter(|_| view.left.is_none());
        let mut label = None;
        // While an app is dragged, those it passes step aside.
        let drag = self.lift.filter(|l| (l.2 - l.1).abs() > 6).map(|(i, a, b)| {
            (
                i,
                (b - a) as f32,
                (i as i32 + ((b - a) as f32 / slot).round() as i32).clamp(0, self.items.len() as i32 - 1) as usize,
            )
        });
        for (n, (x, size)) in icons.iter().enumerate() {
            let mut x = x - origin.0 as f32;
            let y = base - size;
            let over = hover.is_some_and(|p| {
                (p - origin.0) as f32 >= x - GAP * k / 2.0 && ((p - origin.0) as f32) < x + size + GAP * k / 2.0
            });
            if n == 0 {
                apps_button(
                    &mut c,
                    Rect::new(x.round() as i32, y.round() as i32, size.round() as i32, size.round() as i32),
                    theme,
                );
                if over {
                    label = Some(("Search".to_string(), x + size / 2.0, y));
                }
                continue;
            }
            let i = n - 1;
            if i == divide {
                let line = Rect::new(
                    (x - (GAP * 1.3) * k) as i32,
                    shelf.y + (16.0 * k) as i32,
                    k.round().max(1.0) as i32,
                    shelf.h - (32.0 * k) as i32,
                );
                c.fill(line, 0.0, theme.color("edge").fade(1.6));
            }
            let item = &mut self.items[i];
            match drag {
                Some((from, by, _)) if i == from => x += by,
                Some((from, _, to)) => {
                    item.aside.go(
                        if i > from && i <= to {
                            -slot
                        } else if i < from && i >= to {
                            slot
                        } else {
                            0.0
                        },
                        180.0,
                    );
                    x += item.aside.now();
                }
                None => x += item.aside.now(),
            }
            // Pressed, it gives way a little.
            let push = item.push.now() * 0.1;
            let (size, x, y) = (size * (1.0 - push), x + size * push / 2.0, y + size * push / 2.0);
            let here = item.size.now();
            // Three hops, each lower than the last.
            let hop = item.launched.map_or(0.0, |t| {
                let t = t.elapsed().as_secs_f32() / crate::glide::duration(0.62).max(0.001);
                (t * std::f32::consts::PI).sin().abs() * (22.0 - t * 3.0).max(0.0) * k
            });
            let px = size.round() as i32;
            if px < 2 {
                continue;
            }
            if item.sized.as_ref().is_none_or(|s| s.0 != px) {
                if item.whole.is_none() {
                    item.whole = kit.art.whole(&item.picture);
                }
                item.sized = item.whole.as_ref().map(|w| (px, Rc::new(helper::shrink(w, px, px))));
            }
            match &item.sized {
                Some((_, img)) => c.image_faded(img, x.round() as i32, (y - hop).round() as i32, 0.0, here),
                None => c.fill(
                    Rect::new(x.round() as i32, (y - hop).round() as i32, px, px),
                    12.0 * k,
                    theme.color("fill_strong"),
                ),
            }
            let on = item.windows.contains(&front);
            item.mark.go(
                if item.windows.is_empty() {
                    0.0
                } else if on {
                    14.0
                } else {
                    4.0
                },
                220.0,
            );
            if item.mark.now() > 0.5 {
                let (dw, dh) = ((item.mark.now() * k).round() as i32, (4.0 * k).round() as i32);
                let at = Rect::new((x + size / 2.0) as i32 - dw / 2, (base + 5.0 * k) as i32, dw, dh);
                c.fill(at, dh as f32 / 2.0, theme.color(if on { "accent" } else { "dim" }));
            }
            if over && drag.is_none() {
                label = Some((item.name.clone(), x + size / 2.0, y - hop));
            }
        }
        match label {
            Some((text, x, y)) => {
                // From one icon to the next the name glides along; the first appears in its place.
                if view.label_on.now() < 0.05 {
                    view.label_x = Glide::still(x);
                }
                view.label_x.go(x, 90.0);
                view.label_on.go(1.0, 120.0);
                (view.label, view.label_y) = (text, y);
            }
            None => view.label_on.go(0.0, 140.0),
        }
        let seen = view.label_on.now();
        if seen > 0.02 {
            let (text, x, y) = (view.label.clone(), view.label_x.now(), view.label_y);
            let l = kit.fonts.line(&text, Style::new(12.5 * k, 500, false));
            let (lw, lh) = (l.width as i32 + (22.0 * k) as i32, (28.0 * k) as i32);
            let r = Rect::new(
                (x as i32 - lw / 2).clamp(4, (w - lw - 4).max(4)),
                ((y - 12.0 * k) as i32 - lh).max(2),
                lw,
                lh,
            );
            c.shadow(r.grow(-(2.0 * k) as i32), 5.0 * k, 0.5 * seen);
            c.fill(r, lh as f32 / 2.0, theme.color("panel").fade(seen));
            c.outline(
                r,
                lh as f32 / 2.0,
                k.round().max(1.0) as i32,
                Color { a: (46.0 * seen) as u8, ..Color::rgb(255, 255, 255) },
                Color { a: (18.0 * seen) as u8, ..Color::rgb(255, 255, 255) },
            );
            kit.fonts.draw(
                &mut c,
                &l,
                r.x as f32 + 11.0 * k,
                r.y as f32 + (lh as f32 - l.height) / 2.0,
                theme.color("text").fade(seen),
            );
        }
        view.stale = false;
        view.surface = Some(s);
        self.place(v, k, true);
    }

    /// For previews: the finished dock over a picture of the screen.
    pub fn picture(
        &mut self,
        kit: &mut Kit,
        theme: &Theme,
        wall: &Wall,
        front: Key,
        hover: Option<i32>,
    ) -> Option<&mut Surface> {
        let view = self.views.first_mut()?;
        view.out = Glide::still(1.0);
        view.zoom = Glide::still(hover.is_some() as u8 as f32);
        view.pointer = hover;
        // Everything at rest.
        self.paint(0, kit, theme, wall, front);
        for i in &mut self.items {
            i.mark = Glide::still(i.mark.to);
        }
        self.views[0].label_on = Glide::still(self.views[0].label_on.to);
        self.paint(0, kit, theme, wall, front);
        self.views[0].surface.as_mut()
    }
}

/// A rounded tile with a grid of nine: "all apps" in any theme.
fn apps_button(c: &mut Canvas, r: Rect, theme: &Theme) {
    let k = r.w as f32 / 48.0;
    let tile = r.grow(-(2.0 * k) as i32);
    c.fill(tile, 12.0 * k, theme.color("fill_strong"));
    let (dot, step) = ((6.0 * k).round() as i32, 11.0 * k);
    for i in 0..9 {
        let (cx, cy) = (
            tile.x as f32 + tile.w as f32 / 2.0 + (i % 3 - 1) as f32 * step,
            tile.y as f32 + tile.h as f32 / 2.0 + (i / 3 - 1) as f32 * step,
        );
        c.fill(
            Rect::new((cx - dot as f32 / 2.0).round() as i32, (cy - dot as f32 / 2.0).round() as i32, dot, dot),
            2.0 * k,
            theme.color("text"),
        );
    }
}

/// The window a click on an app should bring forward: the one used last. When the app is already in front, one
/// that is minimised, or else the next one.
pub fn choose(windows: &[Key], wm: &Wm) -> Option<Key> {
    let mut list: Vec<(u64, Key)> = windows.iter().filter_map(|k| wm.desk().get(*k).map(|w| (w.used(), *k))).collect();
    list.sort();
    if list.last().is_some_and(|l| l.1 == wm.focused()) {
        list.iter().rev().find(|l| wm.desk().get(l.1).unwrap().small()).or(list.first()).map(|l| l.1)
    } else {
        list.last().map(|l| l.1)
    }
}
