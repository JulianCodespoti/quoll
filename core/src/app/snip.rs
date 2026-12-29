//! Taking a screenshot: the screen dims, the window under the pointer stands out, and a click takes it. Dragging takes any
//! part, Enter the whole monitor. With the key, the screen stands still as it was: menus and hints can be taken too. The picture goes to the clipboard and into the folder of screenshots.

use super::*;
use crate::ring::Ring;
use windows::Win32::Graphics::Gdi::*;

pub struct Snip {
    /// All monitors together.
    area: Rect,
    /// Receives the pointer and the keyboard; below it, the dark sheet with a hole in it.
    catcher: HWND,
    sheet: HWND,
    /// The screen as it was when the key went down, and the window that shows it below everything here.
    photo: Option<(win::Photo, HWND)>,
    ring: Ring,
    tag: Surface,
    /// Windows from front to back.
    wins: Vec<(Key, Rect)>,
    /// The cards of messages that lie over them.
    cards: Vec<Rect>,
    from: Option<(i32, i32)>,
    pick: Rect,
}

impl Snip {
    pub fn window(&self) -> Key {
        self.catcher.0 as Key
    }
}

impl Drop for Snip {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.sheet);
            let _ = DestroyWindow(self.catcher);
            if let Some((_, h)) = &self.photo {
                let _ = DestroyWindow(*h);
            }
        }
    }
}

impl App {
    pub(super) fn start_snip(&mut self) {
        if self.snip.is_some() || self.mode != Mode::Live {
            return;
        }
        let area = self.bars.iter().fold(Rect::default(), |a, b| a.join(b.area));
        // Before anything closes for lack of the keyboard. From search it is the screen without search that is wanted.
        let photo = if self.by_key { win::Photo::take(area) } else { None };
        let photo = photo.map(|p| {
            let h = p.show(Id::Ring, area);
            (p, h)
        });
        let cards =
            self.news.card.iter().map(|p| Rect::new(p.surface.x, p.surface.y, p.surface.w, p.surface.h)).collect();
        self.leave_overview(None);
        self.overview = None;
        self.close_panel();
        self.close_search();
        let wins = wnd::all()
            .into_iter()
            .filter(|k| wnd::cloaked(*k) == 0 && !wnd::minimised(*k) && wnd::sort(*k).is_some())
            .map(|k| (k, wnd::bounds(k)))
            .collect();
        let theme = &self.script.theme;
        let ring = Ring::new(2, (theme.color("accent"), theme.color("violet")), true);
        let (sheet, catcher) = (win::veil(Id::Ring, area, 120, false), win::veil(Id::Snip, area, 1, true));
        self.snip = Some(Snip {
            area,
            catcher,
            sheet,
            photo,
            ring,
            tag: Surface::new(Id::Tag, Rect::new(0, 0, 1, 1), true),
            wins,
            cards,
            from: None,
            pick: Rect::default(),
        });
        self.keyboard();
        let (x, y) = wnd::pointer();
        self.point_snip(x, y);
    }

