//! Everything at a glance: each workspace as a card with its windows on it, live. A click goes to a window or a
//! workspace, a window can be dragged from card to card, and typing goes on in search.

use super::*;
use crate::board::{Board, Of, Piece};
use crate::ring::Ring;

struct Card {
    place: i32,
    /// The monitor it belongs to, as the window manager counts.
    monitor: usize,
    rect: Rect,
    name: String,
    /// From back to front, with where each lies on the card.
    wins: Vec<(Key, Rect)>,
}

pub struct Overview {
    board: Board,
    bar: usize,
    area: Rect,
    cards: Vec<Card>,
    pick: usize,
    ring: Ring,
    labels: Vec<Surface>,
    /// Minimised windows, along the bottom: which, and where its name stands.
    sunk: Vec<(Key, Rect, Surface)>,
    /// The window under the pointer.
    over: Option<Key>,
    /// A window in the hand: which, where it was taken, and its place then.
    held: Option<(Key, (i32, i32), Rect, bool)>,
    closing: bool,
    /// Where the pointer was when it opened; until it moves, it means nothing.
    rest: Option<(i32, i32)>,
    /// The cards keep their order for as long as it is open.
    order: Vec<i32>,
    /// Everything lies still and is marked.
    settled: bool,
}

const TIME: f32 = 340.0;

impl Overview {
    pub fn is_open(&self) -> bool {
        !self.closing
    }

    pub fn window(&self) -> Key {
        self.board.window().0 as Key
    }
}

impl App {
    pub(super) fn toggle_overview(&mut self) {
        if self.overview.is_some() {
            return self.leave_overview(None);
        }
        let Some(w) = &self.wm else { return };
        // Over a film, but not over a game that is being played.
        if self.gaming && w.covered(w.desk().at()) || self.mode != Mode::Live {
            return;
        }
        let focus = w.set.ring;
        let bar = self.here();
        self.close_panel();
        self.close_search();
        let k = self.on(bar);
        let area = self.bars[bar].area;
        let corner = (14.0 * k).round() as i32;
        let theme = &self.script.theme;
        let board = Board::new(area, theme.color("glass").mix(Color::rgb(0, 0, 0), 0.45), corner);
        let ring = Ring::new(3, focus, true);
        let here = self.wm.as_ref().map_or(0, |w| w.desk().here().front());
        self.overview = Some(Overview {
            board,
            bar,
            area,
            cards: Vec::new(),
            pick: 0,
            ring,
            labels: Vec::new(),
            sunk: Vec::new(),
            over: None,
            held: None,
            closing: false,
            rest: Some(wnd::pointer()),
            order: Vec::new(),
            settled: false,
        });
        self.deal_cards();
        let o = self.overview.as_mut().unwrap();
        o.pick = o.cards.iter().position(|c| c.place == here).unwrap_or(0);
        let pieces = pieces(o, Some(here), false);
        o.board.lay(&pieces, TIME);
        // It comes to the front with the keyboard, and the words belong above it.
        self.keyboard();
        self.write_labels();
        self.write_sunk();
    }

