//! The Alt+Tab strip is for the eye only. The keyboard stays with the foreground window.
//!
//! Three sheets lie on top of each other: the glass with the light behind the choice, live copies of the windows, which
//! Windows' compositor draws, and above those what rounds their corners, and the icons.

use super::*;
use crate::gfx::Canvas;
use crate::stage;
use std::rc::Rc;
use windows::Win32::Graphics::Dwm::{DwmRegisterThumbnail, DwmUnregisterThumbnail};
use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

/// Around the cards, and around the preview on its card.
const PAD: f32 = 14.0;
const INSET: f32 = 10.0;
/// Below the preview: the lower half of the icon, and the name.
const FOOT: f32 = 50.0;
const GAP: f32 = 4.0;
const ICON: f32 = 42.0;
/// On a card without a preview.
const LARGE: f32 = 68.0;
/// How many rows, and how high their previews may and must be.
const ROWS: [(usize, i32, i32); 3] = [(1, 212, 148), (2, 176, 116), (3, 140, 84)];
/// Width by height of a preview. What is wider or narrower is cropped.
const SHAPES: (f32, f32) = (0.74, 1.8);
const PLAIN: f32 = 1.2;
/// How clear a preview is that is not the choice.
const QUIET: f32 = 0.56;
/// How much the choice rises towards the eye, at its upper and lower edge.
const RISE: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    card: Rect,
    view: Rect,
    row: usize,
}

struct Layout {
    /// On the screen, with room for the shadow. Everything else is counted from its corner.
    area: Rect,
    panel: Rect,
    unit: f32,
    first: usize,
    spots: Vec<Spot>,
}

/// Parts a line into so many rows, in order, with the widest as narrow as can be. Says where each row ends.
fn rows(widths: &[i32], gap: i32, most: usize) -> (i32, Vec<usize>) {
    let part = |limit: i32| {
        let (mut ends, mut x) = (Vec::new(), 0);
        for (i, w) in widths.iter().enumerate() {
            if x > 0 && x + gap + w > limit {
                ends.push(i);
                x = 0;
            }
            x += w + if x > 0 { gap } else { 0 };
        }
        ends.push(widths.len());
        ends
    };
    let (mut low, mut high) =
        (widths.iter().copied().max().unwrap_or(0), widths.iter().map(|w| w + gap).sum::<i32>() - gap);
    while low < high {
        let mid = (low + high) / 2;
        if part(mid).len() <= most { high = mid } else { low = mid + 1 }
    }
    (high, part(high))
}

impl Layout {
    /// `shapes` has the width by height of every window. They keep their places while the choice wanders.
    fn new(screen: Rect, scale: f32, shapes: &[f32], pick: usize) -> Self {
        // A large screen is looked at from further away.
        let unit = scale * (screen.h as f32 / scale / 1080.0).clamp(0.8, 1.5);
        let px = |n: f32| (n * unit).round() as i32;
        let (pad, inset, foot, gap) = (px(PAD), px(INSET), px(FOOT), px(GAP));
        let room = ((screen.w as f32 * 0.84) as i32 - 2 * pad, (screen.h as f32 * 0.9) as i32 - 2 * pad);
        let wide = |high: i32, shape: f32| (high as f32 * shape.clamp(SHAPES.0, SHAPES.1)).round() as i32 + 2 * inset;
        let fit = |part: &[f32]| {
            ROWS.iter().filter(|r| r.0 <= part.len()).find_map(|&(most, tall, low)| {
                (low..=tall).rev().step_by(4).find_map(|high| {
                    let high = px(high as f32);
                    let widths: Vec<i32> = part.iter().map(|s| wide(high, *s)).collect();
                    let (width, ends) = rows(&widths, gap, most);
                    let height = ends.len() as i32 * (inset + high + foot + gap) - gap;
                    (width <= room.0 && height <= room.1).then_some((high, widths, width, ends))
                })
            })
        };
        // As many at a time as there is room for.
        let mut take = shapes.len();
        let (first, (high, widths, width, ends)) = loop {
            let first = if take == shapes.len() { 0 } else { (pick / take * take).min(shapes.len() - take) };
            if let Some(f) = fit(&shapes[first..first + take]) {
                break (first, f);
            }
            if take == 1 {
                let high = (room.1 - inset - foot).min(((room.0 - 2 * inset) as f32 / SHAPES.1) as i32).max(1);
                let w = wide(high, shapes[pick]);
                break (pick, (high, vec![w], w, vec![1]));
            }
            take -= 1;
        };
        let line = inset + high + foot;
        let (w, h) = (width + 2 * pad, ends.len() as i32 * (line + gap) - gap + 2 * pad);
        let edge = ((MARGIN * unit) as i32).min((screen.w - w) / 2).min((screen.h - h) / 2).max(0);
        let panel = Rect::new(edge, edge, w, h);
        let area = Rect::new(
            screen.x + (screen.w - w) / 2 - edge,
            screen.y + (screen.h - h) / 2 - edge,
            w + 2 * edge,
            h + 2 * edge,
        );
        let mut spots = Vec::new();
        let mut from = 0;
        for (row, end) in ends.into_iter().enumerate() {
            let all = widths[from..end].iter().map(|w| w + gap).sum::<i32>() - gap;
            let mut x = panel.x + (w - all) / 2;
            let y = panel.y + pad + row as i32 * (line + gap);
            for w in &widths[from..end] {
                let card = Rect::new(x, y, *w, line);
                spots.push(Spot { card, view: Rect::new(x + inset, y + inset, w - 2 * inset, high), row });
                x += w + gap;
            }
            from = end;
        }
        Self { area, panel, unit, first, spots }
    }

