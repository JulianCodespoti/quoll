//! The search panel: a text field, its results, and running them.

use super::*;
use crate::emoji::{ACROSS, Emoji};

/// What the field looks through.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Scope {
    #[default]
    All,
    Clips,
    Emoji,
}

/// Room for results, and the height of one with a picture, in logical pixels.
const MOST: f32 = 612.0;
const PICTURE: f32 = 84.0;
/// The size of one emoji's cell, and how many lines of them are in view.
const CELL: (f32, f32) = (53.0, 50.0);
const LINES: usize = 8;

/// What the title of something that cannot be taken back begins with after the first Enter.
const AGAIN: &str = "Enter once more: ";

fn tall(r: &Row) -> f32 {
    if matches!(r.face, Face::Picture(_)) { PICTURE } else { 44.0 }
}

impl App {
    pub(super) fn field_height(&self) -> f32 {
        64.0
    }

    /// Where each result and section title goes, in logical pixels below the field, from the first in view on.
    pub(super) fn plan(&self) -> (Vec<(Option<&'static str>, f32)>, f32) {
        if self.field.scope == Scope::Emoji {
            return (Vec::new(), 12.0 + CELL.1 * self.lines().clamp(1, LINES) as f32 + 40.0);
        }
        let (mut y, mut last, mut out) = (6.0, "", Vec::new());
        for r in self.field.rows.iter().skip(self.field.base) {
            let title = (r.section != last).then_some(r.section);
            last = r.section;
            let top = y + if title.is_some() { 26.0 } else { 0.0 };
            if top + tall(r) > MOST {
                break;
            }
            out.push((title, top));
            y = top + tall(r) + 2.0;
        }
        (
            out,
            if self.field.rows.is_empty() { if self.field.scope == Scope::All { 0.0 } else { 64.0 } } else { y + 10.0 },
        )
    }

    /// Lines of emoji there are.
    fn lines(&self) -> usize {
        self.field.cells.len().div_ceil(ACROSS)
    }

    /// Scrolls so that what is chosen is in view.
    fn follow_pick(&mut self) {
        if self.field.scope == Scope::Emoji {
            let line = self.field.pick / ACROSS;
            self.field.base = self.field.base.clamp((line + 1).saturating_sub(LINES), line);
            return;
        }
        if self.field.pick < self.field.base {
            self.field.base = self.field.pick;
        }
        while self.field.pick >= self.field.base + self.plan().0.len() && self.field.base < self.field.pick {
            self.field.base += 1;
        }
    }

    pub(super) fn scroll_search(&mut self, by: f64) {
        let most = match self.field.scope {
            Scope::Emoji => self.lines().saturating_sub(LINES),
            _ => self.field.rows.len().saturating_sub(self.plan().0.len().max(1)),
        };
        let to = (self.field.base as f64 - by * if self.field.scope == Scope::Emoji { 1.0 } else { 2.0 })
            .round()
            .clamp(0.0, most as f64) as usize;
        if to != self.field.base {
            self.field.base = to;
            self.field.turn += 1;
            let shown = self.plan().0.len().max(1);
            self.field.pick = match self.field.scope {
                Scope::Emoji => {
                    self.field.pick.clamp(to * ACROSS, ((to + LINES) * ACROSS).min(self.field.cells.len()) - 1)
                }
                _ => self.field.pick.clamp(to, to + shown - 1),
            };
            self.show_results();
        }
    }

    pub fn toggle_search(&mut self) {
        self.toggle_scope(Scope::All);
    }

    /// Opens search with something typed already. When that is there, it closes.
    pub fn search_for(&mut self, text: &str) {
        let open = self.search.as_ref().is_some_and(|s| !s.closing);
        if open && self.field.scope == Scope::All && self.field.text == text {
            return self.close_search();
        }
        if open {
            self.enter_scope(Scope::All);
        } else {
            self.toggle_search();
        }
        self.set_query(text);
        self.show_results();
    }

    /// Opens search for one kind of thing. When it is open for another, it goes over to this one.
    pub fn toggle_scope(&mut self, scope: Scope) {
        if self.search.as_ref().is_some_and(|s| !s.closing) {
            if self.field.scope == scope {
                return self.close_search();
            }
            return self.enter_scope(scope);
        }
        self.leave_overview(None);
        self.close_panel();
        self.files.open();
        crate::hands::give("outputs", crate::audio::look);
        self.catalog.settings = search::Settings::load();
        let bar = self.here();
        let k = self.on(bar);
        let m = (MARGIN * k) as i32;
        let w = (680.0 * k) as i32;
        let area = self.bars[bar].area;
        let (ox, oy) = self.origin(bar);
        let place = Rect::new((area.w - w) / 2, (area.h as f32 * 0.24) as i32, w, (700.0 * k) as i32);
        // One that was just closing may still show more than this one will.
        let reach = self.search.as_ref().map_or(0, |s| s.reach);
        let surface = match self.search.take() {
            Some(s) => s.surface,
            None => self.surface(Id::Search, place.grow(m).shift(ox, oy)),
        };
        // The first frame already shows something.
        let mut open = Glide::still(0.35);
        open.go(1.0, 180.0);
        self.field = Field { turn: self.field.turn + 1, ..Default::default() };
        self.before = self.wm.as_ref().map_or(0, Wm::focused);
        self.search = Some(SearchPanel {
            bar,
            surface,
            frost: Frost::empty(w),
            place,
            open,
            height: Glide::still(self.field_height()),
            closing: false,
            blink: true,
            reach,
            touched: Rect::default(),
            pick: Glide::still(0.0),
            turn: 0,
            lit: 0.0,
        });
        self.mouse = wnd::pointer();
        if scope == Scope::All {
            self.paint_search();
            self.present_search(true);
        } else {
            // It opens at its full height at once.
            self.enter_scope(scope);
        }
        self.keyboard();
        unsafe { SetTimer(Some(self.host), 2, 530, None) };
    }

    fn enter_scope(&mut self, scope: Scope) {
        self.field = Field { turn: self.field.turn + 1, scope, ..Default::default() };
        self.emoji = (scope == Scope::Emoji).then(Emoji::load);
        self.query();
        self.show_results();
    }

    pub fn close_search(&mut self) {
        if let Some(s) = self.search.as_mut().filter(|s| !s.closing) {
            s.closing = true;
            self.files.close();
            self.catalog.settings = Default::default();
            crate::calc::rest();
            self.emoji = None;
            s.open.go(0.0, 120.0);
            let _ = unsafe { KillTimer(Some(self.host), 2) };
            if self.mode == Mode::Memory {
                self.search = None;
            }
        }
    }

    /// Search everything for the field's text. Returns with the instant results in place.
    pub fn query(&mut self) {
        self.field.turn += 1;
        (self.field.pick, self.field.base) = (0, 0);
        match self.field.scope {
            Scope::All => {}
            Scope::Clips => {
                self.field.rows = search::clip_rows(&self.field.text);
                return;
            }
            Scope::Emoji => {
                self.field.cells = self.emoji.as_ref().map(|e| e.find(&self.field.text)).unwrap_or_default();
                return;
            }
        }
        self.instant();
        self.field.pick = 0;
        let q = self.field.text.trim();
        // A single letter matches everything and means nothing.
        let answered = self.field.rows.iter().any(|r| matches!(r.act, Act::Volume(_)));
        if q.chars().count() >= 2 && !answered && !q.starts_with('?') && !search::is_path(q) {
            let sure = self.field.rows.iter().any(|r| !matches!(r.act, Act::Web(_) | Act::Say(..)));
            self.files.ask(self.field.turn, q, sure);
        }
    }

    /// The results that are there at once.
    fn instant(&mut self) {
        self.field.rows = search::rows(&self.field.text, &self.catalog, &self.commands, &self.keys.list);
        if let Some(row) = self.quit_row() {
            self.field.rows.insert(0, row);
        }
        let open = self.wm.as_ref().map(|w| w.titles()).unwrap_or_default();
        let open: Vec<_> = open
            .into_iter()
            .map(|(k, title, place, app, id)| (k, title, place, self.catalog.of(&app, id.as_deref())))
            .collect();
        search::with_windows(
            &mut self.field.rows,
            search::window_rows(&self.field.text, &open),
            &self.field.text,
            self.field.windows,
        );
        self.field.filed = false;
    }

    /// The open list of copies has a new one. The choice stays where it is, unless it was the newest.
    pub(super) fn copied(&mut self) {
        if self.field.scope != Scope::Clips || self.search.as_ref().is_none_or(|s| s.closing) {
            return;
        }
        let number = |r: &Row| if let Act::Clip(id) = r.act { Some(id) } else { None };
        let (pick, base) = (self.field.pick, self.field.base);
        let chosen = self.field.rows.get(pick).and_then(number).filter(|_| pick > 0);
        self.query();
        if let Some(i) = chosen.and_then(|c| self.field.rows.iter().position(|r| number(r) == Some(c))) {
            (self.field.pick, self.field.base) = (i, base + i.saturating_sub(pick));
        }
        self.show_files();
    }

    pub fn set_query(&mut self, text: &str) {
        self.field.text = text.into();
        self.field.caret = text.len();
        self.field.anchor = text.len();
        self.query();
    }

    pub(super) fn files_found(&mut self, turn: u64, hits: Vec<(bool, String)>) -> bool {
        if turn != self.field.turn {
            return false;
        }
        if self.field.filed {
            // Better ones have been found. They do not come between the user and what is about to be chosen.
            if self.field.pick > 0 {
                return false;
            }
            self.instant();
        }
        self.field.filed = true;
        search::with_files(&mut self.field.rows, &self.field.text, hits);
        true
    }

    /// Repaints the search panel and lets its height follow the results.
    pub fn show_results(&mut self) {
        let h = self.field_height() + self.plan().1;
        if let Some(s) = &mut self.search {
            s.height.go(h, 180.0);
            s.blink = true;
        }
        self.paint_search();
        self.present_search(true);
        self.drawn = true;
    }

    /// Shows files that came in. While the panel is still growing, its next frame does that.
    pub(super) fn show_files(&mut self) {
        let h = self.field_height() + self.plan().1;
        if let Some(s) = self.search.as_mut().filter(|s| s.height.moving()) {
            s.height.go(h, 180.0);
        } else {
            self.show_results();
        }
    }

    pub(super) fn paint_search(&mut self) {
        self.paint_search_part(None);
    }

    /// Draws only the rows the highlight passes on its way.
    pub(super) fn paint_highlight(&mut self) {
        let k = self.scale(self.search.as_ref().map_or(0, |s| s.bar));
        let m = (MARGIN * k) as i32;
        let Some(s) = &self.search else { return };
        let (a, b) = (s.pick.from.min(s.pick.to), s.pick.from.max(s.pick.to) + PICTURE);
        let top = self.field_height();
        let part = Rect::new(m, m + ((top + a) * k) as i32 - 2, s.place.w, ((b - a) * k) as i32 + 4);
        self.paint_search_part(Some(part));
    }

    fn paint_search_part(&mut self, part: Option<Rect>) {
        let (plan, _) = self.plan();
        let k = self.on(self.search.as_ref().map_or(0, |s| s.bar));
        let m = (MARGIN * k) as i32;
        let top = self.field_height();
        let Some(s) = &mut self.search else { return };
        let r = Rect::new(m, m, s.place.w, (s.height.now() * k).round() as i32);
        let t = &self.script.theme;
        // The glass is made as far down as it is needed.
        if s.frost.h < r.h {
            let more = Rect::new(s.place.x, s.place.y + s.frost.h, s.place.w, r.h + (r.h & 1) - s.frost.h);
            s.frost.extend(self.bars[s.bar].wall.frost(
                more,
                (self.bars[s.bar].area.w, self.bars[s.bar].area.h),
                t.color("panel"),
                t.number("panel_light"),
                s.place.y,
                (SHEEN * k) as i32,
            ));
        }
        // Only as far down as this frame or the last one reached.
        let reach = (r.bottom() + m).min(s.surface.h);
        s.touched = Rect::new(0, 0, s.surface.w, reach.max(s.reach));
        s.reach = reach;
        if let Some(p) = part {
            s.touched = s.touched.cut(p);
        }
        // The highlight glides between the rows of one list. A new list begins with it in place.
        let aim = plan.get(self.field.pick.wrapping_sub(self.field.base)).map_or(0.0, |p| p.1);
        if s.turn == self.field.turn && s.pick.to > 0.0 {
            s.pick.go(aim, 130.0);
        } else {
            (s.pick, s.turn) = (Glide::still(aim), self.field.turn);
        }
        let mut c = s.surface.canvas();
        c.clip = s.touched;
        c.cast(r, t.number("panel_radius") * k, (16.0 * k) as i32, 17.0 * k, 0.6);
        glass::pane(&mut c, r, t.number("panel_radius") * k, &s.frost, r.x, r.y, k);
        c.clip = r.grow(-1).cut(s.touched);
        let px = |v: f32| (v * k).round() as i32;
        let kit = &mut self.kit;
        let (sign, hint) = match self.field.scope {
            Scope::All => ("search", "Search"),
            Scope::Clips => ("clipboard", "Clipboard"),
            Scope::Emoji => ("face-slightly-smiling", "Emoji"),
        };
        kit.icon(&mut c, sign, false, Rect::new(m + px(24.0), m, px(22.0), px(top)), t.color("dim"));

        // The field, with its selection and caret.
        let style = Style::new(23.0 * k, 400, false);
        let (x, room) = ((m + px(62.0)) as f32, s.place.w as f32 - 86.0 * k);
        let f = &self.field;
        let line = kit.fonts.line(if f.text.is_empty() { hint } else { &f.text }, style);
        let before = |kit: &mut Kit, i: usize| kit.fonts.line(&f.text[..i], style).width;
        let caret = before(kit, f.caret);
        // Long text scrolls so that the caret stays in view.
        let slide = (caret - room).max(0.0);
        let y = m as f32 + (top * k - line.height) / 2.0;
        let clip = c.clip;
        c.clip = clip.cut(Rect::new(x as i32 - 1, m, room as i32 + 3, px(top)));
        if f.anchor != f.caret {
            let (a, b) = (before(kit, f.anchor.min(f.caret)), before(kit, f.anchor.max(f.caret)));
            c.fill(
                Rect::new((x + a - slide) as i32, y as i32, (b - a) as i32, line.height as i32),
                4.0 * k,
                t.color("accent").fade(0.35),
            );
        }
        kit.fonts.draw(&mut c, &line, x - slide, y, t.color(if f.text.is_empty() { "faint" } else { "text" }));
        if s.blink {
            c.fill(
                Rect::new((x + caret - slide) as i32, y as i32 + px(2.0), px(2.0).max(1), line.height as i32 - px(4.0)),
                1.0,
                t.color("accent"),
            );
        }
        c.clip = clip;
        if !f.rows.is_empty() || f.scope != Scope::All {
            c.fill(Rect::new(m + px(20.0), m + px(top), s.place.w - px(40.0), px(1.0).max(1)), 0.0, t.color("edge"));
        }
        if let (Scope::Emoji, Some(e)) = (f.scope, &self.emoji) {
            let left = m as f32 + (s.place.w as f32 - CELL.0 * k * ACROSS as f32) / 2.0;
            let head = m as f32 + (top + 12.0) * k;
            for (n, one) in f.cells.iter().enumerate().skip(f.base * ACROSS).take(LINES * ACROSS) {
                let at = n - f.base * ACROSS;
                let r = Rect::new(
                    (left + (at % ACROSS) as f32 * CELL.0 * k) as i32,
                    (head + (at / ACROSS) as f32 * CELL.1 * k) as i32,
                    px(CELL.0),
                    px(CELL.1),
                );
                if r.bottom() > m + px(s.height.now()) || r.cut(c.clip).empty() {
                    continue;
                }
                if n == f.pick {
                    c.fill(r.grow(-px(2.0)), 14.0 * k, t.color("fill_strong"));
                }
                let l = kit.fonts.line(&e.all[*one].char, Style::new(27.0 * k, 400, false));
                kit.fonts.draw(
                    &mut c,
                    &l,
                    r.x as f32 + (r.w as f32 - l.width) / 2.0,
                    r.y as f32 + (r.h as f32 - l.height) / 2.0,
                    t.color("text"),
                );
            }
            // What it is called.
            let name = f.cells.get(f.pick).map_or("Nothing by that name".to_string(), |i| {
                let mut n = e.all[*i].name.chars();
                n.next().map_or(String::new(), |a| a.to_uppercase().chain(n).collect())
            });
            let l = kit.fonts.fit(&name, Style::new(12.5 * k, 500, false), s.place.w as f32 - 200.0 * k);
            let y = m as f32 + s.height.now() * k - 32.0 * k;
            kit.fonts.draw(&mut c, &l, (m + px(24.0)) as f32, y, t.color("dim"));
            if let Some(i) = f.cells.get(f.pick) {
                let g = kit.fonts.line(&e.all[*i].group, Style::new(12.5 * k, 400, false));
                kit.fonts.draw(&mut c, &g, (r.right() - px(24.0)) as f32 - g.width, y, t.color("faint"));
            }
            return;
        }
        if f.rows.is_empty() && f.scope == Scope::Clips {
            let l = kit.fonts.line(
                if f.text.is_empty() { "Nothing copied yet" } else { "Nothing like that was copied" },
                Style::new(13.0 * k, 500, false),
            );
            kit.fonts.draw(
                &mut c,
                &l,
                m as f32 + (s.place.w as f32 - l.width) / 2.0,
                m as f32 + (top + 24.0) * k,
                t.color("faint"),
            );
        }
        if let Some(row) = f.rows.get(f.pick) {
            c.fill(
                Rect::new(m + px(10.0), m + px(top + s.pick.now()), s.place.w - px(20.0), px(tall(row))),
                14.0 * k,
                t.color("selected"),
            );
        }
        for (i, (row, (title, y))) in f.rows.iter().skip(f.base).zip(&plan).enumerate() {
            let i = i + f.base;
            let y = m + px(top + y);
            if y > r.bottom() {
                break;
            }
            if let Some(title) = title {
                let l = kit.fonts.line(title, Style::new(11.5 * k, 600, false));
                kit.fonts.draw(&mut c, &l, (m + px(24.0)) as f32, y as f32 - 20.0 * k, t.color("faint"));
            }
            let area = Rect::new(m + px(10.0), y, s.place.w - px(20.0), px(tall(row)));
            if area.grow(px(26.0)).cut(c.clip).empty() {
                continue;
            }
            let side = px(32.0);
            let mut icon = Rect::new(area.x + px(12.0), area.y + (area.h - side) / 2, side, side);
            match &row.face {
                Face::App(n) => {
                    if let Some(img) = kit.art.get(&format!("app:{n}"), side, side) {
                        c.image(&img, icon.x + (side - img.w) / 2, icon.y + (side - img.h) / 2, 0.0);
                    }
                }
                Face::Picture(name) => {
                    let (w, h) = (px(crate::clips::SMALL.0 as f32), px(crate::clips::SMALL.1 as f32));
                    icon = Rect::new(area.x + px(12.0), area.y + (area.h - h) / 2, w, h);
                    c.fill(icon, 10.0 * k, t.color("fill"));
                    if let Some(img) = kit.art.get(name, w, h) {
                        c.image(&img, icon.x, icon.y, 10.0 * k);
                    }
                }
                Face::Glyph(name) => {
                    let tile = icon.grow(-px(1.0));
                    c.fill(tile, 9.0 * k, t.color("fill_strong"));
                    kit.icon(&mut c, name, false, tile.grow(-px(6.5)), t.color("text"));
                }
            }
            let right = area.right() - px(16.0);
            let from = icon.right() + px(12.0);
            // Of a window the place tells more than the end of its title.
            let place = if matches!(row.act, Act::Window(_)) {
                kit.fonts.line(&row.detail, Style::new(12.5 * k, 400, false)).width + 26.0 * k
            } else {
                0.0
            };
            let name = kit.fonts.fit(
                &row.title,
                Style::new(14.5 * k, 500, false),
                (right - from) as f32 - if row.detail.is_empty() { 28.0 * k } else { place },
            );
            kit.fonts.draw(
                &mut c,
                &name,
                from as f32,
                area.y as f32 + (area.h as f32 - name.height) / 2.0,
                t.color("text"),
            );
            let rest = right as f32 - from as f32 - name.width - 24.0 * k;
            if row.detail.is_empty() && i == f.pick {
                kit.icon(
                    &mut c,
                    "corner-down-left",
                    false,
                    Rect::new(right - px(15.0), area.y, px(15.0), area.h),
                    t.color("faint"),
                );
            } else if !row.detail.is_empty() && rest > 40.0 * k {
                let d = kit.fonts.fit_path(&row.detail, Style::new(12.5 * k, 400, false), rest);
                kit.fonts.draw(
                    &mut c,
                    &d,
                    right as f32 - d.width,
                    area.y as f32 + (area.h as f32 - d.height) / 2.0,
                    t.color("faint"),
                );
            }
        }
    }

    pub(super) fn present_search(&mut self, painted: bool) {
        let k = self.scale(self.search.as_ref().map_or(0, |s| s.bar));
        let m = (MARGIN * k) as i32;
        let oy = self.search.as_ref().map_or(0, |s| self.origin(s.bar).1);
        if let Some(s) = &mut self.search {
            let t = s.open.now();
            s.surface.alpha = (t * 255.0) as u8;
            s.surface.y = s.place.y - m + oy - ((1.0 - t) * 10.0 * k) as i32;
            let part = if painted { s.touched } else { Rect::new(0, 0, 1, 1) };
            s.surface.present(part);
        }
    }

    /// Runs a result. `reveal` shows where it is instead; `admin` starts it as administrator.
    pub(super) fn run_row(&mut self, i: usize, reveal: bool, admin: bool) {
        if self.field.scope == Scope::Emoji {
            let Some(char) = self.field.cells.get(i).and_then(|n| Some(self.emoji.as_ref()?.all[*n].char.clone()))
            else {
                return;
            };
            if let Some(e) = &mut self.emoji {
                e.used(&char);
            }
            self.close_search();
            return match reveal {
                true => drop(act::copy(&char)),
                false => act::write_into(self.before, char),
            };
        }
        let Some(row) = self.field.rows.get(i) else { return };
        match &row.act {
            Act::App(n) => {
                let n = *n;
                let id = self.catalog.apps[n].id.clone();
                let program = self.catalog.program(n).to_string();
                if reveal && !admin && !program.is_empty() {
                    helper::open(&format!("reveal:{program}"));
                } else if !admin && self.reach(n) {
                    self.catalog.used(&id);
                } else {
                    let target = if admin && !program.is_empty() { program } else { Catalog::target(&id) };
                    helper::open(&if admin { format!("admin:{target}") } else { target });
                    self.catalog.used(&id);
                }
            }
            Act::Web(address) => helper::open(address),
            Act::Open(path) if admin => helper::open(&format!("admin:{path}")),
            Act::Open(path) if reveal && path.get(1..3) == Some(":\\") => helper::open(&format!("reveal:{path}")),
            Act::Open(path) => helper::open(path),
            Act::Command(n) if self.commands[*n].sure && !row.title.starts_with(AGAIN) => {
                let title = format!("{AGAIN}{}", row.title);
                self.field.rows[i].title = title;
                self.field.pick = i;
                self.paint_search();
                return self.present_search(true);
            }
            Act::Command(n) => {
                let (f, turn) = (self.commands[*n].run.clone(), self.field.turn);
                self.call(NOWHERE, &f, 0.0);
                if self.field.turn != turn {
                    // It has turned the search into another one, as for the clipboard.
                    return;
                }
            }
            Act::Say(n, words) => {
                let Some(f) = self.commands.get(*n).map(|c| c.run.clone()) else { return };
                let words = words.clone();
                self.close_search();
                self.run_lua("commands.lua", &f, words);
                return self.refresh(&hub::assumed());
            }
            Act::Play(n, app) => {
                let (f, name) = (self.commands[*n].run.clone(), self.catalog.apps[*app].name.clone());
                self.close_search();
                self.run_lua("commands.lua", &f, name);
                return self.refresh(&hub::assumed());
            }
            Act::Key(n) => {
                let n = *n;
                if self.keys.list.get(n).is_some_and(|s| s.chord.contains("mouse")) {
                    // It needs the button that is held. The list only says that it exists.
                    return;
                }
                self.close_search();
                return self.chord(n);
            }
            Act::Window(k) => {
                let k = *k;
                self.close_search();
                if let Some(w) = &mut self.wm {
                    w.take(k, true);
                }
                return;
            }
            Act::Volume(v) => {
                if *v > 0.0 && hub::peek("audio", "muted") == Some(true.into()) {
                    crate::audio::toggle_mute(true);
                }
                crate::audio::set_volume(*v);
            }
            Act::Timer(n, what) => {
                crate::timers::set(*n, what);
                crate::notices::hint(&row.title, &row.detail);
            }
            Act::NoTimer(due, what) => crate::timers::stop(*due, what),
            Act::Quit(n, how) => {
                if *how == quit::FORCE && !row.title.starts_with(AGAIN) {
                    // What is not saved is lost.
                    self.field.rows[i].title = format!("{AGAIN}{}", row.title);
                    self.field.pick = i;
                    self.paint_search();
                    return self.present_search(true);
                }
                let (n, how) = (*n, *how);
                self.close_search();
                return self.quit(n, how);
            }
            Act::Output(o) => crate::audio::switch_to(o.clone()),
            Act::Copy(text) => drop(act::copy(text)),
            Act::Clip(id) => {
                let (id, window) = (*id, self.before);
                // With Ctrl it only goes back to the clipboard.
                act::paste_into(if reveal { 0 } else { window }, id);
            }
        }
        self.close_search();
    }

    pub(super) fn typed(&mut self, c: char) {
        if c.is_control() || self.search.as_ref().is_none_or(|s| s.closing) {
            return;
        }
        self.replace(&c.to_string());
    }

    pub(super) fn replace(&mut self, with: &str) {
        let f = &mut self.field;
        let (a, b) = (f.caret.min(f.anchor), f.caret.max(f.anchor));
        f.text.replace_range(a..b, with);
        f.caret = a + with.len();
        f.anchor = f.caret;
        self.query();
        self.show_results();
    }

    pub(super) fn key(&mut self, vk: u16) {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        if VIRTUAL_KEY(vk) == VK_ESCAPE {
            self.close_panel();
            return self.close_search();
        }
        if self.search.as_ref().is_none_or(|s| s.closing) {
            return;
        }
        let f = &mut self.field;
        let back = |f: &Field| match ctrl {
            true => f.text[..f.caret].trim_end().rfind(' ').map_or(0, |i| i + 1),
            false => f.text[..f.caret].char_indices().last().map_or(0, |(i, _)| i),
        };
        let ahead = |f: &Field| match ctrl {
            true => f.text[f.caret..]
                .trim_start()
                .find(' ')
                .map_or(f.text.len(), |i| f.text.len() - f.text[f.caret..].trim_start().len() + i),
            false => f.text[f.caret..].chars().next().map_or(f.caret, |c| f.caret + c.len_utf8()),
        };
        let selected = f.caret != f.anchor;
        let last = if f.scope == Scope::Emoji { f.cells.len() } else { f.rows.len() }.saturating_sub(1);
        let pick = f.pick;
        match VIRTUAL_KEY(vk) {
            VK_DOWN if f.scope == Scope::Emoji => f.pick = (f.pick + ACROSS).min(last),
            VK_UP if f.scope == Scope::Emoji => f.pick = f.pick.checked_sub(ACROSS).unwrap_or(f.pick),
            VK_RIGHT if f.scope == Scope::Emoji => f.pick = (f.pick + 1).min(last),
            VK_LEFT if f.scope == Scope::Emoji => f.pick = f.pick.saturating_sub(1),
            VK_NEXT => f.pick = (f.pick + if f.scope == Scope::Emoji { ACROSS * LINES } else { 8 }).min(last),
            VK_PRIOR => f.pick = f.pick.saturating_sub(if f.scope == Scope::Emoji { ACROSS * LINES } else { 8 }),
            VK_DELETE if f.scope == Scope::Clips && f.caret == f.text.len() && !selected => {
                if let Some(Act::Clip(id)) = f.rows.get(f.pick).map(|r| &r.act) {
                    crate::clips::forget(Some(*id));
                    self.query();
                    self.field.pick = pick.min(self.field.rows.len().saturating_sub(1));
                    self.follow_pick();
                    return self.show_results();
                }
            }
            // Nothing left to delete: back to searching everything.
            VK_BACK if f.text.is_empty() && f.scope != Scope::All => return self.enter_scope(Scope::All),
            VK_DOWN => f.pick = if f.pick >= last { 0 } else { f.pick + 1 },
            VK_UP => f.pick = if f.pick == 0 { last } else { f.pick - 1 },
            VK_RETURN => return self.run_row(self.field.pick, ctrl, ctrl && shift),
            VK_BACK | VK_DELETE => {
                if !selected {
                    f.anchor = if VIRTUAL_KEY(vk) == VK_BACK { back(f) } else { ahead(f) };
                }
                return self.replace("");
            }
            VK_LEFT => f.caret = back(f),
            VK_RIGHT => f.caret = ahead(f),
            VK_HOME => f.caret = 0,
            VK_END => f.caret = f.text.len(),
            VK_A if ctrl => (f.anchor, f.caret) = (0, f.text.len()),
            VK_C | VK_X | VK_INSERT if ctrl && selected => {
                act::copy(&f.text[f.caret.min(f.anchor)..f.caret.max(f.anchor)]);
                if VIRTUAL_KEY(vk) == VK_X {
                    return self.replace("");
                }
            }
            // The shell's own shortcuts for copying and pasting send Insert.
            VK_V | VK_INSERT if ctrl && VIRTUAL_KEY(vk) == VK_V || shift && VIRTUAL_KEY(vk) == VK_INSERT => {
                if let Some(t) = act::paste() {
                    // Several lines become one: an agent is to get all of an error, not its first line.
                    let line = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    return self.replace(&line.chars().filter(|c| !c.is_control()).take(12_000).collect::<String>());
                }
            }
            _ => return,
        }
        if matches!(VIRTUAL_KEY(vk), VK_LEFT | VK_RIGHT | VK_HOME | VK_END) && !shift {
            f.anchor = f.caret;
        }
        let base = self.field.base;
        self.follow_pick();
        if self.field.base != base {
            self.field.turn += 1;
            return self.show_results();
        }
        if let Some(s) = &mut self.search {
            s.blink = true;
        }
        self.paint_search();
        self.present_search(true);
    }

    /// The search result under a point in the search window.
    pub(super) fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let k = self.scale(self.search.as_ref().map_or(0, |s| s.bar));
        let m = (MARGIN * k) as i32;
        let (lx, ly) = ((x - m) as f32 / k, (y - m) as f32 / k - self.field_height());
        if !(10.0..=670.0).contains(&lx) {
            return None;
        }
        if self.field.scope == Scope::Emoji {
            let (col, line) = ((lx - (680.0 - CELL.0 * ACROSS as f32) / 2.0) / CELL.0, (ly - 12.0) / CELL.1);
            if col < 0.0 || line < 0.0 || col >= ACROSS as f32 || line >= LINES as f32 {
                return None;
            }
            return Some((line as usize + self.field.base) * ACROSS + col as usize)
                .filter(|n| *n < self.field.cells.len());
        }
        let rows = self.field.rows.iter().skip(self.field.base);
        self.plan()
            .0
            .iter()
            .zip(rows)
            .position(|((_, top), r)| ly >= *top && ly < top + tall(r) + 2.0)
            .map(|n| n + self.field.base)
    }
}