    /// Finds out what there is and gives every workspace its card.
    fn deal_cards(&mut self) {
        let k = self.on(self.overview.as_ref().map_or(0, |o| o.bar));
        let (Some(w), Some(o)) = (&self.wm, &mut self.overview) else { return };
        let order: HashMap<Key, usize> = wnd::all().into_iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut cards: Vec<Card> = Vec::new();
        let mut spaces = w.spaces_in_use();
        if o.order.is_empty() {
            o.order = spaces.iter().map(|s| s.0).collect();
        } else {
            // One that has become empty stays, and a fresh one is not needed while there are those from before.
            for p in o.order.iter().filter(|p| **p < 900_000) {
                if !spaces.iter().any(|s| s.0 == *p) {
                    if let Some(m) = w.desk().monitors().iter().position(|m| m.slot(p % 100) == *p) {
                        spaces.push((*p, m, format!("Workspace {}", p % 100)));
                    }
                }
            }
            spaces.retain(|s| o.order.contains(&s.0) || w.desk().items().any(|(_, v)| v.place() == s.0 && !v.small()));
            spaces.sort_by_key(|s| o.order.iter().position(|p| *p == s.0).unwrap_or(usize::MAX));
            o.order = spaces.iter().map(|s| s.0).collect();
        }
        for (place, monitor, name) in spaces {
            let mut wins: Vec<(Key, Rect)> = w
                .desk()
                .items()
                .filter(|(_, v)| v.place() == place && !v.small())
                .map(|(k, _)| (k, w.wins[&k].at))
                .collect();
            wins.sort_by_key(|(k, _)| std::cmp::Reverse(order.get(k).copied().unwrap_or(0)));
            cards.push(Card { place, monitor, rect: Rect::default(), name, wins });
        }
        // The size that lets all of them fit, in as many columns as that takes.
        let gap = (34.0 * k) as i32;
        let label = (34.0 * k) as i32;
        let edge = (56.0 * k) as i32;
        let room = Rect::new(
            o.area.x + edge,
            o.area.y + if self.script.theme.bottom { 0 } else { self.bars[o.bar].surface.h } + gap / 2,
            o.area.w - 2 * edge,
            o.area.h - self.bars[o.bar].surface.h - gap - edge / 2,
        );
        // The names of minimised windows have a line of their own below all cards.
        let room = if w.desk().items().any(|(_, v)| v.small()) {
            Rect { h: room.h - (64.0 * k) as i32, ..room }
        } else {
            room
        };
        let n = cards.len().max(1) as i32;
        let aspect = o.area.w as f32 / o.area.h as f32;
        let size = |cols: i32| {
            let rows = (n + cols - 1) / cols;
            let w = ((room.w - gap * (cols - 1)) / cols) as f32;
            let h = ((room.h - gap * (rows - 1)) / rows - label) as f32;
            // One card alone need not fill the screen.
            w.min(h * aspect).min(o.area.w as f32 * 0.46) as i32
        };
        let cols = (1..=n).max_by_key(|c| (size(*c), -c)).unwrap_or(1);
        let (cw, rows) = (size(cols), (n + cols - 1) / cols);
        let ch = (cw as f32 / aspect) as i32;
        let top = room.y + (room.h - rows * (ch + label) - (rows - 1) * gap) / 2;
        for (i, c) in cards.iter_mut().enumerate() {
            let (col, row) = (i as i32 % cols, i as i32 / cols);
            let here = (n - row * cols).min(cols);
            let left = room.x + (room.w - here * cw - (here - 1) * gap) / 2;
            c.rect = Rect::new(left + col * (cw + gap), top + row * (ch + label + gap), cw, ch);
            let m = w.desk().monitors()[c.monitor].area;
            let s = (cw as f32 / m.w as f32).min(ch as f32 / m.h as f32);
            let at = |v: i32| (v as f32 * s).round() as i32;
            for (_, r) in &mut c.wins {
                let (x, y) = (c.rect.x + at(r.x - m.x), c.rect.y + at(r.y - m.y));
                *r = Rect::new(x, y, at(r.w), at(r.h)).cut(c.rect);
            }
        }
        o.pick = o.pick.min(cards.len().saturating_sub(1));
        o.cards = cards;
    }

    /// The name below each card.
    fn write_labels(&mut self) {
        let k = self.on(self.overview.as_ref().map_or(0, |o| o.bar));
        let Some(o) = &mut self.overview else { return };
        let (h, theme) = ((26.0 * k) as i32, &self.script.theme);
        o.labels.truncate(o.cards.len());
        for (i, c) in o.cards.iter().enumerate() {
            let at = Rect::new(c.rect.x, c.rect.bottom() + (8.0 * k) as i32, c.rect.w, h);
            if o.labels.len() == i {
                o.labels.push(Surface::new(Id::Tag, at, true));
            }
            let s = &mut o.labels[i];
            s.resize(at.w, at.h);
            (s.x, s.y) = (at.x, at.y);
            let mut text = c.name.clone();
            if let Some((key, _)) = c.wins.iter().find(|w| Some(w.0) == o.over) {
                text = wnd::title(*key);
            } else if c.wins.is_empty() && c.place < 900_000 {
                text = format!("{text}, empty");
            }
            let on = i == o.pick;
            let mut canvas = s.canvas();
            canvas.clear(Rect::new(0, 0, at.w, at.h));
            let l = self.kit.fonts.fit(
                &text,
                Style::new(13.0 * k, if on { 600 } else { 500 }, false),
                at.w as f32 - 12.0 * k,
            );
            self.kit.fonts.draw(
                &mut canvas,
                &l,
                (at.w as f32 - l.width) / 2.0,
                (h as f32 - l.height) / 2.0,
                theme.color(if on { "text" } else { "dim" }),
            );
            s.present(Rect::new(0, 0, at.w, at.h));
            if let Some(h) = s.hwnd {
                let _ = unsafe {
                    SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                };
            }
        }
    }