    fn px(&self, n: f32) -> i32 {
        (n * self.unit).round() as i32
    }

    /// Where the preview of a card is right now. It keeps its shape.
    fn risen(&self, spot: &Spot, card: &Card) -> Rect {
        let (r, up) = (spot.view, RISE * self.unit * card.lit.now());
        let (x, y) = ((up * r.w as f32 / r.h as f32).round() as i32, up.round() as i32);
        Rect::new(r.x - x, r.y - y, r.w + 2 * x, r.h + 2 * y)
    }

    /// Corners share their centres: the panel's, the card's and the preview's.
    fn radii(&self, theme: &Theme) -> (f32, f32, f32) {
        let u = self.unit;
        let panel = theme.number("panel_radius") * 1.25 * u;
        let inner = |r: f32, by: f32| if r == 0.0 { 0.0 } else { (r - by * u).max(7.0 * u) };
        let card = inner(panel, PAD);
        (panel, card, inner(card, INSET))
    }
}

struct Card {
    key: Key,
    title: String,
    /// Width by height.
    shape: f32,
    /// The part of its window that is shown, if that may be shown at all.
    part: Option<Rect>,
    live: bool,
    icon: Option<Rc<Image>>,
    /// The colour of that, on the whole.
    tint: Color,
    /// 1 while it is the choice.
    lit: Glide,
    /// What of that has been drawn.
    drawn: f32,
}

impl Card {
    fn read(app: &App, wm: &Wm, key: Key) -> Self {
        let item = wm.desk().get(key);
        let win = wm.wins.get(&key);
        let title = Some(wnd::title(key)).filter(|t| !t.trim().is_empty());
        let title = title
            .or_else(|| app.dock.items.iter().find(|i| i.windows.contains(&key)).map(|i| i.name.clone()))
            .or_else(|| win.map(|w| wnd::app_name(&w.app)))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled window".into());
        // One on another workspace has a picture too. A game must not be disturbed, and a minimised window has none.
        let safe = item.is_some_and(|i| !i.small() && i.full() != wm::Full::Own)
            && win.is_some_and(|w| app.games.known(&w.app) == Some(false))
            && !wnd::minimised(key)
            && wnd::visible(key)
            && !wnd::hung(key);
        let part = safe.then(|| stage::seen(key)).filter(|r| r.w > 0 && r.h > 0);
        let shape = part.map_or(PLAIN, |r| r.w as f32 / r.h as f32);
        Self { key, title, shape, part, live: false, icon: None, tint: white(120), lit: Glide::still(0.0), drawn: 0.0 }
    }
}

/// An icon without the empty margin that some have and others do not, so that all look equally large.
fn trim(i: &Image, side: i32) -> Image {
    let solid = |x: i32, y: i32| i.px[(y * i.w + x) as usize] >> 24 > 24;
    // The margin that all four sides have.
    let edge = (0..i.w.min(i.h) / 4).take_while(|&m| {
        (m..i.w - m).all(|n| !solid(n, m) && !solid(n, i.h - 1 - m))
            && (m..i.h - m).all(|n| !solid(m, n) && !solid(i.w - 1 - m, n))
    });
    let m = edge.count() as i32;
    let (w, h) = (i.w - 2 * m, i.h - 2 * m);
    let row = |y: i32| ((y * i.w + m) as usize, w as usize);
    let px = (m..m + h).flat_map(|y| i.px[row(y).0..row(y).0 + row(y).1].iter().copied()).collect();
    let cut = Image { w, h, px };
    if w > side { helper::shrink(&cut, side, side * h / w) } else { cut }
}

