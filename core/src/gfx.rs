//! The rasteriser. Everything the shell shows is drawn here, on the processor, into premultiplied
//! BGRA pixels. Shapes sit on whole pixels, so corner masks are computed once and reused.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// `#rgb`, `#rrggbb` or `#rrggbbaa`.
    pub fn parse(text: &str) -> Option<Color> {
        let hex = text.strip_prefix('#')?;
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some(match hex.len() {
            3 => Color::rgb((v >> 8 & 15) as u8 * 17, (v >> 4 & 15) as u8 * 17, (v & 15) as u8 * 17),
            6 => Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8),
            8 => Color { r: (v >> 24) as u8, g: (v >> 16) as u8, b: (v >> 8) as u8, a: v as u8 },
            _ => return None,
        })
    }

    pub fn fade(self, by: f32) -> Color {
        Color { a: (self.a as f32 * by.clamp(0.0, 1.0)).round() as u8, ..self }
    }

    pub fn mix(self, to: Color, t: f32) -> Color {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color { r: m(self.r, to.r), g: m(self.g, to.g), b: m(self.b, to.b), a: m(self.a, to.a) }
    }

    /// The focus gradient runs from the top left of the frame to its bottom right.
    pub fn diagonal(self, to: Color, r: Rect, x: i32, y: i32) -> Color {
        if self == to {
            return self;
        }
        self.mix(to, ((x - r.x) as f32 / r.w as f32 + (y - r.y) as f32 / r.h as f32) / 2.0)
    }

    #[inline(always)]
    pub fn premul(self, cover: u32) -> u32 {
        let a = div255(self.a as u32 * cover);
        a << 24 | div255(self.r as u32 * a) << 16 | div255(self.g as u32 * a) << 8 | div255(self.b as u32 * a)
    }
}

#[inline(always)]
fn div255(v: u32) -> u32 {
    (v + 128 + (v >> 8)) >> 8
}

/// `src` over `dst`, both premultiplied.
#[inline(always)]
pub fn over(dst: u32, src: u32) -> u32 {
    let keep = 255 - (src >> 24);
    if keep == 0 {
        return src;
    }
    let rb = (dst & 0xff00ff) * keep + 0x800080;
    let ag = (dst >> 8 & 0xff00ff) * keep + 0x800080;
    src + (((rb + (rb >> 8 & 0xff00ff)) >> 8 & 0xff00ff) | ((ag + (ag >> 8 & 0xff00ff)) & 0xff00ff00))
}

/// Scales a premultiplied pixel by a coverage of 0..=255.
#[inline(always)]
fn scale(px: u32, cover: u32) -> u32 {
    if cover == 255 {
        return px;
    }
    let rb = (px & 0xff00ff) * cover + 0x800080;
    let ag = (px >> 8 & 0xff00ff) * cover + 0x800080;
    ((rb + (rb >> 8 & 0xff00ff)) >> 8 & 0xff00ff) | ((ag + (ag >> 8 & 0xff00ff)) & 0xff00ff00)
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn grow(&self, by: i32) -> Rect {
        Rect::new(self.x - by, self.y - by, self.w + 2 * by, self.h + 2 * by)
    }
    pub fn shift(&self, x: i32, y: i32) -> Rect {
        Rect { x: self.x + x, y: self.y + y, ..*self }
    }
    pub fn cut(&self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0), (self.bottom().min(o.bottom()) - y).max(0))
    }
    pub fn join(&self, o: Rect) -> Rect {
        if self.empty() {
            return o;
        }
        if o.empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
}

/// Coverage values with an offset from the pen position.
#[derive(Default)]
pub struct Mask {
    pub left: i32,
    pub top: i32,
    pub w: i32,
    pub h: i32,
    pub cover: Vec<u8>,
}

pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// Continuous corners bend sooner and more gently than a circle: the curve starts at 1.25 radii and
/// follows a superellipse whose diagonal matches a circular corner of the same radius.
const REACH: f32 = 1.25;
const POWER: f32 = 2.6;

struct Corner {
    size: i32,
    cover: Vec<u8>,
}

thread_local! {
    static CORNERS: RefCell<HashMap<(i32, bool, i32), Rc<Corner>>> = RefCell::default();
}

/// The top-left corner of a shape; `line` > 0 keeps only an outline of that many pixels.
fn corner(extent: f32, round: bool, line: i32) -> Rc<Corner> {
    let key = ((extent * 16.0) as i32, round, line);
    if let Some(c) = CORNERS.with_borrow(|m| m.get(&key).cloned()) {
        return c;
    }
    let size = extent.ceil() as i32;
    let power = if round { 2.0 } else { POWER };
    let inside = |e: f32, x: f32, y: f32| -> f32 {
        let (u, v) = ((x / e).max(0.0), (y / e).max(0.0));
        if u == 0.0 && v == 0.0 {
            return 1.0;
        }
        let f = (u.powf(power) + v.powf(power)).powf(1.0 / power);
        let slope = (u / f).powf(power - 1.0).hypot((v / f).powf(power - 1.0));
        (0.5 - (f - 1.0) * e / slope).clamp(0.0, 1.0)
    };
    let mut cover = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (extent - x as f32 - 0.5, extent - y as f32 - 0.5);
            let mut c = inside(extent, dx, dy);
            if line > 0 {
                c -= inside(extent - line as f32, dx, dy);
            }
            cover.push((c.max(0.0) * 255.0).round() as u8);
        }
    }
    let c = Rc::new(Corner { size, cover });
    CORNERS.with_borrow_mut(|m| m.insert(key, c.clone()));
    c
}

pub struct Canvas<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    pub clip: Rect,
}