    /// The names of minimised windows, below all cards.
    fn write_sunk(&mut self) {
        let list: Vec<(Key, String)> = self.wm.as_ref().map(Wm::sunk).unwrap_or_default().into_iter().take(8).collect();
        let k = self.on(self.overview.as_ref().map_or(0, |o| o.bar));
        let px = |v: f32| (v * k).round() as i32;
        let Some(o) = &mut self.overview else { return };
        o.sunk.clear();
        let style = Style::new(12.5 * k, 500, false);
        let mut made: Vec<(Key, std::rc::Rc<crate::text::Line>, Option<String>)> = Vec::new();
        for (key, title) in list {
            let l = self.kit.fonts.fit(&title, style, 190.0 * k);
            let picture = self.dock.items.iter().find(|i| i.windows.contains(&key)).map(|i| i.picture.clone());
            made.push((key, l, picture));
        }
        let wide = |l: &crate::text::Line| l.width as i32 + px(52.0);
        let head = self.kit.fonts.line("Minimised", style);
        let lead = if made.is_empty() { 0 } else { head.width as i32 + px(14.0) };
        let total: i32 = lead + made.iter().map(|m| wide(&m.1) + px(8.0)).sum::<i32>() - px(8.0);
        let (mut x, y, h) = (o.area.x + (o.area.w - total) / 2, o.area.bottom() - px(50.0), px(34.0));
        if lead > 0 {
            let mut s = Surface::new(Id::Tag, Rect::new(x, y, lead, h), true);
            let mut c = s.canvas();
            c.clear(Rect::new(0, 0, lead, h));
            self.kit.fonts.draw(&mut c, &head, 0.0, (h as f32 - head.height) / 2.0, self.script.theme.color("faint"));
            s.present(Rect::new(0, 0, lead, h));
            o.sunk.push((0, Rect::default(), s));
            x += lead;
        }
        for (key, l, picture) in made {
            let r = Rect::new(x, y, wide(&l), h);
            x += r.w + px(8.0);
            let mut s = Surface::new(Id::Tag, r, true);
            let mut c = s.canvas();
            c.clear(Rect::new(0, 0, r.w, h));
            c.fill(Rect::new(0, 0, r.w, h), h as f32 / 2.0, self.script.theme.color("fill_strong"));
            if let Some(i) = picture.and_then(|p| self.kit.art.get(&p, px(18.0), px(18.0))) {
                c.image_faded(&i, px(12.0), (h - i.h) / 2, 0.0, 0.8);
            }
            self.kit.fonts.draw(
                &mut c,
                &l,
                px(38.0) as f32,
                (h as f32 - l.height) / 2.0,
                self.script.theme.color("dim"),
            );
            s.present(Rect::new(0, 0, r.w, h));
            o.sunk.push((key, r, s));
        }
    }

    /// Closes it: towards a window or a workspace, or back to where the user was.
    pub(super) fn leave_overview(&mut self, to: Option<(i32, Option<Key>)>) {
        let Some(o) = self.overview.as_mut().filter(|o| !o.closing) else { return };
        o.closing = true;
        o.labels.clear();
        o.sunk.clear();
        o.ring.hide();
        let Some(w) = &mut self.wm else { return };
        let (place, key) = to.unwrap_or((w.desk().here().front(), None));
        // Below the board, everything goes to its place at once.
        let motion = std::mem::replace(&mut w.set.motion, false);
        match key {
            Some(k) => w.take(k, true),
            None if to.is_some() => w.visit(place),
            // The window in use has the keyboard back.
            None => {}
        }
        w.set.motion = motion;
        // The card grows into the monitor it belongs to; one of another monitor just makes way.
        let o = self.overview.as_mut().unwrap();
        let grows =
            o.cards.iter().find(|c| c.place == place).is_some_and(|c| w.desk().monitors()[c.monitor].area == o.area);
        for c in &mut o.cards {
            c.wins.retain(|(k, _)| wnd::alive(*k));
        }
        let pieces = pieces(o, grows.then_some(place), true);
        o.board.lay(&pieces, 260.0);
        self.windows_changed();
    }

