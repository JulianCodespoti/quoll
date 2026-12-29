//! Live dress changes keep the same windows, widget instances, open panel and pointer capture.
use super::*;
use crate::script::appearance;

impl App {
    pub(super) fn panel_top(&self, bar: usize, height: i32) -> i32 {
        let b = &self.bars[bar];
        if self.script.theme.bottom { (b.area.h - b.surface.h - height).max(0) } else { b.surface.h }
    }

    pub(super) fn toggle_editor(&mut self, page: String) {
        if self.panel.as_ref().is_some_and(|p| !p.closing && self.slots[p.slot].group == EDITOR) {
            return self.close_panel();
        }
        let preview = self.mode == Mode::Memory || crate::script::home().is_none();
        let widget = match self.script.customise(preview) {
            Ok(w) => w,
            Err(e) => return eprintln!("{e}"),
        };
        let bar = self.here();
        // Reuse the panel HWND, not a sweep from Control Centre across the entire monitor.
        if let Some(p) = &mut self.panel {
            p.closing = true;
        }
        self.slots.retain(|s| s.group != EDITOR);
        let slot = self.slots.len();
        self.slots.push(Slot::new(widget, bar, EDITOR));
        self.open_panel(slot, bar, page.into(), None);
    }

    pub(super) fn discard_editor(&mut self) {
        if self.panel.as_ref().is_some_and(|p| self.slots[p.slot].group == EDITOR) {
            return;
        }
        if self.script.appearance.editor.take().is_some() {
            self.slots.retain(|s| s.group != EDITOR);
            self.hover = None;
            self.pressed = None;
        }
    }

    pub(super) fn editor_request(&mut self) -> bool {
        let Some(model) = self.script.appearance.editor.as_ref() else { return false };
        let Ok(Some(raw)) = model.get::<Option<String>>("request") else { return false };
        let _ = model.set("request", mlua::Value::Nil);
        if raw == self.script.appearance.raw {
            return true;
        }
        if let Err(e) = self.apply(raw, false) {
            self.problem(e);
        } else if self.drag.is_none() {
            self.save_editor();
            self.reloaded = self.mode == Mode::Away;
        }
        true
    }

    /// Dragging is purely in memory. Persist the final value once on release.
    pub(super) fn save_editor(&mut self) {
        let a = &mut self.script.appearance;
        if self.mode == Mode::Memory || a.editor.is_none() || a.raw == a.saved || crate::script::home().is_none() {
            return;
        }
        match appearance::save(&a.saved, &a.raw) {
            Ok(()) => a.saved.clone_from(&a.raw),
            Err(e) => self.problem(e),
        }
    }

    fn problem(&mut self, e: String) {
        eprintln!("{e}");
        self.script.appearance.error = Some(e);
        if self.script.appearance.editor.is_some() {
            self.fill_panel();
        }
    }

    pub(super) fn reload_style(&mut self, file_only: bool) {
        let raw = match appearance::read() {
            Ok(raw) => raw,
            Err(e) => return self.problem(e),
        };
        let a = &self.script.appearance;
        // Our own atomic save, including a delayed notification during the next drag.
        if file_only && raw == a.saved && a.error.is_none() {
            return;
        }
        match self.apply(raw, true) {
            Ok(()) => self.reloaded = self.mode == Mode::Away,
            Err(e) => self.problem(e),
        }
    }

    fn apply(&mut self, raw: String, external: bool) -> Result<(), String> {
        let before = &self.script.theme;
        let frost =
            (before.color("panel"), before.number("panel_light"), before.number("blur"), before.number("panel_radius"));
        let strip = before.strip(false);
        let (layout, set) = self.script.change(raw, &self.layout)?;
        if external {
            let a = &mut self.script.appearance;
            a.saved.clone_from(&a.raw);
            if let Some(t) = &a.editor {
                let _ = t.set("original", a.raw.as_str());
            }
        }
        let theme = &self.script.theme;
        let refrost = frost
            != (theme.color("panel"), theme.number("panel_light"), theme.number("blur"), theme.number("panel_radius"));
        let shifted = strip != theme.strip(false);
        self.kit.fonts.select(&theme.font, theme.number("font_scale"));
        glide::set_duration(theme.number("motion"));
        let tall = theme.number("bar_height") + 2.0 * theme.number("bar_margin");
        let mut resize = shifted;
        for b in &mut self.bars {
            let height = (tall * b.scale).round() as i32;
            resize |= height != b.surface.h;
            b.surface.resize(b.area.w, height);
            b.surface.y = if self.mode == Mode::Away { AWAY } else { b.area.y }
                + if theme.bottom { b.area.h - height } else { 0 };
            b.wall.soften(theme.number("blur") as usize);
        }
        self.dock.inset(theme.strip(self.bars_off).1);
        if resize && self.mode == Mode::Live {
            self.reserve();
        }
        let set = self.fit(set);
        if let Some(w) = &mut self.wm {
            w.configure(set);
        }
        let rebuild = self.layout != layout;
        self.layout = layout;
        self.redraw_style(rebuild, refrost);
        Ok(())
    }

    pub(super) fn redraw_style(&mut self, rebuild: bool, refrost: bool) {
        if rebuild {
            self.build();
        } else {
            for i in 0..self.slots.len() {
                self.evaluate(i);
            }
            self.arrange(false);
        }
        self.changed = false;
        for s in &mut self.slots {
            s.live.settle();
        }
        for b in &mut self.bars {
            b.dirty = whole();
        }
        if let Some((slot, bar, about, above)) =
            self.panel.as_ref().filter(|p| !p.closing).map(|p| (p.slot, p.bar, p.about.clone(), p.above))
        {
            if let Some((scene, place)) = self.panel_scene(slot, bar, &about, above) {
                let moved = self.panel.as_ref().unwrap().stand != place;
                let frost = (moved || refrost).then(|| self.frost_panel(bar, place, place.y));
                let (left, k) = (self.origin(bar).0, self.scale(bar));
                let p = self.panel.as_mut().unwrap();
                if let Some(frost) = frost {
                    p.stand(place, frost, left, k);
                }
                p.from = place;
                p.place = place;
                p.way = Glide::still(1.0);
                // Only the thumb and value need painting while a slider moves.
                let dragging = self.drag.is_some() && self.slots[slot].group == EDITOR && !moved && !refrost;
                p.stale |= !dragging;
                p.live.show(scene, dragging, None, k);
            } else {
                self.close_panel();
            }
        }
        if let Some(s) = &mut self.search {
            s.frost = Frost::empty(s.place.w);
            self.paint_search();
            self.present_search(true);
        }
        self.make_way();
        if let Some(p) = &self.news.card {
            let frost = self.frost_panel(p.bar, p.stand, p.place.y);
            let p = self.news.card.as_mut().unwrap();
            p.frost = frost;
            p.stale = true;
            p.live.settle();
        }
        self.paint_tabs();
        self.refresh_switcher();
        self.settle();
    }
}