/// What colour a picture has on the whole. Vivid pixels say more than grey ones.
fn tint(i: &Image) -> Color {
    let mut sum = [0u64; 4];
    for p in &i.px {
        let c = [p >> 16 & 255, p >> 8 & 255, p & 255];
        let weight = (4 + c.iter().max().unwrap() - c.iter().min().unwrap()) as u64;
        c.iter().zip(&mut sum).for_each(|(c, s)| *s += *c as u64 * weight);
        sum[3] += (p >> 24) as u64 * weight;
    }
    let part = |n: usize| (sum[n] * 255 / sum[3].max(1)).min(255) as u8;
    Color::rgb(part(0), part(1), part(2))
}

/// Cuts what does not fit off at the right or at the bottom, where a window says least.
fn crop(part: Rect, to: Rect) -> Rect {
    let (w, h) = (part.w as f32, part.h as f32);
    let shape = to.w as f32 / to.h as f32;
    Rect { w: w.min(h * shape).round() as i32, h: h.min(w / shape).round() as i32, ..part }
}

/// The light behind the choice. To a neighbour it glides; anywhere else it goes out and comes on again.
struct Light {
    from: Rect,
    to: Rect,
    way: Glide,
    /// Where it goes out, and how bright it was there.
    gone: Option<(Rect, f32)>,
    fades: bool,
}

impl Light {
    fn still(at: Rect) -> Self {
        Self { from: at, to: at, way: Glide::still(1.0), gone: None, fades: false }
    }

    fn now(&self) -> (Rect, f32) {
        let t = self.way.now();
        (stage::between(self.from, self.to, t), if self.fades { t } else { 1.0 })
    }

    fn go(&mut self, to: Rect, near: bool) {
        let (at, bright) = self.now();
        let near = near && bright > 0.5;
        *self = Self {
            from: if near { at } else { to },
            to,
            way: Glide::still(0.0),
            gone: (!near).then_some((at, bright)),
            fades: !near,
        };
        self.way.go(1.0, 210.0);
    }

    /// Every place where something of it is to be seen.
    fn all(&self) -> impl Iterator<Item = (Rect, f32)> {
        let left = 1.0 - self.way.now();
        [self.gone.map(|(r, a)| (r, a * left)).filter(|g| g.1 > 0.0), Some(self.now())].into_iter().flatten()
    }
}

pub(super) struct Strip {
    /// Display, wallpaper, theme or windows have changed.
    pub(super) stale: bool,
    layout: Option<Layout>,
    order: Vec<Key>,
    cards: Vec<Card>,
    pick: usize,
    light: Light,
    /// Where the light was in the last picture.
    lit: Rect,
    /// The glass as it is without any choice.
    glass: Vec<u32>,
    base: Option<Surface>,
    copies: Option<Copies>,
    top: Option<Surface>,
    open: Glide,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            stale: true,
            layout: None,
            order: Vec::new(),
            cards: Vec::new(),
            pick: 0,
            light: Light::still(Rect::default()),
            lit: Rect::default(),
            glass: Vec::new(),
            base: None,
            copies: None,
            top: None,
            open: Glide::still(0.0),
        }
    }
}

impl Strip {
    pub(super) fn refresh(&mut self, app: &mut App, origin: i32, order: &[Key], pick: usize) {
        if app.mode != Mode::Live || app.wm.is_none() || order.is_empty() {
            *self = Self::default();
            return;
        }
        let pick = pick.min(order.len() - 1);
        let on_page = |l: &Layout| (l.first..l.first + l.spots.len()).contains(&pick);
        if self.stale || self.order != order || !self.layout.as_ref().is_some_and(on_page) {
            self.lay(app, origin, order, pick);
        } else if self.pick != pick {
            self.choose(pick);
        }
    }

    fn choose(&mut self, pick: usize) {
        let l = self.layout.as_ref().unwrap();
        let (old, new) = (l.spots[self.pick - l.first], l.spots[pick - l.first]);
        self.light.go(new.card, old.row == new.row && self.pick.abs_diff(pick) == 1);
        self.cards[self.pick - l.first].lit.go(0.0, 170.0);
        self.cards[pick - l.first].lit.go(1.0, 170.0);
        self.pick = pick;
    }

