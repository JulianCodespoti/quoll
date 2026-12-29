//! Movement. A widget says how things should look now; `Live` finds every part again by its key and takes
//! it there: places, colours and values glide, what is new fades in, what is gone fades out. It also
//! knows which pixels changed, so that nothing else is drawn.

use crate::gfx::{Canvas, Color, Rect};
use crate::glide::{Glide, calm, duration};
use crate::text::Style;
use crate::ui::{Draw, Item, Kit, Scene};
use std::collections::HashMap;
use std::time::Instant;

/// How one item looks at one moment.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Look {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    alpha: f32,
    value: f32,
    one: Color,
    two: Color,
}

impl Look {
    fn of(i: &Item) -> Look {
        let (value, one, two) = match &i.draw {
            Draw::Fill { from, to, .. } => (0.0, *from, *to),
            Draw::Text { color, .. } | Draw::Icon { color, .. } => (0.0, *color, *color),
            Draw::Ring { value, tint, .. } => (*value, *tint, *tint),
            Draw::Slider { value, tint, track, .. } => (*value, *tint, *track),
            Draw::Graph { tint, .. } => (0.0, *tint, *tint),
            Draw::Image { alpha, .. } => (*alpha, Color::default(), Color::default()),
        };
        let r = i.rect;
        Look {
            left: r.x as f32,
            top: r.y as f32,
            right: r.right() as f32,
            bottom: r.bottom() as f32,
            alpha: 1.0,
            value,
            one,
            two,
        }
    }

    fn mix(&self, to: &Look, t: f32) -> Look {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Look {
            left: m(self.left, to.left),
            top: m(self.top, to.top),
            right: m(self.right, to.right),
            bottom: m(self.bottom, to.bottom),
            alpha: m(self.alpha, to.alpha),
            value: m(self.value, to.value),
            one: if self.one == to.one { to.one } else { self.one.mix(to.one, t) },
            two: if self.two == to.two { to.two } else { self.two.mix(to.two, t) },
        }
    }

    fn shift(mut self, x: f32, y: f32) -> Look {
        self.left += x;
        self.right += x;
        self.top += y;
        self.bottom += y;
        self
    }

    fn rect(&self) -> Rect {
        let (x, y) = (self.left.round() as i32, self.top.round() as i32);
        Rect::new(x, y, self.right.round() as i32 - x, self.bottom.round() as i32 - y)
    }

    /// Every pixel it may touch. Letters reach a little outside their box.
    fn reach(&self) -> Rect {
        self.rect().grow(3)
    }
}

/// The way of one item from how it was to how it should be.
#[derive(Clone, Copy)]
struct Way {
    from: Look,
    to: Look,
    start: Instant,
    wait: f32,
    time: f32,
    drawn: Option<Look>,
}

impl Way {
    fn rest(to: Look, now: Instant) -> Way {
        Way { from: to, to, start: now, wait: 0.0, time: 0.0, drawn: None }
    }

    fn at(&self, now: Instant) -> Look {
        let ms = now.saturating_duration_since(self.start).as_secs_f32() * 1000.0 - self.wait;
        if calm() || ms >= self.time {
            return self.to;
        }
        if ms <= 0.0 {
            return self.from;
        }
        let left = 1.0 - ms / self.time;
        self.from.mix(&self.to, 1.0 - left * left * left * left)
    }

    fn moving(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start).as_secs_f32() * 1000.0 < self.wait + self.time
    }
}

/// The light on something under the pointer, and how far it is pushed in.
struct Glow {
    key: u64,
    hit: usize,
    on: Glide,
    down: Glide,
    drawn: (Rect, f32),
}

#[derive(Default)]
pub struct Live {
    pub scene: Scene,
    ways: Vec<Way>,
    ghosts: Vec<(Item, Way)>,
    glows: Vec<Glow>,
    /// The one the keys have chosen has an outline too: its key, colour and thickness.
    chosen: Option<(u64, Color, i32)>,
    /// The slider in the user's hand, and exactly where it is held.
    held: Option<(u64, f32)>,
    /// The part in the user's hand. It is where the hand is, without a glide.
    carried: Option<u64>,
    /// Pixels of things that are no longer there.
    lost: Rect,
    /// Something may have changed since the last step.
    awake: bool,
    /// On the bars, where a gauge is a few pixels wide and changes all day long, gauges do not glide.
    quiet: bool,
}