    /// The pointer moved to this place on the screen.
    fn point_snip(&mut self, x: i32, y: i32) {
        let bar = self.bars.iter().position(|b| b.area.has(x, y)).unwrap_or(0);
        let (k, monitor) = (self.on(bar), self.bars[bar].area);
        let Some(s) = &mut self.snip else { return };
        let pick = match s.from {
            Some((a, b)) => Rect::new(a.min(x), b.min(y), (a - x).abs().max(1), (b - y).abs().max(1)),
            None => s.wins.iter().find(|w| w.1.has(x, y)).map_or(monitor, |w| w.1.cut(monitor)),
        };
        if pick == s.pick {
            return;
        }
        s.pick = pick;
        let hole = pick.shift(-s.area.x, -s.area.y);
        unsafe {
            let all = CreateRectRgn(0, 0, s.area.w, s.area.h);
            let cut = CreateRectRgn(hole.x, hole.y, hole.right(), hole.bottom());
            CombineRgn(Some(all), Some(all), Some(cut), RGN_DIFF);
            let _ = DeleteObject(cut.into());
            // Windows owns the shape from here on.
            SetWindowRgn(s.sheet, Some(all), true);
        }
        if pick.w > 40 && pick.h > 40 {
            s.ring.show(pick, 255, k);
            s.ring.stack(s.catcher);
        } else {
            s.ring.hide();
        }
        // How large it is, below its corner or inside when there is no room.
        let l = self.kit.fonts.line(&format!("{} \u{d7} {}", pick.w, pick.h), Style::new(12.0 * k, 600, true));
        let (w, h) = (l.width as i32 + (20.0 * k) as i32, (26.0 * k) as i32);
        let gap = (10.0 * k) as i32;
        let below = pick.bottom() + gap + h < monitor.bottom();
        s.tag.resize(w, h);
        s.tag.x = (pick.right() - w).clamp(monitor.x + gap, monitor.right() - w - gap);
        s.tag.y = if below { pick.bottom() + gap } else { pick.bottom() - h - gap };
        let mut c = s.tag.canvas();
        c.clear(Rect::new(0, 0, w, h));
        c.fill(Rect::new(0, 0, w, h), h as f32 / 2.0, self.script.theme.color("panel").fade(0.94));
        self.kit.fonts.draw(
            &mut c,
            &l,
            (w as f32 - l.width) / 2.0,
            (h as f32 - l.height) / 2.0,
            self.script.theme.color("text"),
        );
        s.tag.present(Rect::new(0, 0, w, h));
        if let Some(t) = s.tag.hwnd {
            let _ = unsafe { SetWindowPos(t, Some(s.catcher), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }

    /// Takes a part of the screen, or nothing. `of` is the window that was clicked.
    pub(super) fn end_snip(&mut self, take: Option<Rect>, of: Option<Key>) {
        let Some(mut s) = self.snip.take() else { return };
        let (area, cards) = (s.area, std::mem::take(&mut s.cards));
        let photo = s.photo.take().map(|(p, h)| {
            let _ = unsafe { DestroyWindow(h) };
            p
        });
        drop(s);
        let Some(r) = take else { return };
        if let Some(p) = photo {
            return shots::capture_from(p, (area.x, area.y), r, of, cards);
        }
        // The sheet has to be off the screen before the picture is taken.
        let _ = unsafe { DwmFlush() };
        let _ = unsafe { DwmFlush() };
        match win::Photo::take(area).filter(|_| of.is_some() && cards.iter().any(|c| !c.cut(r).empty())) {
            Some(p) => shots::capture_from(p, (area.x, area.y), r, of, cards),
            None => shots::capture(r),
        }
    }

    pub(super) fn snip_event(&mut self, e: Event) -> Option<Event> {
        let Some(s) = &mut self.snip else { return Some(e) };
        let (ox, oy) = (s.area.x, s.area.y);
        match e {
            Event::Move(Id::Snip, x, y) => self.point_snip(x + ox, y + oy),
            Event::Down(Id::Snip, x, y) => s.from = Some((x + ox, y + oy)),
            Event::Up(Id::Snip, x, y) => {
                let from = s.from.take();
                // A click takes what stood out.
                let mut of = None;
                if from.is_some_and(|f| (f.0 - x - ox).abs().max((f.1 - y - oy).abs()) < 6) {
                    s.pick = Rect::default();
                    of = s.wins.iter().find(|w| w.1.has(x + ox, y + oy)).map(|w| w.0);
                    self.point_snip(x + ox, y + oy);
                }
                let pick = self.snip.as_ref().unwrap().pick;
                self.end_snip(Some(pick), of);
            }
            Event::Menu(Id::Snip, ..) => self.end_snip(None, None),
            Event::Close(Id::Snip) => self.end_snip(None, None),
            Event::Key(vk) if VIRTUAL_KEY(vk) == VK_ESCAPE => self.end_snip(None, None),
            Event::Key(vk) if VIRTUAL_KEY(vk) == VK_RETURN || VIRTUAL_KEY(vk) == VK_SPACE => {
                let (x, y) = wnd::pointer();
                let monitor = self.bars.iter().find(|b| b.area.has(x, y)).map(|b| b.area);
                self.end_snip(monitor, None);
            }
            Event::Key(_) | Event::Char(_) | Event::Leave(Id::Snip) | Event::Middle(Id::Snip, ..) => {}
            e => return Some(e),
        }
        None
    }
}