    fn lay(&mut self, app: &mut App, origin: i32, order: &[Key], pick: usize) {
        let wm = app.wm.as_ref().unwrap();
        let desk = wm.desk();
        // Use the current geometry, falling back to the active display only if the original was unplugged.
        let monitor = desk.monitors().iter().position(|m| m.id() == origin).unwrap_or(desk.at());
        let (screen, scale) = (desk.monitors()[monitor].area, desk.monitors()[monitor].scale);
        let mut cards: Vec<Card> = order.iter().map(|&key| Card::read(app, wm, key)).collect();
        let shapes: Vec<f32> = cards.iter().map(|c| c.shape).collect();
        let layout = Layout::new(screen, scale, &shapes, pick);
        cards.drain(..layout.first);
        cards.truncate(layout.spots.len());

        let a = layout.area;
        if self.copies.is_none() && cards.iter().any(|c| c.part.is_some()) {
            self.copies = Copies::new(a);
        }
        if let Some(copies) = &mut self.copies {
            copies.cast(&mut cards);
        }
        for card in &mut cards {
            let side = layout.px(if card.live { ICON } else { LARGE });
            let art = app.dock.items.iter().find(|i| i.windows.contains(&card.key)).map(|i| i.picture.clone());
            card.icon = art
                .and_then(|p| Some(Rc::new(trim(&*app.kit.art.whole(&p)?, side))))
                .or_else(|| IconBrush::new(side.min(layout.px(ICON)))?.picture(class_icon(card.key)));
            card.tint = card.icon.as_deref().map_or(card.tint, tint);
        }
        let card = &mut cards[pick - layout.first];
        (card.lit, card.drawn) = (Glide::still(1.0), 1.0);
        self.light = Light::still(layout.spots[pick - layout.first].card);

        let theme = &app.script.theme;
        let r = layout.panel.shift(a.x - screen.x, a.y - screen.y);
        // It lies over windows and not over the wallpaper, so it takes less light from that than other panels do.
        let bar = &app.bars[app.bar_on(monitor)];
        let light = theme.number("panel_light") * 0.6;
        let frost = bar.wall.frost(r, (screen.w, screen.h), theme.color("panel"), light, r.y, layout.px(SHEEN));
        self.glass = vec![0; (a.w * a.h) as usize];
        glass(&mut Canvas::new(&mut self.glass, a.w, a.h), theme, &frost, &layout, &cards);
        for sheet in [&mut self.base, &mut self.top] {
            let s = sheet.get_or_insert_with(|| Surface::new(Id::Tag, a, true));
            s.resize(a.w, a.h);
            (s.x, s.y) = (a.x, a.y);
        }
        if self.layout.is_none() {
            self.open.go(1.0, 130.0);
        }
        (self.order, self.cards, self.pick, self.stale) = (order.to_vec(), cards, pick, false);
        self.layout = Some(layout);
        self.draw(&mut app.kit.fonts, &app.script.theme, Rect::new(0, 0, a.w, a.h));
    }

    /// Draws a part of it, and shows that together with the copies.
    fn draw(&mut self, fonts: &mut Fonts, theme: &Theme, dirty: Rect) {
        let (Some(layout), Some(base), Some(top)) = (&self.layout, &mut self.base, &mut self.top) else { return };
        let mut c = base.canvas();
        c.clip = dirty;
        ground(&mut c, fonts, theme, &self.glass, layout, &self.cards, &self.light);
        let mut t = top.canvas();
        t.clip = dirty;
        cover(&mut t, fonts, theme, c.px, layout, &self.cards);
        let open = self.open.now();
        (base.alpha, top.alpha) = ((open * 255.0) as u8, (open * 255.0) as u8);
        base.present(dirty);
        top.present(dirty);
        if let Some(copies) = &mut self.copies {
            copies.show(layout, &self.cards, base.alpha, top.hwnd);
        }
        self.cards.iter_mut().for_each(|c| c.drawn = c.lit.now());
        self.lit = self.light.now().0;
    }

