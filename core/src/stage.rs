//! Movement. A window that resizes on every frame makes its program redraw on every frame, which few
//! can do smoothly. So while anything moves, each monitor is covered by a stage: Windows' compositor shows
//! live copies of the wallpaper and the windows there and moves those, on the graphics card, while the real
//! windows below go to their new places one after the other. One step costs about 12 microseconds per
//! window, and no drawing in this process at all. The coloured edge of the focused window is made of copies
//! too, of a small swatch, so that it moves in the same picture as its window.

use crate::gfx::{Color, Rect};
use crate::ring;
use crate::tile::Key;
use crate::win::{Id, Surface};
use crate::wnd::hwnd;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// A window's way across the stage. Rectangles are in screen pixels, `time` in milliseconds.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub key: Key,
    pub from: Rect,
    pub to: Rect,
    pub fade: (f32, f32),
    pub time: f32,
}

struct Actor {
    path: Path,
    start: Instant,
    copy: isize,
    last: Option<(Rect, u8)>,
}

impl Actor {
    fn progress(&self) -> f32 {
        if self.path.time <= 0.0 {
            return 1.0;
        }
        ease(self.start.elapsed().as_secs_f32() * 1000.0 / self.path.time)
    }
    fn now(&self) -> (Rect, f32) {
        let (t, p) = (self.progress(), &self.path);
        (between(p.from, p.to, t), p.fade.0 + (p.fade.1 - p.fade.0) * t)
    }
}

const AHEAD: Duration = Duration::from_millis(7);
/// How long a program may take to paint after its window has grown. Until then its old picture is shown, drawn out.
const PAINT: Duration = Duration::from_millis(70);

/// A copy that shows a chosen part of its window. It cannot be told to show all of it from then on, whatever its size,
/// so a few times after each change that is looked up: from `since` on, and `looks` counts.
struct Crop {
    key: Key,
    part: Rect,
    since: Instant,
    looks: usize,
}

/// When those are, in milliseconds. A program may take its time, or allow itself no such size.
const LOOKS: [u64; 4] = [0, 40, 150, 400];

/// A copy shows what is seen of a window, without the invisible frame around it. But the part of it to be shown is counted from
/// the corner of that frame.
pub fn seen(key: Key) -> Rect {
    let (r, o) = (crate::wnd::bounds(key), crate::wnd::outer(key));
    Rect::new(r.x - o.x, r.y - o.y, r.w, r.h)
}

pub struct Stage {
    window: HWND,
    area: Rect,
    /// The window that shows the wallpaper, and its copy.
    desk: HWND,
    wall: isize,
    /// A live copy of every window that was ever on. Making one takes a quarter of a millisecond, so they stay,
    /// unseen, while the stage rests. The later one was made, the higher it lies.
    copies: Vec<(Key, isize)>,
    crops: Vec<Crop>,
    /// The eight pieces of the coloured edge, and whose they are.
    edge: Vec<isize>,
    /// How high they lie: above so many of the copies.
    height: usize,
    /// What they are cut from, and where.
    cloth: Option<(HWND, Vec<Rect>)>,
    holder: Option<Key>,
    actors: Vec<Actor>,
    pub playing: bool,
    breath: bool,
}

/// Hyprland's "glassOut" curve: a cubic Bezier through (0.16, 1) and (0.3, 1).
pub fn ease(t: f32) -> f32 {
    if t >= 1.0 {
        return 1.0;
    }
    let along =
        |p1: f32, p2: f32, s: f32| 3.0 * p1 * s * (1.0 - s) * (1.0 - s) + 3.0 * p2 * s * s * (1.0 - s) + s * s * s;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..14 {
        let mid = (low + high) / 2.0;
        if along(0.16, 0.3, mid) < t { low = mid } else { high = mid }
    }
    along(1.0, 1.0, (low + high) / 2.0)
}

