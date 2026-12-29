//! The Alt+Tab strip is for the eye only. The keyboard stays with the foreground window.

use super::*;
use crate::gfx::{Canvas, over};
use windows::Win32::Graphics::Dwm::{DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail};
use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

const MOST: usize = 7;
const CARD_W: f32 = 164.0;
const CARD_H: f32 = 144.0;
const ICON: f32 = 36.0;

struct Layout {
    area: Rect,
    scale: f32,
    first: usize,
    count: usize,
    pick: usize,
    total: usize,
}

impl Layout {
    fn new(screen: Rect, scale: f32, len: usize, pick: usize) -> Self {
        let scale = scale.min(screen.w as f32 / 240.0).min(screen.h as f32 / 236.0);
        let px = |n: f32| (n * scale).round() as i32;
        let (edge, wide, gap) = (px(32.0), px(CARD_W), px(8.0));
        let fits = ((screen.w - 2 * edge + gap) / (wide + gap)).max(1) as usize;
        let count = len.min(fits).min(MOST);
        let first = pick.saturating_sub(count / 2).min(len - count);
        let width = 2 * edge + count as i32 * (wide + gap) - gap;
        let height = px(218.0);
        let area = Rect::new(screen.x + (screen.w - width) / 2, screen.y + (screen.h - height) / 2, width, height);
        Self { area, scale, first, count, pick, total: len }
    }

    fn px(&self, n: f32) -> i32 {
        (n * self.scale).round() as i32
    }

    fn panel(&self) -> Rect {
        Rect::new(0, 0, self.area.w, self.area.h).grow(-self.px(20.0))
    }

    fn card(&self, i: usize) -> Rect {
        let w = self.px(CARD_W);
        Rect::new(self.px(32.0) + (w + self.px(8.0)) * i as i32, self.px(42.0), w, self.px(CARD_H))
    }

    fn preview(&self, i: usize) -> Rect {
        let r = self.card(i);
        let edge = self.px(8.0);
        Rect::new(r.x + edge, r.y + edge, r.w - 2 * edge, self.px(79.0))
    }
}

struct Card {
    key: Key,
    title: String,
    location: String,
    state: String,
    icon: HICON,
    safe: bool,
    live: bool,
}

impl Card {
    fn read(app: &App, wm: &Wm, key: Key) -> Self {
        let desk = wm.desk();
        let item = desk.get(key);
        let win = wm.wins.get(&key);
        let title = wnd::title(key);
        let name = || {
            app.dock
                .items
                .iter()
                .find(|i| i.windows.contains(&key))
                .map_or_else(|| win.map_or_else(String::new, |w| wnd::app_name(&w.app)), |i| i.name.clone())
        };
        let title = if title.trim().is_empty() {
            let name = name();
            if name.is_empty() { "Untitled window".into() } else { name }
        } else {
            title
        };
        let icon = class_icon(key);
        let (mut location, mut state) = (String::new(), String::new());
        let mut safe = false;
        if let Some(item) = item {
            let place = item.place();
            let monitor = desk.shows(place).or_else(|| desk.monitors().iter().position(|m| m.id() == place / 100));
            location = match place {
                wm::SPECIAL => "Scratchpad".into(),
                p if p > wm::SPECIAL => "Console".into(),
                p => format!("Workspace {}", p % 100),
            };
            if let Some(m) = monitor {
                use std::fmt::Write;
                let _ = write!(location, " · Monitor {}", m + 1);
            }
            let small = item.small() || wnd::minimised(key);
            if small {
                state.push_str("Minimised");
            }
            let kind = if item.pinned() {
                "Pinned"
            } else if item.float() || !small && !item.locked() && item.full() == wm::Full::No && !desk.tiled(key) {
                "Floating"
            } else {
                ""
            };
            if !kind.is_empty() {
                if small {
                    state.push_str(" · ");
                }
                state.push_str(kind);
            }
            safe = !small
                && !item.locked()
                && item.full() != wm::Full::Own
                && desk.shows(place).is_some()
                && win.is_some_and(|w| w.shown() && app.games.known(&w.app) == Some(false))
                && wnd::visible(key)
                && !wnd::hung(key)
                && wnd::cloaked(key) == 0;
        }
        Self { key, title, location, state, icon, safe, live: false }
    }
}

#[derive(Default)]
pub(super) struct Strip {
    pub(super) frost: Option<Frost>,
    previews: Option<Previews>,
    surface: Option<Surface>,
    icons: Option<IconBrush>,
}

