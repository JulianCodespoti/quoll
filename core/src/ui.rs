//! Elements, their layout, and painting. A widget's view returns a tree of elements; layout turns it
//! into a flat list of things to draw and places to click.

use crate::art::Art;
use crate::gfx::{Canvas, Color, Rect};
use crate::icons::Icons;
use crate::text::{Fonts, Style};
use mlua::Function;

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Row,
    Column,
    Grid(usize),
    /// Its children lie where they say.
    Board,
    Text(String),
    Icon {
        name: String,
        solid: bool,
    },
    Ring(f32),
    Slider(f32),
    Graph(Vec<f32>),
    Image(String),
    Space,
    Divider,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

pub struct El {
    pub kind: Kind,
    /// A name by which it is found again after a change, wherever it then is.
    pub id: Option<String>,
    /// Its background is one of several places for a single highlight, which glides between them.
    pub glide: Option<String>,
    /// How deep a page lies: deeper ones come from the right.
    pub depth: f32,
    pub children: Vec<El>,
    pub gap: f32,
    pub pad: (f32, f32),
    /// Its place on a board.
    pub at: (f32, f32),
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub grow: f32,
    pub align: Align,
    pub justify: Align,
    pub fill: Option<Color>,
    pub fill_to: Option<Color>,
    pub hover: Option<Color>,
    pub radius: f32,
    pub color: Color,
    pub size: f32,
    /// Thickness of a ring.
    pub line: Option<f32>,
    pub weight: u16,
    pub tabular: bool,
    /// How many lines a text may take.
    pub lines: usize,
    /// A picture of something that is away for the moment.
    pub faded: bool,
    pub click: Option<Function>,
    /// The right button.
    pub menu: Option<Function>,
    /// The Delete key.
    pub delete: Option<Function>,
    pub scroll: Option<Function>,
    pub change: Option<Function>,
    /// Where a slider goes on from by wheel or key, when it does not show its true level.
    pub from: Option<f32>,
    /// It can be taken in the hand; this hears how far it has got, and whether it was let go.
    pub shift: Option<Function>,
    /// A file that goes along when it is dragged away.
    pub drag: Option<String>,
    /// Something carried by the mouse that rests on it counts as a click.
    pub carry: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Draw {
    Fill { radius: f32, from: Color, to: Color },
    Text { text: String, style: Style, color: Color },
    Icon { name: String, solid: bool, color: Color },
    Ring { value: f32, line: f32, tint: Color },
    Slider { value: f32, line: Option<f32>, radius: f32, tint: Color, track: Color },
    Graph { values: Vec<f32>, line: f32, tint: Color },
    Image { key: String, radius: f32, alpha: f32 },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// The same for the same thing in every scene.
    pub key: u64,
    pub rect: Rect,
    pub draw: Draw,
}

pub struct Hit {
    pub key: u64,
    /// The items that belong to it. A slider's own is the first.
    pub items: std::ops::Range<usize>,
    pub rect: Rect,
    pub hover: Option<(Color, f32)>,
    pub click: Option<Function>,
    pub menu: Option<Function>,
    /// The Delete key.
    pub delete: Option<Function>,
    pub scroll: Option<Function>,
    pub change: Option<Function>,
    pub from: Option<f32>,
    pub shift: Option<Function>,
    pub drag: Option<String>,
    /// Something carried by the mouse that rests on it counts as a click.
    pub carry: bool,
}

#[derive(Default)]
pub struct Scene {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub w: i32,
    pub h: i32,
    pub depth: f32,
}

impl Scene {
    /// The front-most hit area at a point that wants the given handler.
    pub fn hit(&self, x: i32, y: i32, wants: impl Fn(&Hit) -> bool) -> Option<usize> {
        self.hits.iter().rposition(|h| h.rect.has(x, y) && wants(h))
    }
}

/// Fonts, icons and pictures: everything painting looks up.
pub struct Kit {
    pub fonts: Fonts,
    pub icons: Icons,
    pub art: Art,
    pub scale: f32,
}

type Size = (f32, f32);

fn mark(v: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// The keys of an element's children: by their own name, or by the how-manieth of its kind each is.
fn keys(e: &El, key: u64) -> Vec<u64> {
    let mut seen = [0u32; 16];
    let sort = |k: &Kind| match k {
        Kind::Row => 0,
        Kind::Column => 1,
        Kind::Grid(_) => 2,
        Kind::Text(_) => 3,
        Kind::Icon { .. } => 4,
        Kind::Ring(_) => 5,
        Kind::Slider(_) => 6,
        Kind::Graph(_) => 7,
        Kind::Image(_) => 8,
        Kind::Space => 9,
        Kind::Divider => 10,
        Kind::Board => 11,
    };
    let mut one = |c: &El| {
        let n = sort(&c.kind);
        seen[n] += 1;
        c.id.as_ref().map_or_else(|| mark((key, n, seen[n])), |i| mark(("id", i)))
    };
    e.children.iter().map(&mut one).collect()
}

impl Kit {
    fn style(&self, e: &El) -> Style {
        Style::new(e.size * self.scale, e.weight, e.tabular)
    }

    /// The size an element wants, in device pixels, given the width on offer.
    pub fn measure(&mut self, e: &El, room: f32) -> Size {
        let k = self.scale;
        // Fixed-size controls do not need a walk of their contents until placement.
        if let (Some(w), Some(h)) = (e.width, e.height) {
            return (w * k, h * k);
        }
        let (px, py) = (e.pad.0 * k, e.pad.1 * k);
        let gap = e.gap * k;
        let inner = (e.width.map_or(room, |w| w * k) - 2.0 * px).max(0.0);
        let gaps = gap * e.children.len().saturating_sub(1) as f32;
        let (w, h) = match &e.kind {
            Kind::Row | Kind::Slider(_) => {
                let sizes: Vec<Size> = e.children.iter().map(|c| self.measure(c, inner)).collect();
                let rows = self.row_widths(e, &sizes, inner);
                // A shrunk child may need a second look, for wrapped columns inside it.
                let h = e
                    .children
                    .iter()
                    .zip(&rows)
                    .zip(&sizes)
                    .map(|((c, w), size)| if *w < size.0 { self.measure(c, *w).1 } else { size.1 })
                    .fold(0.0, f32::max);
                (sizes.iter().map(|s| s.0).sum::<f32>() + gaps, h)
            }
            Kind::Column => {
                let sizes: Vec<Size> = e.children.iter().map(|c| self.measure(c, inner)).collect();
                (sizes.iter().map(|s| s.0).fold(0.0, f32::max), sizes.iter().map(|s| s.1).sum::<f32>() + gaps)
            }
            Kind::Grid(n) => {
                let cell = ((inner - gap * (*n as f32 - 1.0)) / *n as f32).max(0.0);
                let rows: Vec<f32> = e
                    .children
                    .chunks(*n)
                    .map(|r| r.iter().map(|c| self.measure(c, cell).1).fold(0.0, f32::max))
                    .collect();
                (inner, rows.iter().sum::<f32>() + gap * rows.len().saturating_sub(1) as f32)
            }
            Kind::Board => {
                (inner, e.children.iter().map(|c| c.at.1 * k + self.measure(c, inner).1).fold(0.0, f32::max))
            }
            Kind::Text(t) if e.lines > 1 => {
                let style = self.style(e);
                let lines = self.fonts.wrap(t, style, inner, e.lines);
                let sizes: Vec<Size> = lines
                    .iter()
                    .map(|t| self.fonts.line(t, style))
                    .map(|l| (l.width.ceil(), l.height.ceil()))
                    .collect();
                (sizes.iter().map(|s| s.0).fold(0.0, f32::max).min(inner), sizes.iter().map(|s| s.1).sum())
            }
            Kind::Text(t) => {
                let l = self.fonts.line(t, self.style(e));
                (l.width.ceil(), l.height.ceil())
            }
            Kind::Icon { .. } => (e.size * k, e.size * k),
            Kind::Ring(_) => (e.size * k, e.size * k),
            Kind::Graph(_) => (inner, 40.0 * k),
            Kind::Image(_) => (e.size * k, e.size * k),
            Kind::Space => (0.0, 0.0),
            Kind::Divider => (k.round(), k.round()),
        };
        (e.width.map_or(w + 2.0 * px, |v| v * k), e.height.map_or(h + 2.0 * py, |v| v * k))
    }

    /// Widths of a row's children: natural, then stretched or squeezed to the room there is.
    fn row_widths(&self, e: &El, sizes: &[Size], room: f32) -> Vec<f32> {
        let mut w: Vec<f32> = sizes.iter().map(|s| s.0).collect();
        let spare = room - w.iter().sum::<f32>() - e.gap * self.scale * e.children.len().saturating_sub(1) as f32;
        let grow: f32 = e.children.iter().map(|c| c.grow).sum();
        if grow > 0.0 {
            for (w, c) in w.iter_mut().zip(&e.children) {
                *w = (*w + spare * c.grow / grow).max(0.0);
            }
        } else if spare < 0.0 {
            let soft = |c: &El| c.width.is_none() && matches!(c.kind, Kind::Text(_) | Kind::Column | Kind::Row);
            let total: f32 = w.iter().zip(&e.children).filter(|(_, c)| soft(c)).map(|(w, _)| *w).sum();
            for (w, c) in w.iter_mut().zip(&e.children) {
                if soft(c) && total > 0.0 {
                    *w = (*w + spare * *w / total).max(0.0);
                }
            }
        }
        w
    }

    /// `name` sets the parts of one widget apart from another's.
    pub fn scene(&mut self, name: &str, e: &El, w: f32, h: f32) -> Scene {
        let mut out = Scene { w: w.ceil() as i32, h: h.ceil() as i32, depth: e.depth, ..Default::default() };
        let key = mark((name, &e.id));
        self.place(e, key, 0.0, 0.0, w, h, &mut out);
        // Two of one name would be taken for each other.
        let mut seen = std::collections::HashSet::new();
        for i in &mut out.items {
            while !seen.insert(i.key) {
                i.key = mark((i.key, "again"));
            }
        }
        seen.clear();
        for h in &mut out.hits {
            while !seen.insert(h.key) {
                h.key = mark((h.key, "again"));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn place(&mut self, e: &El, key: u64, x: f32, y: f32, w: f32, h: f32, out: &mut Scene) {
        let k = self.scale;
        let (l, t) = (x.round() as i32, y.round() as i32);
        let rect = Rect::new(l, t, (x + w).round() as i32 - l, (y + h).round() as i32 - t);
        let radius = e.radius * k;
        let first = out.items.len();
        let own = out.hits.len();
        if let (Some(from), false) = (e.fill, matches!(e.kind, Kind::Slider(_))) {
            let key = e.glide.as_ref().map_or(mark((key, "fill")), |g| mark(("glide", g)));
            out.items.push(Item { key, rect, draw: Draw::Fill { radius, from, to: e.fill_to.unwrap_or(from) } });
        }
        let touch = e.click.is_some()
            || e.menu.is_some()
            || e.scroll.is_some()
            || e.change.is_some()
            || e.hover.is_some()
            || e.drag.is_some()
            || e.shift.is_some();
        if touch {
            out.hits.push(Hit {
                key,
                items: first..first,
                rect,
                hover: e.hover.map(|c| (c, radius)),
                click: e.click.clone(),
                menu: e.menu.clone(),
                delete: e.delete.clone(),
                scroll: e.scroll.clone(),
                change: e.change.clone(),
                from: e.from,
                shift: e.shift.clone(),
                drag: e.drag.clone(),
                carry: e.carry,
            });
        }
        let (px, py) = (e.pad.0 * k, e.pad.1 * k);
        let (ix, iy, iw, ih) = (x + px, y + py, (w - 2.0 * px).max(0.0), (h - 2.0 * py).max(0.0));
        let gap = e.gap * k;
        let offset = |a: Align, room: f32, size: f32| match a {
            Align::Center => (room - size) / 2.0,
            Align::End => room - size,
            _ => 0.0,
        };
        match &e.kind {
            Kind::Row | Kind::Slider(_) => {
                if let Kind::Slider(v) = e.kind {
                    out.items.push(Item {
                        key,
                        rect,
                        draw: Draw::Slider {
                            value: v,
                            line: e.line.map(|v| v * k),
                            radius,
                            tint: e.color,
                            track: e.fill.unwrap_or_default(),
                        },
                    });
                }
                let sizes: Vec<Size> = e.children.iter().map(|c| self.measure(c, iw)).collect();
                let widths = self.row_widths(e, &sizes, iw);
                let used = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
                let mut at = ix + offset(e.justify, iw, used);
                for ((c, cw), key) in e.children.iter().zip(widths).zip(keys(e, key)) {
                    let ch = if e.align == Align::Stretch { ih } else { self.measure(c, cw).1.min(ih) };
                    self.place(c, key, at, iy + offset(e.align, ih, ch), cw, ch, out);
                    at += cw + gap;
                }
            }
            Kind::Column => {
                let sizes: Vec<Size> = e.children.iter().map(|c| self.measure(c, iw)).collect();
                let used = sizes.iter().map(|s| s.1).sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32;
                let grow: f32 = e.children.iter().map(|c| c.grow).sum();
                let mut at = iy + if grow > 0.0 { 0.0 } else { offset(e.justify, ih, used) };
                for ((c, (cw, ch)), key) in e.children.iter().zip(sizes).zip(keys(e, key)) {
                    let ch = if grow > 0.0 { ch + (ih - used).max(0.0) * c.grow / grow } else { ch };
                    // Text and boxes fill the column; shapes with a size of their own keep it.
                    let own = matches!(c.kind, Kind::Icon { .. } | Kind::Ring(_) | Kind::Image(_)) || c.width.is_some();
                    let cw = if e.align == Align::Stretch && !own { iw } else { cw.min(iw) };
                    self.place(c, key, ix + offset(e.align, iw, cw), at, cw, ch, out);
                    at += ch + gap;
                }
            }
            Kind::Grid(n) => {
                let cell = ((iw - gap * (*n as f32 - 1.0)) / *n as f32).max(0.0);
                let mut at = iy;
                let keys = keys(e, key);
                for (row, keys) in e.children.chunks(*n).zip(keys.chunks(*n)) {
                    let rh = row.iter().map(|c| self.measure(c, cell).1).fold(0.0, f32::max);
                    for (i, c) in row.iter().enumerate() {
                        self.place(c, keys[i], ix + i as f32 * (cell + gap), at, cell, rh, out);
                    }
                    at += rh + gap;
                }
            }
            Kind::Board => {
                for (c, key) in e.children.iter().zip(keys(e, key)) {
                    let (cw, ch) = self.measure(c, iw);
                    self.place(c, key, ix + c.at.0 * k, iy + c.at.1 * k, cw, ch, out);
                }
            }
            Kind::Text(text) if e.lines > 1 => {
                let style = self.style(e);
                let mut top = iy;
                for (n, t) in self.fonts.wrap(text, style, iw, e.lines).into_iter().enumerate() {
                    let high = self.fonts.line(&t, style).height.ceil();
                    let (t0, t1) = (top.round() as i32, (top + high).round() as i32);
                    out.items.push(Item {
                        key: mark((key, "line", n)),
                        rect: Rect { y: t0, h: t1 - t0, ..rect },
                        draw: Draw::Text { text: t, style, color: e.color },
                    });
                    top += high;
                }
            }
            Kind::Text(text) => {
                let draw = Draw::Text { text: text.clone(), style: self.style(e), color: e.color };
                let wide = self.fonts.line(text, self.style(e)).width;
                let shift = offset(e.justify, iw, wide).max(0.0).round() as i32;
                out.items.push(Item { key, rect: Rect { x: rect.x + shift, w: rect.w - shift, ..rect }, draw });
            }
            Kind::Icon { name, solid } => out.items.push(Item {
                key,
                rect,
                draw: Draw::Icon { name: name.clone(), solid: *solid, color: e.color },
            }),
            Kind::Ring(v) => {
                // Small rings need weight to be seen; large ones look better slim.
                let line = e.line.unwrap_or((e.size * 0.17).max(2.0).min(2.0 + e.size * 0.055));
                out.items.push(Item { key, rect, draw: Draw::Ring { value: *v, line: line * k, tint: e.color } });
                let sizes: Vec<Size> = e.children.iter().map(|c| self.measure(c, iw)).collect();
                let mut at = iy
                    + (ih - sizes.iter().map(|s| s.1).sum::<f32>() - gap * sizes.len().saturating_sub(1) as f32) / 2.0;
                for ((c, (cw, ch)), key) in e.children.iter().zip(sizes).zip(keys(e, key)) {
                    self.place(c, key, ix + (iw - cw) / 2.0, at, cw, ch, out);
                    at += ch + gap;
                }
            }
            Kind::Graph(v) => out.items.push(Item {
                key,
                rect,
                draw: Draw::Graph { values: v.clone(), line: 1.75 * k, tint: e.color },
            }),
            Kind::Image(name) => out.items.push(Item {
                key,
                rect,
                draw: Draw::Image { key: name.clone(), radius, alpha: if e.faded { 0.4 } else { 1.0 } },
            }),
            Kind::Divider => {
                out.items.push(Item { key, rect, draw: Draw::Fill { radius: 0.0, from: e.color, to: e.color } })
            }
            Kind::Space => {}
        }
        if touch {
            out.hits[own].items = first..out.items.len();
        }
    }

    pub fn icon(&mut self, c: &mut Canvas, name: &str, solid: bool, r: Rect, color: Color) {
        if let Some(m) = self.icons.get(name, r.w.min(r.h) as f32, solid) {
            c.mask(&m, r.x + (r.w - m.w) / 2, r.y + (r.h - m.h) / 2, color);
        }
    }
}