    pub(super) fn overview_frame(&mut self) -> bool {
        let Some(o) = &mut self.overview else { return false };
        let more = o.board.step();
        if o.closing {
            if !more {
                self.overview = None;
            }
            return more;
        }
        if !more && !o.settled {
            if let Some(c) = o.cards.get(o.pick) {
                o.ring.show(c.rect, 255, self.bars[o.bar].scale);
                o.ring.stack(HWND_TOPMOST);
                for h in o.labels.iter().chain(o.sunk.iter().map(|s| &s.2)).filter_map(|l| l.hwnd) {
                    let _ = unsafe {
                        SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)
                    };
                }
                o.settled = true;
            }
        }
        more || o.held.is_some()
    }

    /// Windows came or went while it is open.
    pub(super) fn refresh_overview(&mut self) {
        if self.overview.as_ref().is_none_or(|o| o.closing || o.held.is_some()) {
            return;
        }
        self.deal_cards();
        let o = self.overview.as_mut().unwrap();
        o.ring.hide();
        o.ring.recolor(self.wm.as_ref().unwrap().set.ring);
        o.settled = false;
        let pieces = pieces(o, None, false);
        o.board.lay(&pieces, 260.0);
        self.write_labels();
        self.write_sunk();
    }

    fn choose_card(&mut self, n: usize) {
        if let Some(o) = self.overview.as_mut().filter(|o| o.pick != n && n < o.cards.len()) {
            o.pick = n;
            o.ring.show(o.cards[n].rect, 255, self.bars[o.bar].scale);
            self.write_labels();
        }
    }

    pub(super) fn overview_event(&mut self, e: Event) -> Option<Event> {
        let Some(o) = &mut self.overview else { return Some(e) };
        let area = o.area;
        if o.closing
            && matches!(
                e,
                Event::Move(Id::Board, ..)
                    | Event::Down(Id::Board, ..)
                    | Event::Up(Id::Board, ..)
                    | Event::Close(Id::Board)
            )
        {
            return None;
        }
        match e {
            Event::Move(Id::Board, x, y) => {
                // Windows also reports a pointer that rests while the window below it changes.
                if o.rest.is_some_and(|r| r == wnd::pointer()) {
                    return None;
                }
                o.rest = None;
                let (x, y) = (x + area.x, y + area.y);
                if let Some((k, from, was, moved)) = &mut o.held {
                    *moved |= (x - from.0).abs().max((y - from.1).abs()) > 6;
                    if *moved {
                        let to = was.shift(x - from.0, y - from.1);
                        o.board.carry(*k, to);
                    }
                }
                let card = o.cards.iter().position(|c| c.rect.grow(8).has(x, y));
                let over = card.and_then(|c| o.cards[c].wins.iter().rev().find(|w| w.1.has(x, y))).map(|w| w.0);
                let news = over != o.over;
                o.over = over;
                match card {
                    // In the hand or not, the card below the pointer is the one meant.
                    Some(c) if c != o.pick => self.choose_card(c),
                    _ if news => self.write_labels(),
                    _ => {}
                }
            }
            Event::Down(Id::Board, x, y) => {
                let (x, y) = (x + area.x, y + area.y);
                o.held = o
                    .cards
                    .iter()
                    .flat_map(|c| c.wins.iter().rev())
                    .find(|w| w.1.has(x, y))
                    .map(|w| (w.0, (x, y), w.1, false));
            }
            Event::Up(Id::Board, x, y) => {
                let (x, y) = (x + area.x, y + area.y);
                let card = o.cards.iter().find(|c| c.rect.grow(8).has(x, y)).map(|c| c.place);
                if let Some(k) = o.sunk.iter().find(|s| s.1.has(x, y)).map(|s| s.0).filter(|_| o.held.is_none()) {
                    let here = self.wm.as_ref().map_or(0, |w| w.desk().here().front());
                    return {
                        self.leave_overview(Some((here, Some(k))));
                        None
                    };
                }
                match (o.held.take(), card) {
                    (Some((k, _, _, true)), place) => {
                        if let (Some(p), Some(w)) = (place, &mut self.wm) {
                            let motion = std::mem::replace(&mut w.set.motion, false);
                            w.hand_over(k, p);
                            w.set.motion = motion;
                        }
                        self.refresh_overview();
                    }
                    (Some((k, ..)), Some(p)) => self.leave_overview(Some((p, Some(k)))),
                    (None, Some(p)) => self.leave_overview(Some((p, None))),
                    _ => self.leave_overview(None),
                }
            }
            Event::Middle(Id::Board, ..) => {
                if let Some(k) = o.over {
                    wnd::close(k);
                }
            }
            Event::Menu(Id::Board, ..) | Event::Close(Id::Board) => self.leave_overview(None),
            Event::Key(vk) if !o.closing => {
                let n = o.cards.len();
                let same_row = |a: usize, b: usize| o.cards[a].rect.y == o.cards[b].rect.y;
                let pick = o.pick;
                match VIRTUAL_KEY(vk) {
                    VK_ESCAPE => self.leave_overview(None),
                    VK_RETURN | VK_SPACE => {
                        let place = o.cards[pick].place;
                        self.leave_overview(Some((place, None)));
                    }
                    VK_RIGHT | VK_TAB => self.choose_card((pick + 1) % n),
                    VK_LEFT => self.choose_card((pick + n - 1) % n),
                    VK_DOWN | VK_UP => {
                        let mid = |c: usize| o.cards[c].rect.x + o.cards[c].rect.w / 2;
                        let down = VIRTUAL_KEY(vk) == VK_DOWN;
                        let to = (0..n)
                            .filter(|c| !same_row(*c, pick) && (o.cards[*c].rect.y > o.cards[pick].rect.y) == down)
                            .min_by_key(|c| {
                                ((o.cards[*c].rect.y - o.cards[pick].rect.y).abs(), (mid(*c) - mid(pick)).abs())
                            });
                        if let Some(c) = to {
                            self.choose_card(c);
                        }
                    }
                    VIRTUAL_KEY(d @ 0x30..=0x39) => {
                        let slot = if d == 0x30 { 10 } else { d as i32 - 0x30 };
                        let place = self.wm.as_ref().map_or(0, |w| w.desk().here().slot(slot));
                        self.leave_overview(Some((place, None)));
                    }
                    _ => {}
                }
            }
            Event::Char(c) if c.is_alphabetic() && !o.closing => {
                self.leave_overview(None);
                self.toggle_search();
                self.field.windows = true;
                self.typed(c);
            }
            // Once it is closing, search has the keyboard, and what is typed on belongs there.
            Event::Char(_) if !o.closing => {}
            e => return Some(e),
        }
        None
    }
}