pub fn between(a: Rect, b: Rect, t: f32) -> Rect {
    let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * t).round() as i32;
    // Opposite edges are rounded on their own, so neighbours never drift apart.
    let (x, y) = (mix(a.x, b.x), mix(a.y, b.y));
    Rect::new(x, y, mix(a.right(), b.right()) - x, mix(a.bottom(), b.bottom()) - y)
}

fn sides(r: Rect) -> RECT {
    RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

/// The edge in pieces, in a window far outside every monitor: four corners, and four short lines that are
/// drawn out to any length.
pub struct Swatch {
    surface: Surface,
    line: i32,
    corner: i32,
}

const LONG: i32 = 256;
/// Around each piece, so that stretching one mixes nothing of another into it.
const APART: i32 = 4;

impl Swatch {
    pub fn new(line: i32, colors: (Color, Color), scale: f32) -> Swatch {
        let line = (line as f32 * scale).round() as i32;
        let radius = ring::CORNER * scale;
        let corner = line + radius.ceil() as i32 + 1;
        let size = Rect::new(-20_000, -20_000, LONG, 4 * (corner + APART) + 4 * (line + 2 * APART));
        let mut s = Swatch { surface: Surface::new(Id::Ring, size, true), line, corner };
        if line > 0 {
            let pieces = s.pieces();
            let c = s.surface.canvas();
            // The corners of a window just large enough to have four.
            let (o, r) = (
                Rect::new(0, 0, 3 * corner, 3 * corner),
                Rect::new(line, line, 3 * corner - 2 * line, 3 * corner - 2 * line),
            );
            for (n, p) in pieces.iter().enumerate() {
                let (right, low) = (n % 2 == 1, n >= 2);
                let grown = if n < 4 { *p } else { Rect::new(p.x, p.y - APART / 2, p.w, p.h + APART) };
                for y in grown.y..grown.bottom() {
                    for x in p.x..p.right() {
                        let px = if n < 4 {
                            let at = (
                                x - p.x + if right { o.w - corner } else { 0 },
                                y - p.y + if low { o.h - corner } else { 0 },
                            );
                            let (fx, fy) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
                            let cover =
                                ring::inside(fx, fy, o, radius + line as f32) * (1.0 - ring::inside(fx, fy, r, radius));
                            colors
                                .0
                                .mix(colors.1, (right as u8 + low as u8) as f32 / 2.0)
                                .premul((cover * 255.0) as u32)
                        } else {
                            // Top and left lead from the first colour to the middle, bottom and right on to the second.
                            let t = (x - p.x) as f32 / LONG as f32 / 2.0 + if n >= 6 { 0.5 } else { 0.0 };
                            colors.0.mix(colors.1, t).premul(255)
                        };
                        c.px[(y * LONG + x) as usize] = px;
                    }
                }
            }
            s.surface.present(Rect::new(0, 0, s.surface.w, s.surface.h));
        }
        s
    }

    /// Where the pieces are: corners from left to right and top to bottom, then top, left, bottom and right.
    fn pieces(&self) -> [Rect; 8] {
        let c = self.corner + APART;
        std::array::from_fn(|n| {
            let n = n as i32;
            if n < 4 {
                Rect::new(0, n * c, self.corner, self.corner)
            } else {
                Rect::new(0, 4 * c + (n - 4) * (self.line + 2 * APART) + APART, LONG, self.line)
            }
        })
    }

    /// Where they go around a window.
    fn around(&self, r: Rect) -> [Rect; 8] {
        let (l, c) = (self.line, self.corner);
        let o = r.grow(l);
        let (wide, high) = ((o.w - 2 * c).max(1), (o.h - 2 * c).max(1));
        [
            Rect::new(o.x, o.y, c, c),
            Rect::new(o.right() - c, o.y, c, c),
            Rect::new(o.x, o.bottom() - c, c, c),
            Rect::new(o.right() - c, o.bottom() - c, c, c),
            Rect::new(o.x + c, o.y, wide, l),
            Rect::new(o.x, o.y + c, l, high),
            Rect::new(o.x + c, o.bottom() - l, wide, l),
            Rect::new(o.right() - l, o.y + c, l, high),
        ]
    }
}

pub fn show(copy: isize, to: Rect, alpha: u8, from: Option<Rect>) {
    let mut p = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
        rcDestination: sides(to),
        opacity: alpha,
        fVisible: true.into(),
        ..Default::default()
    };
    if let Some(f) = from {
        p.dwFlags |= DWM_TNP_RECTSOURCE;
        p.rcSource = sides(f);
    }
    let _ = unsafe { DwmUpdateThumbnailProperties(copy, &p) };
}