impl<'a> Canvas<'a> {
    pub fn new(px: &'a mut [u32], w: i32, h: i32) -> Canvas<'a> {
        Canvas { px, w, h, clip: Rect::new(0, 0, w, h) }
    }

    pub fn clear(&mut self, r: Rect) {
        let r = r.cut(self.clip);
        for y in r.y..r.bottom() {
            let at = (y * self.w + r.x) as usize;
            self.px[at..at + r.w as usize].fill(0);
        }
    }

    /// Calls `paint(pixel, x, y, coverage)` for every pixel of a rounded shape or its outline.
    #[inline(always)]
    fn shape(&mut self, r: Rect, radius: f32, line: i32, mut paint: impl FnMut(&mut u32, i32, i32, u32)) {
        let area = r.cut(self.clip);
        if area.empty() {
            return;
        }
        let half = r.w.min(r.h) as f32 / 2.0;
        let round = radius >= half - 0.5;
        let extent = if round { half } else { (radius * REACH).min(half) };
        let mask =
            if extent >= 1.0 { corner(extent, round, line) } else { Rc::new(Corner { size: 0, cover: Vec::new() }) };
        let k = mask.size;
        for y in area.y..area.bottom() {
            let (dy, uy) = (y - r.y, r.bottom() - 1 - y);
            let near = dy.min(uy);
            let base = (y * self.w) as usize;
            let row = &mut self.px[base + area.x as usize..base + area.right() as usize];
            let edge = line == 0 || near < line;
            let middle = if edge { 255 } else { 0 };
            if near >= k && line == 0 {
                for (i, px) in row.iter_mut().enumerate() {
                    paint(px, area.x + i as i32, y, 255);
                }
                continue;
            }
            for (i, px) in row.iter_mut().enumerate() {
                let x = area.x + i as i32;
                let side = (x - r.x).min(r.right() - 1 - x);
                let cover = if near < k && side < k {
                    mask.cover[(near * k + side) as usize] as u32
                } else if side < line {
                    255
                } else {
                    middle
                };
                if cover > 0 {
                    paint(px, x, y, cover);
                }
            }
        }
    }

    pub fn fill(&mut self, r: Rect, radius: f32, c: Color) {
        let full = c.premul(255);
        self.shape(r, radius, 0, |px, _, _, cover| *px = over(*px, scale(full, cover)));
    }

    pub fn fill_across(&mut self, r: Rect, radius: f32, left: Color, right: Color) {
        let n = (r.w - 1).max(1) as f32;
        let ramp: Vec<u32> = (0..r.w).map(|x| left.mix(right, x as f32 / n).premul(255)).collect();
        self.shape(r, radius, 0, |px, x, _, cover| *px = over(*px, scale(ramp[(x - r.x) as usize], cover)));
    }

    /// An outline that catches light from above.
    pub fn outline(&mut self, r: Rect, radius: f32, line: i32, top: Color, bottom: Color) {
        let n = (r.h - 1).max(1) as f32;
        let (mut last, mut full) = (i32::MIN, 0);
        self.shape(r, radius, line, |px, _, y, cover| {
            if y != last {
                last = y;
                full = top.mix(bottom, (y - r.y) as f32 / n).premul(255);
            }
            *px = over(*px, scale(full, cover));
        });
    }

    /// Draws only what lies outside the round corners of `r`: the pixels of `below`, which has the size of this canvas. Whatever
    /// square thing lies between the two looks round then.
    pub fn round_off(&mut self, r: Rect, radius: f32, below: &[u32]) {
        let side = ((radius * REACH).min(r.w.min(r.h) as f32 / 2.0)).ceil() as i32;
        let clip = self.clip;
        for (x, y) in
            [(r.x, r.y), (r.right() - side, r.y), (r.x, r.bottom() - side), (r.right() - side, r.bottom() - side)]
        {
            self.clip = clip.cut(Rect::new(x, y, side, side));
            let part = self.clip;
            for y in part.y..if part.empty() { part.y } else { part.bottom() } {
                let row = (y * self.w + part.x) as usize..(y * self.w + part.right()) as usize;
                self.px[row.clone()].copy_from_slice(&below[row]);
            }
            self.shape(r, radius, 0, |px, _, _, cover| *px = scale(*px, 255 - cover));
        }
        self.clip = clip;
    }

    pub fn focus(&mut self, r: Rect, radius: f32, line: i32, (from, to): (Color, Color)) {
        self.shape(r, radius, line, |px, x, y, cover| {
            *px = over(*px, from.diagonal(to, r, x, y).premul(cover));
        });
    }

    /// Fills a shape from ready pixels that share the canvas's coordinates, offset by `ox`, `oy`.
    pub fn fill_from(&mut self, r: Rect, radius: f32, src: &Image, ox: i32, oy: i32) {
        // Corners are blended; everything between them is copied row by row when the source is opaque.
        let side = ((radius * REACH).min(r.w.min(r.h) as f32 / 2.0)).ceil() as i32;
        if src.px.first().is_some_and(|p| p >> 24 == 255) && r.w > 2 * side {
            let clip = self.clip;
            let area = Rect::new(r.x + side, r.y, r.w - 2 * side, r.h).cut(clip);
            for y in area.y..if area.empty() { area.y } else { area.bottom() } {
                let (to, from) = ((y * self.w + area.x) as usize, ((y - oy) * src.w + area.x - ox) as usize);
                self.px[to..to + area.w as usize].copy_from_slice(&src.px[from..from + area.w as usize]);
            }
            for ends in [Rect::new(r.x, r.y, side, r.h), Rect::new(r.right() - side, r.y, side, r.h)] {
                self.clip = clip.cut(ends);
                self.blend_from(r, radius, src, ox, oy);
            }
            self.clip = clip;
            return;
        }
        self.blend_from(r, radius, src, ox, oy);
    }

    /// Fills a shape with what `at` says of each place. All of it is opaque.
    pub fn fill_with(&mut self, r: Rect, radius: f32, at: impl Fn(i32, i32) -> u32) {
        let side = ((radius * REACH).min(r.w.min(r.h) as f32 / 2.0)).ceil() as i32;
        let clip = self.clip;
        let area = Rect::new(r.x + side, r.y, r.w - 2 * side, r.h).cut(clip);
        for y in area.y..if area.empty() { area.y } else { area.bottom() } {
            let to = (y * self.w + area.x) as usize;
            self.px[to..to + area.w as usize].iter_mut().zip(area.x..).for_each(|(p, x)| *p = at(x, y));
        }
        for ends in [Rect::new(r.x, r.y, side, r.h), Rect::new(r.right() - side, r.y, side, r.h)] {
            self.clip = clip.cut(ends);
            self.shape(r, radius, 0, |px, x, y, cover| *px = over(*px, scale(at(x, y), cover)));
        }
        self.clip = clip;
    }

    fn blend_from(&mut self, r: Rect, radius: f32, src: &Image, ox: i32, oy: i32) {
        self.shape(r, radius, 0, |px, x, y, cover| {
            let s = src.px[((y - oy) * src.w + x - ox) as usize];
            *px = over(*px, scale(s, cover));
        });
    }

    pub fn image(&mut self, img: &Image, x: i32, y: i32, radius: f32) {
        self.fill_from(Rect::new(x, y, img.w, img.h), radius, img, x, y);
    }

    pub fn image_faded(&mut self, img: &Image, x: i32, y: i32, radius: f32, alpha: f32) {
        if alpha >= 1.0 {
            return self.image(img, x, y, radius);
        }
        let by = (alpha.max(0.0) * 255.0) as u32;
        self.shape(Rect::new(x, y, img.w, img.h), radius, 0, |px, px_x, px_y, cover| {
            let s = img.px[((px_y - y) * img.w + px_x - x) as usize];
            *px = over(*px, scale(scale(s, cover), by));
        });
    }

    /// The filled part of a slider. Its edge may lie between two pixels, so that slow movements are smooth.
    pub fn level(&mut self, r: Rect, radius: f32, value: f32, c: Color) {
        let reach = r.w as f32 * value.clamp(0.0, 1.0);
        let whole = reach as i32;
        let clip = self.clip;
        self.clip = clip.cut(Rect { w: whole, ..r });
        self.fill(r, radius, c);
        self.clip = clip.cut(Rect { x: r.x + whole, w: 1.min(r.w - whole), ..r });
        self.fill(r, radius, c.fade(reach - whole as f32));
        self.clip = clip;
    }

    pub fn mask(&mut self, m: &Mask, x: i32, y: i32, c: Color) {
        let r = Rect::new(x + m.left, y + m.top, m.w, m.h);
        let area = r.cut(self.clip);
        if area.empty() {
            return;
        }
        let full = c.premul(255);
        for y in area.y..area.bottom() {
            let from = ((y - r.y) * m.w + area.x - r.x) as usize;
            let to = (y * self.w + area.x) as usize;
            for (px, cover) in self.px[to..to + area.w as usize].iter_mut().zip(&m.cover[from..]) {
                if *cover > 0 {
                    *px = over(*px, scale(full, *cover as u32));
                }
            }
        }
    }

    /// A soft shadow around `r`: the product of two blurred edges, which rounds itself.
    pub fn shadow(&mut self, r: Rect, sigma: f32, strength: f32) {
        let reach = (sigma * 2.6) as i32;
        let area = r.grow(reach).cut(self.clip);
        if area.empty() {
            return;
        }
        let edge = |d: f32| 1.0 / (1.0 + (-1.7 * d / sigma).exp());
        let ramp = |from: i32, to: i32, a: i32, b: i32| -> Vec<f32> {
            (from..to).map(|v| edge(v as f32 + 0.5 - a as f32) * edge(b as f32 - v as f32 - 0.5)).collect()
        };
        let xs = ramp(area.x, area.right(), r.x, r.right());
        let ys = ramp(area.y, area.bottom(), r.y, r.bottom());
        for (y, fy) in (area.y..area.bottom()).zip(ys) {
            let at = (y * self.w + area.x) as usize;
            let k = fy * strength * 255.0;
            for (px, fx) in self.px[at..at + area.w as usize].iter_mut().zip(&xs) {
                // The tail is cut off so that no invisible pixel catches a click.
                let a = (fx * k - 1.5).max(0.0) as u32;
                *px = over(*px, a << 24);
            }
        }
    }

    /// Wipes the clip area and leaves only the shadow of an opaque panel `r`, thrown `drop` pixels down.
    /// Pixels the panel will cover are skipped.
    pub fn cast(&mut self, r: Rect, radius: f32, drop: i32, sigma: f32, strength: f32) {
        let area = self.clip;
        let from = r.shift(0, drop);
        let edge = |d: f32| 1.0 / (1.0 + (-1.7 * d / sigma).exp());
        let ramp = |from: i32, to: i32, a: i32, b: i32| -> Vec<f32> {
            (from..to).map(|v| edge(v as f32 + 0.5 - a as f32) * edge(b as f32 - v as f32 - 0.5)).collect()
        };
        let xs = ramp(area.x, area.right(), from.x, from.right());
        let ys = ramp(area.y, area.bottom(), from.y, from.bottom());
        let side = ((radius * REACH).min(r.w.min(r.h) as f32 / 2.0)).ceil() as i32;
        for (y, fy) in (area.y..area.bottom()).zip(ys) {
            let near = (y - r.y).min(r.bottom() - 1 - y);
            let (a, b) = match near {
                n if n < 0 => (area.right(), area.right()),
                n if n < side => (r.x + side, r.right() - side),
                _ => (r.x, r.right()),
            };
            let row = (y * self.w) as usize;
            let k = fy * strength * 255.0;
            for (from, to) in [(area.x, a.clamp(area.x, area.right())), (b.clamp(area.x, area.right()), area.right())] {
                if from < to {
                    let xs = &xs[(from - area.x) as usize..(to - area.x) as usize];
                    for (px, fx) in self.px[row + from as usize..row + to as usize].iter_mut().zip(xs) {
                        *px = ((fx * k - 1.5).max(0.0) as u32) << 24;
                    }
                }
            }
        }
    }

    /// A gauge: a full track and a round-capped arc of `value` (0..=1), clockwise from the top.
    pub fn ring(&mut self, r: Rect, line: f32, value: f32, track: Color, tint: Color) {
        let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
        let radius = (r.w.min(r.h) as f32 - line) / 2.0;
        let sweep = value.clamp(0.0, 1.0) * std::f32::consts::TAU;
        let (ex, ey) = (cx + radius * sweep.sin(), cy - radius * sweep.cos());
        let area = r.cut(self.clip);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let band = |d: f32| (line / 2.0 - d + 0.5).clamp(0.0, 1.0);
                let whole = band((dx.hypot(dy) - radius).abs());
                let px = &mut self.px[(y * self.w + x) as usize];
                *px = over(*px, scale(track.premul(255), (whole * 255.0) as u32));
                let mut angle = dx.atan2(-dy);
                if angle < 0.0 {
                    angle += std::f32::consts::TAU;
                }
                let arc = if angle <= sweep { whole } else { 0.0 };
                let cap = |x: f32, y: f32| band((dx + cx - x).hypot(dy + cy - y));
                let c = if sweep > 0.0 { arc.max(cap(cx, cy - radius)).max(cap(ex, ey)) } else { 0.0 };
                *px = over(*px, scale(tint.premul(255), (c * 255.0) as u32));
            }
        }
    }

    /// A smooth line through `values` (0..=1) with a fading fill beneath it. `late` is how many steps it has
    /// yet to move to the left, for a new value that slides in.
    pub fn graph(&mut self, r: Rect, values: &[f32], late: f32, line: f32, tint: Color) {
        if values.len() < 2 || r.empty() {
            return;
        }
        let step = (r.w - 1) as f32 / (values.len() - 1) as f32;
        let at = |x: f32| -> f32 {
            let p = (x / step - late).clamp(0.0, (values.len() - 1) as f32);
            let i = (p as usize).min(values.len() - 2);
            let t = p - i as f32;
            let t = t * t * (3.0 - 2.0 * t);
            let v = values[i] + (values[i + 1] - values[i]) * t;
            r.y as f32 + line + (r.h as f32 - 2.0 * line) * (1.0 - v.clamp(0.0, 1.0))
        };
        let area = r.cut(self.clip);
        for x in area.x..area.right() {
            let fx = (x - r.x) as f32;
            let (y0, slope) = (at(fx), (at(fx + 0.5) - at(fx - 0.5)).abs());
            let half = line / 2.0 * (1.0 + slope * slope).sqrt();
            for y in area.y..area.bottom() {
                let d = y as f32 + 0.5 - y0;
                let stroke = (half - d.abs() + 0.5).clamp(0.0, 1.0);
                let under = if d > 0.0 { 0.28 * (1.0 - (y - r.y) as f32 / r.h as f32) } else { 0.0 };
                let c = stroke.max(under);
                if c > 0.0 {
                    let px = &mut self.px[(y * self.w + x) as usize];
                    *px = over(*px, scale(tint.premul(255), (c * 255.0) as u32));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every drawing call at every kind of awkward position: outside, straddling, empty, tiny.
    #[test]
    fn drawing_never_leaves_the_clip() {
        let red = Color::rgb(255, 0, 0);
        let mask = Mask { left: -1, top: -9, w: 7, h: 11, cover: vec![255; 77] };
        let picture = Image { w: 9, h: 9, px: vec![0xffffffff; 81] };
        let clip = Rect::new(10, 12, 20, 9);
        for (x, y) in [(-40, -40), (-3, 5), (8, 10), (15, 14), (27, 19), (31, 22), (60, 60)] {
            for (w, h) in [(0, 0), (1, 1), (3, 30), (30, 3), (25, 25)] {
                let mut px = vec![0u32; 40 * 30];
                let mut c = Canvas::new(&mut px, 40, 30);
                c.clip = clip;
                let r = Rect::new(x, y, w, h);
                c.fill(r, 8.0, red);
                c.fill_across(r, 99.0, red, red);
                c.outline(r, 5.0, 1, red, red);
                c.shadow(r, 4.0, 1.0);
                c.cast(r, 6.0, 2, 4.0, 1.0);
                c.ring(r, 2.0, 0.7, red, red);
                c.graph(r, &[0.0, 1.0, 0.4], 0.5, 1.5, red);
                c.level(r, 8.0, 0.47, red);
                c.image_faded(&picture, x, y, 3.0, 0.5);
                c.mask(&mask, x, y, red);
                c.image(&picture, x, y, 3.0);
                for (i, p) in px.iter().enumerate() {
                    assert!(*p == 0 || clip.has(i as i32 % 40, i as i32 / 40), "{x},{y} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn opaque_shapes_are_solid_inside_and_soft_at_corners() {
        let mut px = vec![0u32; 60 * 60];
        let mut c = Canvas::new(&mut px, 60, 60);
        c.fill(Rect::new(0, 0, 60, 60), 20.0, Color::rgb(255, 255, 255));
        assert_eq!(px[30 * 60 + 30], 0xffffffff);
        assert_eq!(px[30], 0xffffffff);
        assert_eq!(px[0], 0);
        assert!(px.iter().any(|p| (1..255).contains(&(p >> 24))));
    }
}