impl Strip {
    pub(super) fn refresh(&mut self, app: &mut App, origin: i32, order: &[Key], pick: usize) {
        let Some(wm) = app.wm.as_ref().filter(|_| app.mode == Mode::Live && !order.is_empty()) else {
            *self = Self::default();
            return;
        };
        let desk = wm.desk();
        // Use the current geometry, falling back to the active display only if the original was unplugged.
        let monitor = desk.monitors().iter().position(|m| m.id() == origin).unwrap_or(desk.at());
        let screen = &desk.monitors()[monitor];
        let pick = pick.min(order.len() - 1);
        let layout = Layout::new(screen.area, screen.scale, order.len(), pick);
        let mut cards: Vec<_> =
            order[layout.first..layout.first + layout.count].iter().map(|&key| Card::read(app, wm, key)).collect();
        let icons = layout.px(ICON);
        if cards.iter().any(|c| !c.icon.is_invalid()) && self.icons.as_ref().is_none_or(|b| b.side != icons) {
            self.icons = IconBrush::new(icons);
        }
        if self.previews.is_none() && cards.iter().any(|c| c.safe) {
            self.previews = Previews::new(layout.area);
        }
        if let Some(previews) = &mut self.previews {
            previews.update(&mut cards, &layout);
        }
        let a = layout.area;
        // Sample the original monitor's wallpaper once, not on every Tab repeat.
        let frost = self.frost.get_or_insert_with(|| {
            let r = layout.panel().shift(a.x - screen.area.x, a.y - screen.area.y);
            app.frost_panel(app.bar_on(monitor), r, r.y)
        });
        let surface = self.surface.get_or_insert_with(|| Surface::new(Id::Tag, a, true));
        surface.resize(a.w, a.h);
        (surface.x, surface.y) = (a.x, a.y);
        let finish = Finish { theme: &app.script.theme, frost, focus: wm.set.ring };
        paint(&mut surface.canvas(), &mut app.kit.fonts, finish, self.icons.as_mut(), &layout, &cards);
        surface.present(Rect::new(0, 0, a.w, a.h));
        if let Some(previews) = &mut self.previews {
            previews.present(a);
        }
    }
}

/// The compositor has its own sheet above the painted one, as it does for the stage. No pixel on it takes the mouse.
struct Previews {
    hwnd: HWND,
    area: Option<Rect>,
    copies: Vec<CopyOf>,
}