/// Whether two items show the same thing, whatever its place, colour or value.
fn alike(a: &Draw, b: &Draw) -> bool {
    match (a, b) {
        (Draw::Text { text: a, style: x, .. }, Draw::Text { text: b, style: y, .. }) => a == b && x == y,
        (Draw::Icon { name: a, solid: x, .. }, Draw::Icon { name: b, solid: y, .. }) => a == b && x == y,
        (Draw::Image { key: a, .. }, Draw::Image { key: b, .. }) => a == b,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Numbers that count: a new value takes the place of the old one at once.
fn counts(a: &Draw, b: &Draw) -> bool {
    matches!(
        (a, b),
        (Draw::Text { style: Style { tabular: true, .. }, .. }, Draw::Text { style: Style { tabular: true, .. }, .. })
    )
}

impl Live {
    /// For the bars.
    pub fn quiet() -> Live {
        Live { quiet: true, ..Default::default() }
    }

    /// Goes over to a new scene. `lively` is false when nobody has seen the old one. `side` says from which
    /// side new things come, when the scene does not say so by its depth; `k` is the display's scale.
    pub fn show(&mut self, new: Scene, lively: bool, side: Option<f32>, k: f32) {
        let now = Instant::now();
        self.awake = true;
        let old = std::mem::replace(&mut self.scene, new);
        let ways = std::mem::take(&mut self.ways);
        if let Some((key, v)) = self.held {
            // What the hand holds is where the hand is, not at the nearest whole percent.
            let held = self.scene.hits.iter().find(|h| h.key == key).map(|h| h.items.start);
            if let Some(Item { draw: Draw::Slider { value, .. }, .. }) = held.and_then(|i| self.scene.items.get_mut(i))
            {
                *value = v;
            }
        }
        if !lively || calm() {
            // An instant replacement (e.g. a preset) ends the old press, too. Don't keep
            // drawing its release for 280 ms or make the next input wait on the compositor.
            for g in &mut self.glows {
                g.on = Glide::still(g.on.to);
                g.down = Glide::still(g.down.to);
            }
            self.lost = Rect::new(0, 0, old.w.max(self.scene.w), old.h.max(self.scene.h));
            self.ghosts.clear();
            self.ways = self.scene.items.iter().map(|i| Way::rest(Look::of(i), now)).collect();
            return self.find_glows();
        }
        let turn = side.unwrap_or_else(|| (self.scene.depth - old.depth).clamp(-1.0, 1.0)) * 20.0 * k;
        let mut known: HashMap<u64, usize> = old.items.iter().enumerate().map(|(n, i)| (i.key, n)).collect();
        let mut out = Vec::with_capacity(self.scene.items.len());
        let carried = self
            .carried
            .and_then(|key| self.scene.hits.iter().find(|h| h.key == key))
            .map_or(0..0, |h| h.items.clone());
        for (n, i) in self.scene.items.iter().enumerate() {
            let in_hand = carried.contains(&n);
            let to = Look::of(i);
            let before = known
                .get(&i.key)
                .copied()
                .filter(|n| alike(&old.items[*n].draw, &i.draw) || counts(&old.items[*n].draw, &i.draw));
            let Some(n) = before else {
                // New: from the side on another page, from just below in a list, in place when only its text is new.
                let swapped = known.contains_key(&i.key);
                let from = Look { alpha: 0.0, ..to.shift(turn, if turn == 0.0 && !swapped { 5.0 * k } else { 0.0 }) };
                out.push(Way {
                    from,
                    to,
                    start: now,
                    wait: if turn == 0.0 { 0.0 } else { duration(40.0) },
                    time: duration(240.0),
                    drawn: None,
                });
                continue;
            };
            known.remove(&i.key);
            let (was, w) = (&old.items[n], ways[n]);
            let count = !alike(&was.draw, &i.draw);
            let curve = match (&was.draw, &i.draw) {
                (Draw::Graph { values: a, .. }, Draw::Graph { values: b, .. }) => a != b,
                _ => false,
            };
            if w.to == to && !count && !curve {
                out.push(w);
                continue;
            }
            if count {
                self.lost = self.lost.join(w.drawn.map_or(Rect::default(), |d| d.reach()));
            }
            let mut from = w.at(now);
            if count {
                (from.left, from.right) = (to.left, to.right);
            }
            if curve {
                from.value = 1.0;
            }
            let small = self.quiet && matches!(i.draw, Draw::Ring { .. });
            let time = match i.draw {
                _ if small || in_hand => 0.0,
                Draw::Ring { .. } | Draw::Graph { .. } => 420.0,
                // What moves together takes the same time.
                Draw::Slider { .. } if from.top == to.top && from.right == to.right => 170.0,
                _ => 240.0,
            };
            out.push(Way {
                from: if small { to } else { from },
                to,
                start: now,
                wait: 0.0,
                time: duration(time),
                drawn: if count || curve { None } else { w.drawn },
            });
        }
        for (n, i) in old.items.into_iter().enumerate() {
            if known.get(&i.key) == Some(&n) {
                let from = ways[n].at(now);
                let to = Look { alpha: 0.0, ..from.shift(-turn * 0.6, 0.0) };
                self.ghosts
                    .push((i, Way { from, to, start: now, wait: 0.0, time: duration(130.0), drawn: ways[n].drawn }));
            }
        }
        // Someone who clicks very fast must not fill the memory with what fades.
        if self.ghosts.len() > 240 {
            for (_, w) in self.ghosts.drain(..self.ghosts.len() - 240) {
                self.lost = self.lost.join(w.drawn.map_or(Rect::default(), |d| d.reach()));
            }
        }
        self.ways = out;
        self.find_glows();
    }

    /// Lights stay with the thing they are on when it moves.
    fn find_glows(&mut self) {
        let (hits, lost) = (&self.scene.hits, &mut self.lost);
        self.glows.retain_mut(|g| match hits.iter().position(|h| h.key == g.key) {
            Some(n) => {
                g.hit = n;
                true
            }
            None => {
                *lost = lost.join(g.drawn.0);
                false
            }
        });
    }

    fn glow(&mut self, hit: usize) -> &mut Glow {
        let key = self.scene.hits[hit].key;
        let n = self.glows.iter().position(|g| g.key == key).unwrap_or_else(|| {
            self.glows.push(Glow {
                key,
                hit,
                on: Glide::still(0.0),
                down: Glide::still(0.0),
                drawn: Default::default(),
            });
            self.glows.len() - 1
        });
        &mut self.glows[n]
    }

    /// The pointer is over this part, or over none.
    pub fn hover(&mut self, hit: Option<usize>) {
        self.awake = true;
        let key = hit.and_then(|h| self.scene.hits.get(h)).map(|h| h.key);
        self.chosen = self.chosen.filter(|c| Some(c.0) == key || key.is_none());
        for g in self.glows.iter_mut().filter(|g| Some(g.key) != key) {
            g.on.go(0.0, 220.0);
        }
        if let (Some(h), Some(_)) = (hit, key) {
            self.glow(h).on.go(1.0, 90.0);
        }
    }

    /// The keys have come to this part.
    pub fn choose(&mut self, hit: usize, color: Color, line: i32) {
        let Some(key) = self.scene.hits.get(hit).map(|h| h.key) else { return };
        self.hover(Some(hit));
        self.chosen = Some((key, color, line));
    }

    /// The button is down on this part, or has been let go.
    pub fn press(&mut self, hit: Option<usize>) {
        self.awake = true;
        self.glows.iter_mut().for_each(|g| g.down.go(0.0, 280.0));
        if let Some(h) = hit.filter(|h| *h < self.scene.hits.len()) {
            self.glow(h).down.go(1.0, 80.0);
        }
    }

    /// Holds a slider at `v`, from 0 to 1. What lies between it and the hand when it is grabbed is made up
    /// for quickly; from then on it does not leave the hand.
    pub fn hold(&mut self, hit: usize, v: f32) {
        let Some((key, n)) = self.scene.hits.get(hit).map(|h| (h.key, h.items.start)) else { return };
        let (Some(Item { draw: Draw::Slider { value, .. }, .. }), Some(w)) =
            (self.scene.items.get_mut(n), self.ways.get_mut(n))
        else {
            return;
        };
        *value = v;
        let now = Instant::now();
        if self.held.is_some_and(|h| h.0 == key) {
            w.from.value += v - w.to.value;
        } else {
            (w.from, w.start, w.wait, w.time) = (w.at(now), now, 0.0, duration(130.0));
        }
        w.to.value = v;
        self.held = Some((key, v));
        self.awake = true;
    }

    pub fn let_go(&mut self) {
        (self.held, self.carried) = (None, None);
    }

    /// This part follows the hand from now on.
    pub fn carry(&mut self, key: u64) {
        self.carried = Some(key);
    }

    /// Where a slider is on its way to.
    pub fn level(&self, hit: usize) -> Option<f32> {
        match self.scene.items.get(self.scene.hits.get(hit)?.items.start)?.draw {
            Draw::Slider { value, .. } => Some(value),
            _ => None,
        }
    }

    /// What the first slider shows at this moment.
    pub fn first_level(&self) -> Option<f32> {
        let n = self.scene.items.iter().position(|i| matches!(i.draw, Draw::Slider { .. }))?;
        self.ways[n].drawn.map(|l| l.value)
    }

    /// The end of every movement, now. For pictures.
    pub fn settle(&mut self) {
        let now = Instant::now();
        self.ghosts.clear();
        self.ways.iter_mut().for_each(|w| *w = Way::rest(w.to, now));
        self.lost = Rect::new(0, 0, self.scene.w, self.scene.h);
        self.awake = true;
    }

    /// Moves everything on to this moment. Returns the pixels to draw again, and whether more is to come.
    pub fn step(&mut self) -> (Rect, bool) {
        let mut dirty = std::mem::take(&mut self.lost);
        if !self.awake {
            return (dirty, false);
        }
        let now = Instant::now();
        let mut moving = false;
        // What is pushed in shrinks towards its middle, by at most a few pixels.
        let pushed: Vec<(std::ops::Range<usize>, f32, f32, f32)> = self
            .glows
            .iter()
            .filter(|g| g.down.now() > 0.0)
            .map(|g| {
                let h = &self.scene.hits[g.hit];
                let (w, tall) = (h.rect.w as f32, h.rect.h as f32);
                let by = 1.0 - g.down.now() * (6.0 / w.max(tall)).clamp(0.02, 0.09);
                (h.items.clone(), h.rect.x as f32 + w / 2.0, h.rect.y as f32 + tall / 2.0, by)
            })
            .collect();
        for (n, w) in self.ways.iter_mut().enumerate() {
            let mut look = w.at(now);
            for (_, cx, cy, by) in pushed.iter().filter(|p| p.0.contains(&n)) {
                let (x, y) = (|v: f32| cx + (v - cx) * by, |v: f32| cy + (v - cy) * by);
                (look.left, look.right, look.top, look.bottom) =
                    (x(look.left), x(look.right), y(look.top), y(look.bottom));
            }
            moving |= w.moving(now);
            if w.drawn != Some(look) {
                dirty = dirty.join(look.reach()).join(w.drawn.map_or(Rect::default(), |d| d.reach()));
                w.drawn = Some(look);
            }
        }
        self.ghosts.retain_mut(|(_, w)| {
            let look = w.at(now);
            dirty = dirty.join(look.reach()).join(w.drawn.map_or(Rect::default(), |d| d.reach()));
            w.drawn = Some(look);
            w.moving(now)
        });
        moving |= !self.ghosts.is_empty();
        let hits = &self.scene.hits;
        self.glows.retain_mut(|g| {
            let light = g.on.now() + g.down.now() * 0.9;
            let at = (hits[g.hit].rect, light);
            if g.drawn != at {
                dirty = dirty.join(at.0).join(g.drawn.0);
                g.drawn = at;
            }
            let busy = g.on.moving() || g.down.moving();
            moving |= busy;
            busy || light > 0.0
        });
        self.awake = moving;
        (dirty, moving)
    }

    /// Draws what the last step found, inside the canvas's clip.
    pub fn paint(&self, kit: &mut Kit, c: &mut Canvas, ox: i32, oy: i32) {
        for (i, w) in self.ghosts.iter().map(|(i, w)| (i, w)).chain(self.scene.items.iter().zip(&self.ways)) {
            let Some(l) = w.drawn.filter(|l| l.alpha > 0.0 && !l.reach().shift(ox, oy).cut(c.clip).empty()) else {
                continue;
            };
            let r = l.rect().shift(ox, oy);
            // Text, icons and pictures keep their size and stay in the middle of their box.
            let (cx, cy) = (ox as f32 + (l.left + l.right) / 2.0, oy as f32 + (l.top + l.bottom) / 2.0);
            let one = l.one.fade(l.alpha);
            match &i.draw {
                Draw::Fill { radius, .. } if l.one == l.two => c.fill(r, *radius, one),
                Draw::Fill { radius, .. } => c.fill_across(r, *radius, one, l.two.fade(l.alpha)),
                Draw::Text { text, style, .. } => {
                    let line = kit.fonts.fit(text, *style, i.rect.w as f32);
                    kit.fonts.draw(c, &line, ox as f32 + l.left, cy - line.height / 2.0, one);
                }
                Draw::Icon { name, solid, .. } => {
                    let side = i.rect.w.min(i.rect.h);
                    kit.icon(
                        c,
                        name,
                        *solid,
                        Rect::new(
                            (cx - i.rect.w as f32 / 2.0).round() as i32,
                            (cy - i.rect.h as f32 / 2.0).round() as i32,
                            i.rect.w.max(side),
                            i.rect.h.max(side),
                        ),
                        one,
                    );
                }
                Draw::Ring { line, .. } => c.ring(r, *line, l.value, one.fade(0.2), one),
                Draw::Slider { line: Some(line), .. } => {
                    let h = line.round().max(1.0) as i32;
                    let d = (r.h * 3 / 4).min(r.w).max(1);
                    let track = Rect::new(r.x, r.y + (r.h - h) / 2, r.w, h);
                    c.fill(track, *line, l.two.fade(l.alpha));
                    c.level(track, *line, l.value, one);
                    let x = r.x + ((r.w - d) as f32 * l.value.clamp(0., 1.)).round() as i32;
                    let knob = Rect::new(x, r.y + (r.h - d) / 2, d, d);
                    c.shadow(knob.shift(0, 1), d as f32 * 0.12, 0.38 * l.alpha);
                    c.fill(knob, d as f32 / 2., Color::rgb(255, 255, 255).fade(l.alpha));
                }
                Draw::Slider { radius, .. } => {
                    c.fill(r, *radius, l.two.fade(l.alpha));
                    c.level(r, *radius, l.value, one);
                }
                Draw::Graph { values, line, .. } => c.graph(r, values, l.value, *line, one),
                Draw::Image { key, radius, .. } => {
                    if let Some(img) = kit.art.get(key, i.rect.w, i.rect.h) {
                        c.image_faded(
                            &img,
                            (cx - img.w as f32 / 2.0).round() as i32,
                            (cy - img.h as f32 / 2.0).round() as i32,
                            *radius,
                            l.alpha * l.value,
                        );
                    }
                }
            }
        }
        for g in self.glows.iter().filter(|g| g.drawn.1 > 0.0) {
            if let Some((color, radius)) = self.scene.hits[g.hit].hover {
                // It shrinks with what it lies on.
                let r = g.drawn.0;
                let by = (g.down.now() * (6.0 / r.w.max(r.h).max(1) as f32).clamp(0.02, 0.09) / 2.0 * r.w as f32)
                    .round() as i32;
                let tall = (by * r.h / r.w.max(1)).max(0);
                let a = (color.a as f32 * g.drawn.1).min(255.0) as u8;
                c.fill(
                    Rect::new(r.x + by, r.y + tall, r.w - 2 * by, r.h - 2 * tall).shift(ox, oy),
                    radius,
                    Color { a, ..color },
                );
            }
            if let Some((_, color, line)) = self.chosen.filter(|c| c.0 == g.key) {
                let h = &self.scene.hits[g.hit];
                let color = color.fade(g.drawn.1.min(1.0));
                c.outline(g.drawn.0.shift(ox, oy), h.hover.map_or(h.rect.h as f32 / 4.0, |h| h.1), line, color, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Hit;

    fn bar(key: u64, x: i32, color: u8) -> Item {
        Item {
            key,
            rect: Rect::new(x, 10, 40, 20),
            draw: Draw::Fill { radius: 4.0, from: Color::rgb(color, 0, 0), to: Color::rgb(color, 0, 0) },
        }
    }

    fn scene(items: Vec<Item>) -> Scene {
        Scene { items, w: 400, h: 60, ..Default::default() }
    }

    fn finish(l: &mut Live) {
        let end = Instant::now() + std::time::Duration::from_millis(800);
        while l.step().1 {
            assert!(Instant::now() < end, "never comes to rest");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn things_glide_and_only_they_are_drawn_again() {
        let mut l = Live::default();
        l.show(scene(vec![bar(1, 0, 10), bar(2, 300, 10)]), false, None, 1.0);
        assert_eq!(l.step(), (Rect::new(-3, 0, 403, 60).join(Rect::new(0, 0, 400, 60)), false));
        // Nothing new, nothing to draw.
        l.show(scene(vec![bar(1, 0, 10), bar(2, 300, 10)]), true, None, 1.0);
        assert_eq!(l.step(), (Rect::default(), false));
        l.show(scene(vec![bar(1, 80, 200), bar(2, 300, 10)]), true, None, 1.0);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let (dirty, moving) = l.step();
        assert!(moving && dirty.right() < 290, "{dirty:?}");
        let on_the_way = l.ways[0].drawn.unwrap();
        assert!(on_the_way.left > 0.0 && on_the_way.left < 80.0 && on_the_way.one.r > 10);
        finish(&mut l);
        assert_eq!(l.ways[0].drawn.unwrap(), Look::of(&bar(1, 80, 200)));
        assert_eq!(l.step(), (Rect::default(), false));
    }

    #[test]
    fn what_goes_fades_and_is_wiped() {
        let mut l = Live::default();
        l.show(scene(vec![bar(1, 0, 10), bar(2, 300, 10)]), false, None, 1.0);
        l.step();
        l.show(scene(vec![bar(1, 0, 10)]), true, None, 1.0);
        assert_eq!(l.ghosts.len(), 1);
        let mut last = Rect::default();
        while let (d, true) = l.step() {
            last = d;
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        assert!(l.ghosts.is_empty() && last.has(320, 15) && !last.has(20, 15));
    }

    #[test]
    fn a_held_slider_stays_in_the_hand() {
        let slider = |v: f32| Scene {
            items: vec![Item {
                key: 7,
                rect: Rect::new(0, 0, 300, 40),
                draw: Draw::Slider {
                    value: v,
                    line: None,
                    radius: 9.0,
                    tint: Color::rgb(1, 1, 1),
                    track: Color::default(),
                },
            }],
            hits: vec![Hit {
                key: 7,
                items: 0..1,
                rect: Rect::new(0, 0, 300, 40),
                hover: None,
                click: None,
                menu: None,
                delete: None,
                scroll: None,
                change: None,
                from: None,
                shift: None,
                drag: None,
                carry: false,
            }],
            w: 300,
            h: 40,
            depth: 0.0,
        };
        let mut l = Live::default();
        l.show(slider(0.2), false, None, 1.0);
        l.hold(0, 0.5);
        std::thread::sleep(std::time::Duration::from_millis(140));
        // The widget answers with whole percentages, a little late; the slider does not twitch.
        for v in [0.503, 0.5071, 0.5139] {
            l.hold(0, v);
            l.show(slider((v * 100.0).round() / 100.0 - 0.01), true, None, 1.0);
            l.step();
            assert_eq!(l.ways[0].drawn.unwrap().value, v);
        }
        l.let_go();
        l.show(slider(0.51), true, None, 1.0);
        finish(&mut l);
        assert_eq!(l.ways[0].drawn.unwrap().value, 0.51);
        l.press(Some(0));
        l.press(None);
        l.show(slider(0.2), false, None, 1.0);
        assert!(!l.step().1, "a replaced scene should not keep animating the previous press");
    }

    #[test]
    fn numbers_change_at_once_and_words_dissolve() {
        let text = |t: &str, tabular: bool| Item {
            key: 3,
            rect: Rect::new(10, 0, 50, 20),
            draw: Draw::Text { text: t.into(), style: Style::new(13.0, 500, tabular), color: Color::rgb(9, 9, 9) },
        };
        let mut l = Live::default();
        l.show(scene(vec![text("45%", true)]), false, None, 1.0);
        l.step();
        l.show(scene(vec![text("46%", true)]), true, None, 1.0);
        assert!(l.ghosts.is_empty() && l.ways[0].from.alpha == 1.0);
        l.show(scene(vec![text("Muted", false)]), true, None, 1.0);
        assert!(l.ghosts.len() == 1 && l.ways[0].from.alpha == 0.0);
    }
}