    /// The next picture, if anything moves. Says whether there will be another.
    pub(super) fn frame(&mut self, fonts: &mut Fonts, theme: &Theme) -> bool {
        let (Some(layout), Some(base)) = (&self.layout, &self.base) else { return false };
        let mut dirty = Rect::default();
        let mut add = |r: Rect| dirty = if dirty.empty() { r } else { dirty.join(r) };
        if self.light.way.moving() || self.light.now().0 != self.lit || self.light.gone.is_some() {
            add(self.lit);
            self.light.all().for_each(|l| add(l.0));
            if !self.light.way.moving() {
                self.light.gone.take().into_iter().for_each(|g| add(g.0));
            }
        }
        for (card, spot) in self.cards.iter().zip(&layout.spots).filter(|(c, _)| c.lit.now() != c.drawn) {
            add(if card.live { spot.card } else { spot.card.join(spot.view) });
        }
        let fading = base.alpha != (self.open.now() * 255.0) as u8;
        if dirty.empty() && !fading {
            return self.open.moving();
        }
        let dirty = if dirty.empty() { Rect::new(0, 0, 1, 1) } else { dirty.grow(2) };
        let all = Rect::new(0, 0, base.w, base.h);
        self.draw(fonts, theme, dirty.cut(all));
        true
    }
}

/// The compositor has its own sheet between the painted ones, as it does for the stage. No pixel on it takes the mouse.
struct Copies {
    hwnd: HWND,
    area: Option<Rect>,
    alpha: u8,
    all: Vec<CopyOf>,
}

impl Copies {
    fn new(a: Rect) -> Option<Self> {
        let class = w!("TileshellSwitchPreviews");
        win::class(class);
        let ex = WS_EX_LAYERED
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TRANSPARENT
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | WS_EX_TOPMOST;
        let hwnd =
            unsafe { CreateWindowExW(ex, class, None, WS_POPUP, a.x, a.y, a.w, a.h, None, None, None, None) }.ok()?;
        let copies = Self { hwnd, area: None, alpha: 0, all: Vec::new() };
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) }.ok()?;
        Some(copies)
    }

    /// Finds out which cards can have a live copy.
    fn cast(&mut self, cards: &mut [Card]) {
        self.all.retain(|copy| cards.iter().any(|c| c.part.is_some() && c.key == copy.key));
        for card in cards.iter_mut().filter(|c| c.part.is_some()) {
            if !self.all.iter().any(|c| c.key == card.key) {
                let Ok(id) = (unsafe { DwmRegisterThumbnail(self.hwnd, wnd::hwnd(card.key)) }) else { continue };
                self.all.push(CopyOf { key: card.key, id, last: None });
            }
            card.live = true;
        }
    }

    /// Puts every copy on its card, and the sheet right below `under`.
    fn show(&mut self, layout: &Layout, cards: &[Card], alpha: u8, under: Option<HWND>) {
        for (card, spot) in cards.iter().zip(&layout.spots) {
            let (Some(copy), Some(part)) = (self.all.iter_mut().find(|c| c.key == card.key), card.part) else {
                continue;
            };
            let clear = QUIET + (1.0 - QUIET) * card.lit.now();
            let now = (layout.risen(spot, card), crop(part, spot.view), (clear * 255.0) as u8);
            if copy.last != Some(now) {
                stage::show(copy.id, now.0, now.2, Some(now.1));
                copy.last = Some(now);
            }
        }
        if self.alpha != alpha {
            let _ = unsafe { SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA) };
            self.alpha = alpha;
        }
        let a = layout.area;
        if self.area != Some(a) {
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let above = under.unwrap_or(HWND_TOPMOST);
            if unsafe { SetWindowPos(self.hwnd, Some(above), a.x, a.y, a.w, a.h, flags) }.is_ok() {
                self.area = Some(a);
            }
        }
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        self.all.clear();
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

struct CopyOf {
    key: Key,
    id: isize,
    /// Where it is, what of its window it shows, and how clearly.
    last: Option<(Rect, Rect, u8)>,
}

impl Drop for CopyOf {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

fn class_icon(key: Key) -> HICON {
    let h = wnd::hwnd(key);
    // WM_GETICON would wait for the other program to answer; class icons are already known to Windows.
    let icon = unsafe { GetClassLongPtrW(h, GCLP_HICON) };
    HICON(if icon == 0 { unsafe { GetClassLongPtrW(h, GCLP_HICONSM) } } else { icon } as *mut _)
}

/// Draws class icons, which Windows owns.
struct IconBrush {
    dc: HDC,
    bmp: HBITMAP,
    px: *mut u32,
    side: i32,
}

impl IconBrush {
    fn new(side: i32) -> Option<Self> {
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = std::ptr::null_mut();
        let Ok(bmp) = (unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0) }) else {
            let _ = unsafe { DeleteDC(dc) };
            return None;
        };
        unsafe { SelectObject(dc, bmp.into()) };
        Some(Self { dc, bmp, px: px.cast(), side })
    }

    /// The icon as a picture of its own.
    fn picture(&mut self, icon: HICON) -> Option<Rc<Image>> {
        if icon.is_invalid() {
            return None;
        }
        let len = (self.side * self.side) as usize;
        unsafe {
            self.px.write_bytes(0, len);
            DrawIconEx(self.dc, 0, 0, icon, self.side, self.side, 0, None, DI_NORMAL).ok()?;
            let _ = GdiFlush();
        }
        let mut px = unsafe { std::slice::from_raw_parts(self.px, len) }.to_vec();
        if px.iter().all(|p| *p == 0) {
            return None;
        }
        // Old icons say nothing of how solid they are.
        if px.iter().all(|p| p >> 24 == 0) {
            px.iter_mut().filter(|p| **p != 0).for_each(|p| *p |= 0xff000000);
        }
        Some(Rc::new(Image { w: self.side, h: self.side, px }))
    }
}