impl Previews {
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
        let previews = Self { hwnd, area: None, copies: Vec::new() };
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) }.ok()?;
        Some(previews)
    }

    fn update(&mut self, cards: &mut [Card], layout: &Layout) {
        self.copies.retain(|copy| cards.iter().any(|c| c.safe && c.key == copy.key));
        for (i, card) in cards.iter_mut().enumerate().filter(|(_, c)| c.safe) {
            let copy = match self.copies.iter().position(|c| c.key == card.key) {
                Some(i) => &mut self.copies[i],
                None => {
                    let Some(copy) = CopyOf::new(self.hwnd, card.key) else { continue };
                    self.copies.push(copy);
                    self.copies.last_mut().unwrap()
                }
            };
            // Keep square thumbnail edges off the rounded corners of the well.
            let at = fit(layout.preview(i).grow(-layout.px(3.0)), copy.size);
            if copy.at != at {
                crate::stage::show(copy.id, at, 255, None);
                copy.at = at;
            }
            card.live = true;
        }
    }

    fn present(&mut self, a: Rect) {
        if self.copies.is_empty() {
            if self.area.take().is_some() {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
        } else if self.area != Some(a) {
            let shown = unsafe {
                SetWindowPos(self.hwnd, Some(HWND_TOPMOST), a.x, a.y, a.w, a.h, SWP_NOACTIVATE | SWP_SHOWWINDOW)
            };
            if shown.is_ok() {
                self.area = Some(a);
            }
        }
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.copies.clear();
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

struct CopyOf {
    key: Key,
    id: isize,
    size: SIZE,
    at: Rect,
}

impl CopyOf {
    fn new(dst: HWND, key: Key) -> Option<Self> {
        let id = unsafe { DwmRegisterThumbnail(dst, wnd::hwnd(key)) }.ok()?;
        let mut copy = Self { key, id, size: SIZE::default(), at: Rect::default() };
        copy.size = unsafe { DwmQueryThumbnailSourceSize(id) }.ok()?;
        (copy.size.cx > 0 && copy.size.cy > 0).then_some(copy)
    }
}

impl Drop for CopyOf {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}

fn fit(r: Rect, size: SIZE) -> Rect {
    let k = (r.w as f32 / size.cx as f32).min(r.h as f32 / size.cy as f32);
    let (w, h) = ((size.cx as f32 * k).round().max(1.0) as i32, (size.cy as f32 * k).round().max(1.0) as i32);
    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

fn class_icon(key: Key) -> HICON {
    let h = wnd::hwnd(key);
    // WM_GETICON would wait for the other program to answer; class icons are already known to Windows.
    let icon = unsafe { GetClassLongPtrW(h, GCLP_HICON) };
    HICON(if icon == 0 { unsafe { GetClassLongPtrW(h, GCLP_HICONSM) } } else { icon } as *mut _)
}

/// One small bitmap reused for class icons, which Windows owns.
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

    fn draw(&mut self, c: &mut Canvas<'_>, r: Rect, icon: HICON) -> bool {
        if icon.is_invalid() {
            return false;
        }
        let len = (self.side * self.side) as usize;
        unsafe {
            self.px.write_bytes(0, len);
            if DrawIconEx(self.dc, 0, 0, icon, r.w, r.h, 0, None, DI_NORMAL).is_err() {
                return false;
            }
            let _ = GdiFlush();
        }
        let px = unsafe { std::slice::from_raw_parts(self.px, len) };
        let rows = || px.chunks_exact(self.side as usize).take(r.h as usize).map(|row| &row[..r.w as usize]);
        let alpha = rows().flatten().any(|p| p >> 24 != 0);
        if !alpha && !rows().flatten().any(|p| *p != 0) {
            return false;
        }
        for (y, row) in (r.y..).zip(rows()) {
            let at = (y * c.w + r.x) as usize;
            for (dst, &p) in c.px[at..at + row.len()].iter_mut().zip(row) {
                if alpha && p >> 24 != 0 {
                    *dst = over(*dst, p);
                } else if !alpha && p != 0 {
                    *dst = p | 0xff000000;
                }
            }
        }
        true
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

fn text(c: &mut Canvas<'_>, fonts: &mut Fonts, text: &str, style: Style, r: Rect, color: Color, align: Align) {
    let line = fonts.fit(text, style, r.w as f32);
    let slack = r.w as f32 - line.width;
    let x = r.x as f32
        + match align {
            Align::Center => slack / 2.0,
            Align::End => slack,
            _ => 0.0,
        };
    fonts.draw(c, &line, x, r.y as f32 + (r.h as f32 - line.height) / 2.0, color);
}

struct Finish<'a> {
    theme: &'a Theme,
    frost: &'a Frost,
    focus: (Color, Color),
}

fn paint(
    c: &mut Canvas<'_>,
    fonts: &mut Fonts,
    Finish { theme, frost, focus }: Finish<'_>,
    mut icons: Option<&mut IconBrush>,
    layout: &Layout,
    cards: &[Card],
) {
    let p = |n| layout.px(n);
    let scale = layout.scale;
    let color = |s| theme.color(s);
    let panel = layout.panel();
    let radius = theme.number("panel_radius") * scale;
    c.cast(panel, radius, p(5.0), 7.0 * scale, 0.55);
    glass::pane(c, panel, radius, frost, panel.x, panel.y, scale);
    let header = Rect::new(p(34.0), p(22.0), c.w - 2 * p(34.0), p(18.0));
    text(c, fonts, "Recent windows", Style::new(12.0 * scale, 600, false), header, color("dim"), Align::Start);
    text(
        c,
        fonts,
        &format!("{} / {}", layout.pick + 1, layout.total),
        Style::new(11.0 * scale, 500, true),
        header,
        color("dim"),
        Align::End,
    );
    for (i, card) in cards.iter().enumerate() {
        let r = layout.card(i);
        let on = layout.first + i == layout.pick;
        let radius = radius.min(14.0 * scale);
        c.fill(r, radius, color(if on { "selected" } else { "fill" }));
        if on {
            c.focus(r, radius, p(2.0).max(1), focus);
        }
        let view = layout.preview(i);
        c.fill(view, radius * 0.5, color("glass").fade(0.5));
        let icon_at = if card.live {
            Rect::new(view.x, r.y + p(92.0), p(17.0), p(17.0))
        } else {
            let side = p(ICON);
            Rect::new(view.x + (view.w - side) / 2, view.y + (view.h - side) / 2, side, side)
        };
        let drawn = icons.as_deref_mut().is_some_and(|brush| brush.draw(c, icon_at, card.icon));
        if !card.live && !drawn {
            c.fill(icon_at, 10.0 * scale, color("fill_strong"));
            let initial = card.title.chars().find(|c| c.is_alphanumeric()).unwrap_or('·');
            let mut bytes = [0; 4];
            text(
                c,
                fonts,
                initial.encode_utf8(&mut bytes),
                Style::new(17.0 * scale, 600, false),
                icon_at,
                color("dim"),
                Align::Center,
            );
        }
        let shift = if card.live && drawn { p(23.0) } else { 0 };
        let label = |y, h| Rect::new(view.x, r.y + p(y), view.w, p(h));
        let title = label(91.0, 18.0);
        text(
            c,
            fonts,
            &card.title,
            Style::new(13.0 * scale, if on { 600 } else { 500 }, false),
            Rect::new(title.x + shift, title.y, title.w - shift, title.h),
            color("text"),
            Align::Start,
        );
        let small = Style::new(10.5 * scale, 500, false);
        text(c, fonts, &card.location, small, label(111.0, 13.0), color("dim"), Align::Start);
        if !card.state.is_empty() {
            text(c, fonts, &card.state, small, label(125.0, 13.0), color("dim"), Align::Start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_strip_offscreen() {
        let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell");
        let script = Script::new(&shell).unwrap();
        let mut fonts = Fonts::new(&shell.join("assets/Inter.ttc")).unwrap();
        let monitor = Rect::new(-1280, 0, 1280, 720);
        let layout = Layout::new(monitor, 1.0, 12, 5);
        let names = [
            ("Inbox · Mail", "Workspace 2 · Monitor 2", "Floating", Some(IDI_INFORMATION)),
            ("Notes — a long title that does not fit", "Workspace 2 · Monitor 2", "Minimised", None),
            ("Tileshell · Windows Terminal", "Workspace 4 · Monitor 1", "", Some(IDI_APPLICATION)),
            ("Release checklist", "Workspace 6 · Monitor 1", "Pinned", None),
            ("Downloads", "Workspace 10 · Monitor 2", "Minimised · Floating", Some(IDI_SHIELD)),
            ("Settings", "Workspace 2 · Monitor 1", "", None),
            ("Scratchpad", "Scratchpad · Monitor 1", "Floating", None),
        ];
        let cards: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(i, (title, place, state, icon))| Card {
                key: i as Key,
                title: title.into(),
                location: place.into(),
                state: state.into(),
                icon: icon.and_then(|id| unsafe { LoadIconW(None, id) }.ok()).unwrap_or_default(),
                safe: false,
                live: false,
            })
            .collect();
        assert_eq!(layout.area.cut(monitor), layout.area);
        assert!((2 * (layout.area.x - monitor.x) + layout.area.w - monitor.w).abs() <= 1);
        let mut surface = Surface::new(Id::Tag, layout.area, false);
        let mut c = surface.canvas();
        let mut brush = IconBrush::new(layout.px(ICON));
        let panel = layout.panel();
        let theme = &script.theme;
        let wall = Wall::plain(Color::rgb(172, 114, 63));
        let frost =
            wall.frost(panel, (c.w, c.h), theme.color("panel"), theme.number("panel_light"), panel.y, SHEEN as i32);
        let focus = (Color::rgb(126, 224, 192), Color::rgb(124, 184, 241));
        paint(&mut c, &mut fonts, Finish { theme, frost: &frost, focus }, brush.as_mut(), &layout, &cards);
        let pixel = |x, y| c.px[(y * c.w + x) as usize];
        let (plain, picked) = (layout.card(2), layout.card(5 - layout.first));
        for y in [picked.y, picked.bottom() - 1] {
            let x = picked.x + picked.w / 2;
            let expected = focus.0.mix(focus.1, 0.25 + 0.5 * (y - picked.y) as f32 / picked.h as f32).premul(255);
            assert_eq!(pixel(x, y), expected);
            assert_ne!(pixel(plain.x + plain.w / 2, y), expected);
        }
        let title_top = picked.y + layout.px(95.0);
        let blank = pixel(picked.right() - layout.px(5.0), title_top);
        assert!(
            (title_top..title_top + layout.px(12.0)).any(|y| {
                (picked.x + layout.px(8.0)..picked.right() - layout.px(8.0)).any(|x| pixel(x, y) != blank)
            }),
            "the selected title is visible"
        );
        if let Some(path) = std::env::var_os("TILESHELL_SWITCH_SHOT") {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
            let mut px = c.px.to_vec();
            px.iter_mut().for_each(|p| *p = over(0xff303646, *p));
            let result = helper::write_png(Path::new(&path), &Image { w: c.w, h: c.h, px });
            unsafe { CoUninitialize() };
            result.unwrap();
        }
    }

    #[test]
    fn switch_strip_keeps_the_pick_in_view() {
        let screen = Rect::new(0, 0, 840, 700);
        for pick in 0..34 {
            let layout = Layout::new(screen, 1.5, 34, pick);
            assert!((layout.first..layout.first + layout.count).contains(&pick));
            assert!(layout.first + layout.count <= 34);
            assert_eq!(layout.area.cut(screen), layout.area);
        }
        let slot = Rect::new(12, 40, 100, 60);
        assert_eq!(fit(slot, SIZE { cx: 900, cy: 1800 }), Rect::new(47, 40, 30, 60));
        assert_eq!(fit(slot, SIZE { cx: 1800, cy: 900 }), Rect::new(12, 45, 100, 50));
    }
}