fn crop(copy: isize, r: Rect) {
    let p = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTSOURCE,
        rcSource: RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() },
        ..Default::default()
    };
    let _ = unsafe { DwmUpdateThumbnailProperties(copy, &p) };
}

pub fn vanish(copy: isize) {
    let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default() };
    let _ = unsafe { DwmUpdateThumbnailProperties(copy, &p) };
}

impl Stage {
    pub fn new(area: Rect, swatch: Option<&Swatch>) -> Stage {
        crate::win::class(w!("TileshellStage"));
        // No pixels of its own, and programs do not take themselves for covered. Only a layered window lets
        // the pointer through; without that, focus that follows the mouse would land on the stage.
        let ex = WS_EX_LAYERED
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TRANSPARENT
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TOPMOST;
        let window = unsafe {
            CreateWindowExW(
                ex,
                w!("TileshellStage"),
                None,
                WS_POPUP,
                area.x,
                area.y,
                area.w,
                area.h,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap_or_default();
        let _ = unsafe { SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA) };
        let mut s = Stage {
            window,
            area,
            desk: HWND::default(),
            wall: 0,
            copies: Vec::new(),
            crops: Vec::new(),
            edge: Vec::new(),
            height: 0,
            cloth: None,
            holder: None,
            actors: Vec::new(),
            playing: false,
            breath: true,
        };
        s.hang();
        s.cloth = swatch.filter(|s| s.line > 0).and_then(|s| Some((s.surface.hwnd?, s.pieces().to_vec())));
        s.sew();
        s
    }

    /// The wallpaper at the back.
    fn hang(&mut self) {
        // Explorer may have started anew, and the wallpaper's window with it.
        if self.wall != 0 && unsafe { IsWindow(Some(self.desk)) }.as_bool() {
            return;
        }
        unsafe {
            if let Some((p, c)) = FindWindowW(w!("Progman"), None)
                .ok()
                .and_then(|p| Some((p, DwmRegisterThumbnail(self.window, p).ok()?)))
            {
                (self.desk, self.wall) = (p, c);
                let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
                show(c, Rect::new(0, 0, self.area.w, self.area.h), 255, Some(self.area.shift(-vx, -vy)));
                // It belongs below everything, and what is made last lies on top.
                for (_, c) in self.copies.drain(..) {
                    let _ = DwmUnregisterThumbnail(c);
                }
                self.crops.clear();
                self.sew();
            }
        }
    }

    /// Makes the pieces of the edge anew, above all copies there are.
    fn sew(&mut self) {
        self.height = self.copies.len();
        for c in self.edge.drain(..) {
            let _ = unsafe { DwmUnregisterThumbnail(c) };
        }
        let Some((h, pieces)) = self.cloth.clone() else { return };
        for from in pieces {
            if let Ok(c) = unsafe { DwmRegisterThumbnail(self.window, h) } {
                show(c, Rect::new(0, 0, 1, 1), 0, Some(from));
                vanish(c);
                self.edge.push(c);
            }
        }
    }

    fn copy(&mut self, key: Key) -> Option<(usize, isize)> {
        if let Some(n) = self.copies.iter().position(|c| c.0 == key) {
            return Some((n, self.copies[n].1));
        }
        let c = unsafe { DwmRegisterThumbnail(self.window, hwnd(key)) }.ok()?;
        self.copies.push((key, c));
        Some((self.copies.len() - 1, c))
    }

    fn tear(&mut self, n: usize) {
        let _ = unsafe { DwmUnregisterThumbnail(self.copies.remove(n).1) };
        self.height -= (n < self.height) as usize;
    }

    /// Makes a copy anew, which puts it above all others.
    fn raise(&mut self, n: usize) -> Option<(usize, isize)> {
        let key = self.copies[n].0;
        self.tear(n);
        let new = self.copy(key)?;
        self.crops.iter().filter(|c| c.key == key).for_each(|c| crop(new.1, c.part));
        Some(new)
    }

    /// Brings the coloured edge to the height of its window: above what lies below that, and below what lies above.
    fn hem(&mut self) {
        let Some(h) =
            self.actors.iter().position(|a| Some(a.path.key) == self.holder).filter(|_| !self.edge.is_empty())
        else {
            return;
        };
        let ground = |a: &Actor| a.path.from.join(a.path.to);
        let mut raised = vec![ground(&self.actors[h]).grow(4)];
        let at = |s: &Stage, i: usize| s.copies.iter().position(|c| c.0 == s.actors[i].path.key);
        if (0..h)
            .any(|i| !ground(&self.actors[i]).cut(raised[0]).empty() && at(self, i).is_some_and(|n| n >= self.height))
        {
            self.sew();
            self.actors[h].last = None;
        }
        for i in h + 1..self.actors.len() {
            let (g, Some(n)) = (ground(&self.actors[i]), at(self, i)) else { continue };
            let over = |r: &Rect| !r.cut(g).empty();
            // What lies over one that has been made anew has to be as well.
            if over(&raised[0]) && n < self.height || raised[1..].iter().any(over) {
                let Some((_, copy)) = self.raise(n) else { continue };
                (self.actors[i].copy, self.actors[i].last) = (copy, None);
                raised.push(g);
            }
        }
    }

    /// Gets ready for a window while there is time. True when it did something.
    pub fn meet(&mut self, key: Key) -> bool {
        !self.copies.iter().any(|c| c.0 == key) && self.copy(key).is_some()
    }

    /// The real window is about to get another size. If it grows, what is new in it stays blank until its program has
    /// painted, so the copy goes on showing what there was.
    pub fn hold(&mut self, key: Key, grows: bool) {
        let Some(c) = self
            .copies
            .iter()
            .find(|c| c.0 == key)
            .map(|c| c.1)
            .filter(|_| self.playing && self.actors.iter().any(|a| a.path.key == key))
        else {
            return;
        };
        let since = Instant::now() + if grows { PAINT } else { Duration::ZERO };
        if let Some(n) = self.crops.iter_mut().find(|n| n.key == key) {
            (n.since, n.looks) = (since, 0);
            return;
        }
        if !grows {
            return;
        }
        let part = seen(key);
        crop(c, part);
        self.crops.push(Crop { key, part, since, looks: 0 });
    }

    /// Forgets a window that is gone, or one that must not be copied, such as a game.
    pub fn part(&mut self, key: Key) {
        self.actors.retain(|a| a.path.key != key);
        if let Some(n) = self.copies.iter().position(|c| c.0 == key) {
            self.tear(n);
        }
        self.crops.retain(|c| c.key != key);
    }

    /// Where a window is on the stage right now, so that a new movement starts there.
    pub fn now(&self, key: Key) -> Option<(Rect, f32)> {
        self.actors.iter().find(|a| self.playing && a.path.key == key).map(Actor::now)
    }

    /// Sends everyone on their way. `cast` lists every window on this monitor, lowest first, also those that
    /// stay put; whoever is on the way to the same place already goes on undisturbed. The stage goes right
    /// below `under`. `holder` is the window that has the coloured edge.
    pub fn play(&mut self, cast: &[Path], under: Option<HWND>, holder: Option<Key>, swatch: Option<&Swatch>) {
        // The first picture is seen one or two later; it already shows the movement of that time.
        let start = Instant::now().checked_sub(AHEAD).unwrap_or_else(Instant::now);
        self.hang();
        let old = std::mem::take(&mut self.actors);
        for a in old.iter().filter(|a| !cast.iter().any(|p| p.key == a.path.key)) {
            vanish(a.copy);
        }
        // What has been placed so far: how high its copy lies, and all the ground it covers.
        // Of one that goes and one that comes, either may lie above; making copies again takes time the first picture needs.
        let mut below: Vec<(usize, Rect, bool, bool)> = Vec::new();
        for p in cast {
            let ground = p.from.join(p.to);
            let (goes, comes) = (p.fade.1 == 0.0, p.fade.1 == 1.0 && p.fade.0 < 1.0);
            let Some((mut high, mut copy)) = self.copy(p.key) else { continue };
            if below
                .iter()
                .any(|(h, g, went, came)| *h > high && !(goes && *came || comes && *went) && !g.cut(ground).empty())
            {
                // It lies over one whose copy is higher. Made again, it is the highest.
                below.iter_mut().filter(|b| b.0 > high).for_each(|b| b.0 -= 1);
                let Some(new) = self.raise(high) else { continue };
                (high, copy) = new;
            }
            below.push((high, ground, goes, comes));
            let own = old.iter().find(|a| a.path.key == p.key);
            // One that takes the place of another, as behind the same tab, goes on just as that did.
            let was = own.or_else(|| {
                old.iter().find(|a| {
                    self.playing && p.fade.0 > 0.0 && a.path.to == p.to && !cast.iter().any(|c| c.key == a.path.key)
                })
            });
            self.actors.push(match was {
                Some(a) if a.path.to == p.to && a.path.fade.1 == p.fade.1 && p.time > 0.0 => {
                    Actor { path: a.path, start: a.start, copy, last: a.last.filter(|_| a.copy == copy) }
                }
                _ => Actor { path: *p, start, copy, last: was.filter(|a| a.copy == copy).and_then(|a| a.last) },
            });
        }
        self.crown(holder);
        if !self.playing {
            // Their size may have changed since.
            self.crops.iter_mut().filter(|c| c.since < start).for_each(|c| (c.since, c.looks) = (start, 0));
        }
        self.step(swatch);
        if !self.playing {
            let a = self.area;
            let _ = unsafe {
                SetWindowPos(
                    self.window,
                    Some(under.unwrap_or(HWND_TOPMOST)),
                    a.x,
                    a.y,
                    a.w,
                    a.h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
        }
        self.playing = true;
    }

    /// Gives the coloured edge to another window, while things move or not.
    pub fn crown(&mut self, holder: Option<Key>) {
        if self.holder != holder {
            self.holder = holder;
            self.actors.iter_mut().filter(|a| Some(a.path.key) == holder).for_each(|a| a.last = None);
        }
        if !self.actors.iter().any(|a| Some(a.path.key) == holder) {
            self.edge.iter().for_each(|c| vanish(*c));
        }
        self.hem();
    }

    /// Moves everything to where it belongs at this moment. False once all have arrived.
    pub fn step(&mut self, swatch: Option<&Swatch>) -> bool {
        let (ox, oy) = (self.area.x, self.area.y);
        let mut more = false;
        let now = Instant::now();
        for n in &mut self.crops {
            if LOOKS.get(n.looks).is_none_or(|t| now < n.since + Duration::from_millis(*t)) {
                continue;
            }
            n.looks += 1;
            // The whole of it again, whatever its size is by now.
            let (part, copy) = (seen(n.key), self.copies.iter().find(|c| c.0 == n.key));
            if let Some(c) = copy.filter(|_| part != n.part && !part.empty()) {
                n.part = part;
                crop(c.1, part);
            }
        }
        for a in &mut self.actors {
            more |= a.progress() < 1.0;
            let (r, fade) = a.now();
            let now = (r.shift(-ox, -oy), (fade.clamp(0.0, 1.0) * 255.0) as u8);
            if a.last == Some(now) {
                continue;
            }
            show(a.copy, now.0, now.1, None);
            if let Some(s) = swatch.filter(|_| self.holder == Some(a.path.key)) {
                for (c, to) in self.edge.iter().zip(s.around(now.0)) {
                    show(*c, to, now.1, None);
                }
            }
            a.last = Some(now);
        }
        more
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Whether it still shows a window that has no part in what comes next.
    pub fn strays(&self, cast: &[Path]) -> bool {
        self.playing && self.actors.iter().any(|a| !cast.iter().any(|p| p.key == a.path.key))
    }

    /// Whether a program has yet to paint what is new in its window.
    pub fn waits(&self) -> bool {
        let now = Instant::now();
        self.playing && self.crops.iter().any(|c| c.since > now)
    }

    pub fn busy(&self) -> bool {
        self.playing && self.actors.iter().any(|a| a.progress() < 1.0)
    }

    /// Keeps the compositor awake: a change too small to be seen, to the wallpaper's light.
    pub fn breathe(&mut self) {
        self.breath = !self.breath;
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity: 254 + self.breath as u8,
            ..Default::default()
        };
        let _ = unsafe { DwmUpdateThumbnailProperties(self.wall, &p) };
    }

    /// Keeps the stage right below the bar. A window that floats comes to the front when it is used, at a moment only
    /// its program knows, and would then be seen twice. Asking who lies above costs nothing.
    /// `floats` are such windows and the coloured edge around them; they go below the stage from wherever they are.
    pub fn guard(&self, bar: HWND, floats: &[HWND]) {
        let mut above = unsafe { GetWindow(self.window, GW_HWNDPREV) };
        for _ in 0..400 {
            let Ok(h) = above else { break };
            above = unsafe { GetWindow(h, GW_HWNDPREV) };
            if floats.contains(&h) {
                let _ = unsafe {
                    SetWindowPos(
                        h,
                        Some(self.window),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
                    )
                };
            }
        }
        let mut own = 0;
        unsafe { GetWindowThreadProcessId(self.window, Some(&mut own)) };
        let mut above = unsafe { GetWindow(self.window, GW_HWNDPREV) };
        for _ in 0..24 {
            let Ok(h) = above else { return };
            if h == bar {
                return;
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid != own && unsafe { IsWindowVisible(h) }.as_bool() && !floats.contains(&h) {
                let _ = unsafe {
                    SetWindowPos(self.window, Some(bar), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                };
                return;
            }
            above = unsafe { GetWindow(h, GW_HWNDPREV) };
        }
    }

    /// Uncovers the real windows.
    pub fn stop(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
        self.actors.drain(..).for_each(|a| vanish(a.copy));
        self.edge.iter().for_each(|c| vanish(*c));
        self.holder = None;
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.stop();
        for c in self.copies.iter().map(|c| c.1).chain(self.edge.iter().copied()).chain([self.wall]) {
            let _ = unsafe { DwmUnregisterThumbnail(c) };
        }
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_starts_fast_and_lands_exactly() {
        assert_eq!((ease(0.0) * 1000.0).round(), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!(ease(0.25) > 0.7, "{}", ease(0.25));
        let mut last = 0.0;
        for i in 0..=100 {
            let v = ease(i as f32 / 100.0);
            assert!(v >= last - 1e-3 && v <= 1.0);
            last = v;
        }
        let (a, b) = (Rect::new(-5, 3, 11, 9), Rect::new(100, 50, 777, 333));
        assert_eq!((between(a, b, 0.0), between(a, b, 1.0)), (a, b));
    }
}