impl Drop for IconBrush {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp.into());
        }
    }
}

fn white(a: u8) -> Color {
    Color { a, ..Color::rgb(255, 255, 255) }
}

/// What never moves: the panel, and the shadows of the previews.
fn glass(c: &mut Canvas<'_>, theme: &Theme, frost: &Frost, layout: &Layout, cards: &[Card]) {
    let (u, panel) = (layout.unit, layout.panel);
    let (radius, ..) = layout.radii(theme);
    c.cast(panel, radius, layout.px(14.0), 17.0 * u, 0.5);
    glass::pane(c, panel, radius, frost, panel.x, panel.y, u);
    c.clip = panel;
    for (_, spot) in cards.iter().zip(&layout.spots).filter(|(c, _)| c.live) {
        c.shadow(spot.view.shift(0, layout.px(4.0)), 8.0 * u, 0.36);
    }
}

/// The lowest sheet: the glass, the light behind the choice, and its name.
fn ground(
    c: &mut Canvas<'_>,
    fonts: &mut Fonts,
    theme: &Theme,
    glass: &[u32],
    layout: &Layout,
    cards: &[Card],
    light: &Light,
) {
    let (w, clip) = (c.w, c.clip);
    for y in clip.y..clip.bottom() {
        let row = (y * w + clip.x) as usize..(y * w + clip.right()) as usize;
        c.px[row.clone()].copy_from_slice(&glass[row]);
    }
    let (_, radius, _) = layout.radii(theme);
    for (r, bright) in light.all() {
        c.fill(r, radius, theme.color("selected").fade(bright));
        for _ in 0..2 {
            c.fill(r, radius, theme.color("fill_strong").fade(bright));
        }
        c.outline(r, radius, layout.unit.round().max(1.0) as i32, white(96).fade(bright), white(30).fade(bright));
    }
    for (card, spot) in cards.iter().zip(&layout.spots) {
        let lit = card.lit.now();
        if lit <= 0.0 || spot.card.cut(clip).empty() {
            continue;
        }
        let line = fonts.fit(&card.title, Style::new(14.0 * layout.unit, 600, false), spot.view.w as f32);
        let x = spot.card.x as f32 + (spot.card.w as f32 - line.width) / 2.0;
        let y = spot.card.bottom() as f32 - 17.0 * layout.unit - line.height / 2.0;
        fonts.draw(c, &line, x.round(), y.round(), theme.color("text").fade(lit));
    }
}