/// What lies on the board, from the ground up. `full` is the workspace that fills the monitor at the beginning, or with
/// `leaving` at the end.
fn pieces(o: &Overview, full: Option<i32>, leaving: bool) -> Vec<Piece> {
    let way = |small: Rect, large: Rect| if leaving { (small, large) } else { (large, small) };
    let fade = |on: bool| {
        if on {
            (1.0, 1.0)
        } else if leaving {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        }
    };
    let opening = full.is_some() || leaving;
    let mut out =
        vec![Piece { of: Of::Ground, from: o.area, to: o.area, fade: if opening { fade(false) } else { (1.0, 1.0) } }];
    // The one that fills the screen lies above the others.
    let mut order: Vec<&Card> = o.cards.iter().collect();
    order.sort_by_key(|c| Some(c.place) == full);
    for c in order {
        let grows = Some(c.place) == full;
        let r = c.rect;
        // Where something on the card is when the card fills the monitor.
        let s = o.area.w as f32 / r.w as f32;
        let large = |i: Rect| {
            let at = |v: i32| (v as f32 * s).round() as i32;
            if grows { Rect::new(o.area.x + at(i.x - r.x), o.area.y + at(i.y - r.y), at(i.w), at(i.h)) } else { i }
        };
        let shown = if opening { fade(grows) } else { (1.0, 1.0) };
        let (from, to) = way(r, large(r));
        out.push(Piece { of: Of::Wall(o.area), from, to, fade: shown });
        for (k, i) in &c.wins {
            let (from, to) = way(*i, large(*i));
            out.push(Piece { of: Of::Window(*k), from, to, fade: shown });
        }
        for n in 0..4 {
            let q = (r.w / 26).clamp(8, 22);
            let i =
                Rect::new(if n % 2 == 0 { r.x } else { r.right() - q }, if n < 2 { r.y } else { r.bottom() - q }, q, q);
            let (from, to) = way(i, large(i));
            out.push(Piece { of: Of::Corner(n), from, to, fade: if opening { fade(false) } else { (1.0, 1.0) } });
        }
    }
    out
}