/// The uppermost sheet: it rounds the corners of the copies with the `below` they lie on, and has the icons.
fn cover(c: &mut Canvas<'_>, fonts: &mut Fonts, theme: &Theme, below: &[u32], layout: &Layout, cards: &[Card]) {
    let u = layout.unit;
    let (.., radius) = layout.radii(theme);
    let line = u.round().max(1.0) as i32;
    c.clear(c.clip);
    for (card, spot) in cards.iter().zip(&layout.spots) {
        let r = layout.risen(spot, card);
        // Closer to the edge of its card, and round about the same middle still.
        let radius = if radius == 0.0 { 0.0 } else { (radius + RISE * u * card.lit.now()).round() };
        if spot.card.cut(c.clip).empty() {
            continue;
        }
        let side = layout.px(if card.live { ICON } else { LARGE });
        let mut at = Rect::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side);
        if card.live {
            c.round_off(r, radius, below);
            at.y = spot.view.bottom() - side * 2 / 3;
            c.shadow(at.grow(-side / 8).shift(0, layout.px(3.0)), 5.0 * u, 0.34);
        } else {
            // In the colour of its app, so that it does not look like a preview that failed.
            c.fill(r, radius, theme.color("fill"));
            c.fill(r, radius, card.tint.fade(0.2 + 0.12 * card.lit.now()));
        }
        c.outline(r, radius, line, white(56), white(30));
        if let Some(i) = &card.icon {
            c.image(i, at.x + (side - i.w) / 2, at.y + (side - i.h) / 2, 0.0);
            continue;
        }
        c.fill(at, side as f32 * 0.24, theme.color("panel"));
        c.fill(at, side as f32 * 0.24, theme.color("fill_strong"));
        let initial = card.title.chars().find(|c| c.is_alphanumeric()).unwrap_or('·').to_uppercase().to_string();
        let l = fonts.line(&initial, Style::new(side as f32 * 0.46, 600, false));
        let (x, y) = (at.x as f32 + (side as f32 - l.width) / 2.0, at.y as f32 + (side as f32 - l.height) / 2.0);
        fonts.draw(c, &l, x, y, theme.color("text"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something like a window, for a picture without any.
    fn window(c: &mut Canvas<'_>, r: Rect, kind: usize) {
        let rgb = Color::rgb;
        let (ground, bar, ink) = [
            (rgb(250, 250, 252), rgb(232, 233, 238), rgb(70, 76, 92)),
            (rgb(24, 26, 34), rgb(33, 36, 46), rgb(150, 162, 196)),
            (rgb(13, 15, 20), rgb(22, 24, 30), rgb(126, 214, 160)),
            (rgb(243, 239, 232), rgb(228, 222, 212), rgb(110, 92, 80)),
        ][kind % 4];
        let clip = c.clip;
        c.clip = r;
        c.fill(r, 0.0, ground);
        c.fill(Rect { h: r.h / 11, ..r }, 0.0, bar);
        let step = (r.h / 15).max(4);
        for n in 2..13 {
            let long = [0.62, 0.8, 0.35, 0.72, 0.5, 0.86, 0.28][(n + kind * 3) % 7];
            let at = r.w / 12 * if kind % 4 == 1 { 1 + (n as i32 % 3) } else { 1 };
            let bar = Rect::new(r.x + at, r.y + n as i32 * step, (r.w as f32 * long) as i32 - at / 2, step / 3);
            c.fill(bar, step as f32 / 6.0, ink.fade(if n % 4 == 0 { 0.95 } else { 0.5 }));
        }
        c.clip = clip;
    }

    #[test]
    fn switch_strip_offscreen() {
        let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell");
        let script = Script::new(&shell).unwrap();
        let theme = &script.theme;
        let mut fonts = Fonts::new(&shell.join("assets/Inter.ttc")).unwrap();
        let screen = Rect::new(-2560, 0, 2560, 1440);
        let names = ["Quarterly plan — Browser", "main.rs — Editor", "Terminal", "Inbox", "Holiday photos", "Music"];
        let shapes = [1.83, 0.92, 0.92, 1.3, PLAIN, PLAIN];
        let mut cards: Vec<Card> = (0..names.len())
            .map(|i| Card {
                key: i as Key,
                title: names[i].into(),
                shape: shapes[i],
                part: None,
                live: i < 4,
                icon: IconBrush::new(56).and_then(|mut b| {
                    b.picture(unsafe { LoadIconW(None, [IDI_APPLICATION, IDI_SHIELD, IDI_INFORMATION][i % 3]) }.ok()?)
                }),
                tint: white(120),
                lit: Glide::still(f32::from(i == 1)),
                drawn: 0.0,
            })
            .collect();
        cards[5].icon = None;
        cards.iter_mut().for_each(|c| c.tint = c.icon.as_deref().map_or(c.tint, tint));
        let layout = Layout::new(screen, 1.0, &shapes, 1);
        let (a, panel) = (layout.area, layout.panel);
        assert_eq!((a.cut(screen), layout.first, layout.spots.len()), (a, 0, 6));
        let wall = Wall::plain(Color::rgb(92, 84, 190));
        let frost =
            wall.frost(panel, (a.w, a.h), theme.color("panel"), theme.number("panel_light") * 0.6, panel.y, 120);
        let mut still = vec![0; (a.w * a.h) as usize];
        glass(&mut Canvas::new(&mut still, a.w, a.h), theme, &frost, &layout, &cards);
        let (mut base, mut top) = (still.clone(), still.clone());
        let light = Light::still(layout.spots[1].card);
        ground(&mut Canvas::new(&mut base, a.w, a.h), &mut fonts, theme, &still, &layout, &cards, &light);
        cover(&mut Canvas::new(&mut top, a.w, a.h), &mut fonts, theme, &base, &layout, &cards);
        let at = |x: i32, y: i32| (y * a.w + x) as usize;
        let (view, other) = (layout.risen(&layout.spots[1], &cards[1]), layout.spots[0]);
        // Only the choice has light behind it and a name below.
        assert_ne!(base[at(view.x - 3, view.y + 40)], still[at(view.x - 3, view.y + 40)]);
        assert_eq!(base[at(other.view.x - 3, other.view.y + 40)], still[at(other.view.x - 3, other.view.y + 40)]);
        let named = |r: Rect| {
            let y = r.bottom() - layout.px(17.0);
            (r.x + 20..r.right() - 20).any(|x| base[at(x, y)] & 0xff > 200)
        };
        assert!(named(layout.spots[1].card) && !named(other.card));
        // The corner of a copy is hidden by just what lies below it, and its middle is not.
        assert_eq!(top[at(view.x, view.y)], base[at(view.x, view.y)]);
        assert_eq!(top[at(view.x + view.w / 2, view.y + view.h / 3)], 0);
        if let Some(path) = std::env::var_os("TILESHELL_SWITCH_SHOT") {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
            let mut out = vec![0xff1b1a38; base.len()];
            let mut c = Canvas::new(&mut out, a.w, a.h);
            let sheet = |c: &mut Canvas<'_>, px: &[u32]| {
                c.px.iter_mut().zip(px).for_each(|(to, p)| *to = crate::gfx::over(*to, *p));
            };
            sheet(&mut c, &base);
            for (i, s) in layout.spots.iter().enumerate().filter(|(i, _)| cards[*i].live) {
                window(&mut c, layout.risen(s, &cards[i]), i);
                c.fill(
                    layout.risen(s, &cards[i]),
                    0.0,
                    Color::rgb(27, 26, 56).fade(if i == 1 { 0.0 } else { 1.0 - QUIET }),
                );
            }
            sheet(&mut c, &top);
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
            let result = helper::write_png(Path::new(&path), &Image { w: a.w, h: a.h, px: out });
            unsafe { CoUninitialize() };
            result.unwrap();
        }
    }

    #[test]
    fn cards_stay_on_the_screen_and_in_order() {
        let shapes: Vec<f32> = (0..40).map(|i| [1.83, 0.92, PLAIN, 0.4, 3.0][i % 5]).collect();
        for (screen, scale) in [
            (Rect::new(0, 0, 840, 700), 1.5),
            (Rect::new(-2560, 0, 2560, 1440), 1.0),
            (Rect::new(0, 0, 3840, 2160), 2.0),
            (Rect::new(0, 0, 1080, 1920), 1.0),
            (Rect::new(0, 0, 640, 480), 3.0),
        ] {
            for n in [1, 2, 3, 5, 7, 12, 21, 40] {
                let mut pages: Vec<(usize, Vec<Spot>)> = Vec::new();
                for pick in 0..n {
                    let l = Layout::new(screen, scale, &shapes[..n], pick);
                    assert!((l.first..l.first + l.spots.len()).contains(&pick), "{screen:?} {n} {pick}");
                    assert_eq!(l.area.cut(screen), l.area, "{screen:?} {n}");
                    for (i, s) in l.spots.iter().enumerate() {
                        assert_eq!((s.card.cut(l.panel), s.view.cut(s.card)), (s.card, s.view));
                        if let Some(next) = l.spots.get(i + 1) {
                            assert!(next.row == s.row && next.card.x > s.card.right() || next.row == s.row + 1);
                        }
                    }
                    // Nothing moves while the choice wanders over a page.
                    match pages.iter().find(|p| p.0 == l.first) {
                        Some(p) => assert_eq!(p.1, l.spots),
                        None => pages.push((l.first, l.spots)),
                    }
                }
            }
        }
        let few = Layout::new(Rect::new(0, 0, 2560, 1440), 1.0, &[1.78, 1.78], 0);
        assert!(few.spots[0].view.w > 480, "{:?}", few.spots[0]);
    }

    #[test]
    fn a_window_of_another_shape_is_cropped_and_not_drawn_out() {
        let to = Rect::new(0, 0, 180, 100);
        assert_eq!(crop(Rect::new(7, 0, 1800, 1000), to), Rect::new(7, 0, 1800, 1000));
        assert_eq!(crop(Rect::new(7, 0, 3600, 1000), to), Rect::new(7, 0, 1800, 1000));
        assert_eq!(crop(Rect::new(7, 0, 900, 1000), to), Rect::new(7, 0, 900, 500));
    }
}
