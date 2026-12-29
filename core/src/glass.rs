//! The glass. Panels are frosted with a blurred copy of the wallpaper, prepared once by the helper
//! process and kept as a 160 x 90 map, so the effect costs nothing while the shell runs.

use crate::gfx::{Canvas, Color, Rect};
use std::path::Path;

pub const MAP_W: usize = 160;
pub const MAP_H: usize = 90;

pub struct Wall {
    /// Red, green, blue in 8.8 fixed point, row by row.
    map: Vec<[u16; 3]>,
    softened: Option<(usize, Vec<[u16; 3]>)>,
}

impl Wall {
    pub fn load(file: &Path) -> Option<Wall> {
        let b = std::fs::read(file).ok()?;
        if b.len() != MAP_W * MAP_H * 6 {
            return None;
        }
        let at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        Some(Wall {
            softened: None,
            map: (0..MAP_W * MAP_H).map(|i| [at(i * 6), at(i * 6 + 2), at(i * 6 + 4)]).collect(),
        })
    }

    pub fn plain(c: Color) -> Wall {
        Wall { softened: None, map: vec![[c.r, c.g, c.b].map(|v| (v as u16) << 8); MAP_W * MAP_H] }
    }

    /// Two sliding sums over the small wallpaper map. The default needs no second copy.
    pub fn soften(&mut self, radius: usize) {
        if self.softened.as_ref().map_or(0, |s| s.0) == radius {
            return;
        }
        self.softened = None;
        if radius == 0 {
            return;
        }
        let pass = |src: &[[u16; 3]], w: usize, h: usize| {
            let mut out = vec![[0; 3]; w * h];
            for y in 0..h {
                let row = &src[y * w..];
                let mut sum = [0u32; 3];
                for x in 0..=2 * radius {
                    for (s, v) in sum.iter_mut().zip(row[x.saturating_sub(radius)]) {
                        *s += v as u32;
                    }
                }
                for x in 0..w {
                    out[x * h + y] = sum.map(|v| (v / (2 * radius + 1) as u32) as u16);
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += row[(x + radius + 1).min(w - 1)][c] as u32;
                        *s -= row[x.saturating_sub(radius)][c] as u32;
                    }
                }
            }
            out
        };
        let across = pass(&self.map, MAP_W, MAP_H);
        self.softened = Some((radius, pass(&across, MAP_H, MAP_W)));
    }

    /// The glass behind `r`, given in screen pixels: wallpaper light under a dark tint.
    /// The sheen is strongest at `top` and gone `span` pixels below it.
    pub fn frost(&self, r: Rect, screen: (i32, i32), tint: Color, light: f32, top: i32, span: i32) -> Frost {
        let map = self.softened.as_ref().map_or(&self.map, |s| &s.1);
        let mut cells = Vec::with_capacity((half(r.w) * half(r.h)) as usize);
        let axis = |v: i32, span: i32, cells: usize| {
            let p = ((v as f32 + 0.5) / span as f32 * cells as f32 - 0.5).clamp(0.0, (cells - 1) as f32);
            let i = (p as usize).min(cells - 2);
            (i, ((p - i as f32) * 256.0) as u32)
        };
        let xs: Vec<(usize, u32)> = (r.x..r.right()).step_by(2).map(|x| axis(x, screen.0, MAP_W)).collect();
        let l = (light.clamp(0.0, 1.0) * 256.0) as u32;
        let base = [tint.r, tint.g, tint.b].map(|v| ((v as u32) << 8) * (256 - l));
        for y in (r.y..r.bottom()).step_by(2) {
            let (j, fy) = axis(y, screen.1, MAP_H);
            let (up, low) = (&map[j * MAP_W..], &map[(j + 1) * MAP_W..]);
            let sheen = (20 * (span - (y - top)).max(0) / span.max(1)) as u32;
            for &(i, fx) in &xs {
                let c = |k: usize| {
                    let a = up[i][k] as u32 * (256 - fx) + up[i + 1][k] as u32 * fx;
                    let b = low[i][k] as u32 * (256 - fx) + low[i + 1][k] as u32 * fx;
                    let v = ((a >> 8) * (256 - fy) + (b >> 8) * fy) >> 8;
                    let v = (v * l + base[k]) >> 8;
                    (v + (0xff00 - v.min(0xff00)) * sheen / 255).min(0xff00) as u16
                };
                cells.push([c(0), c(1), c(2)]);
            }
        }
        Frost { w: r.w, h: r.h, at: (r.x, r.y), cells }
    }
}

fn half(n: i32) -> i32 {
    (n + 1) / 2
}

/// Glass that is ready to be drawn. Nothing in it is sharp, so one value stands for four pixels, but a fine one: ordered noise
/// in the drawing keeps dark gradients free of bands.
#[derive(Default)]
pub struct Frost {
    pub w: i32,
    pub h: i32,
    at: (i32, i32),
    cells: Vec<[u16; 3]>,
}

impl Frost {
    /// Nothing yet, but as wide as it will be.
    pub fn empty(w: i32) -> Frost {
        Frost { w, ..Default::default() }
    }

    /// Sets another piece below, which has to begin on an even line.
    pub fn extend(&mut self, more: Frost) {
        if self.h == 0 {
            self.at = more.at;
        }
        self.cells.extend(more.cells);
        self.h += more.h;
    }

    fn pixel(&self, x: i32, y: i32) -> u32 {
        let noise = NOISE[((y + self.at.1) as usize & 7) * 8 + ((x + self.at.0) as usize & 7)];
        let c = self.cells[((y >> 1) * half(self.w) + (x >> 1)) as usize].map(|v| (v as u32 + noise) >> 8);
        0xff000000 | c[0] << 16 | c[1] << 8 | c[2]
    }
}

/// A sheet of glass, lit from above: frosted wallpaper, a sheen along the top and a bright upper edge.
pub fn pane(c: &mut Canvas, r: Rect, radius: f32, frost: &Frost, ox: i32, oy: i32, k: f32) {
    let white = |a: u8| Color { a, ..Color::rgb(255, 255, 255) };
    c.fill_with(r, radius, |x, y| frost.pixel(x - ox, y - oy));
    c.outline(r, radius, k.round().max(1.0) as i32, white(52), white(16));
}

/// An 8 x 8 Bayer matrix scaled to one output step.
const NOISE: [u32; 64] = {
    let order = [
        0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26, 12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62,
        30, 54, 22, 3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25, 15, 47, 7, 39, 13, 45, 5, 37, 63, 31,
        55, 23, 61, 29, 53, 21,
    ];
    let mut out = [0; 64];
    let mut i = 0;
    while i < 64 {
        out[i] = order[i] * 4;
        i += 1;
    }
    out
};

/// Blurs and saturates a small BGRA picture into the map file's layout. Runs in the helper.
pub fn prepare(bgra: &[u8]) -> Vec<u8> {
    let mut ch: [Vec<f32>; 3] = [2, 1, 0].map(|c| bgra.as_chunks::<4>().0.iter().map(|p| p[c] as f32).collect());
    for plane in &mut ch {
        for _ in 0..3 {
            *plane = blur(plane, MAP_W, MAP_H, 5);
        }
    }
    let mut out = Vec::with_capacity(MAP_W * MAP_H * 6);
    for i in 0..MAP_W * MAP_H {
        let p = [ch[0][i], ch[1][i], ch[2][i]];
        let grey = p[0] * 0.3 + p[1] * 0.59 + p[2] * 0.11;
        for v in p {
            let v = (grey + (v - grey) * 1.35).clamp(0.0, 255.0);
            out.extend_from_slice(&((v * 256.0) as u16).to_le_bytes());
        }
    }
    out
}

fn blur(src: &[f32], w: usize, h: usize, r: i32) -> Vec<f32> {
    let pass = |src: &[f32], across: bool| -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                (-r..=r)
                    .map(|d| {
                        let (x, y) = if across { (x + d, y) } else { (x, y + d) };
                        src[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize]
                    })
                    .sum::<f32>()
                    / (2 * r + 1) as f32
            })
            .collect()
    };
    pass(&pass(src, true), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_blur_is_reversible_and_does_not_accumulate() {
        let mut wall = Wall::plain(Color::rgb(30, 67, 110));
        wall.map[0] = [0; 3];
        let first = |wall: &Wall| wall.frost(Rect::new(0, 0, 4, 4), (160, 90), Color::default(), 1., 0, 40).pixel(0, 0);
        let default = first(&wall);
        wall.soften(7);
        let softer = first(&wall);
        assert_ne!(softer, default);
        wall.soften(24);
        wall.soften(7);
        assert_eq!(first(&wall), softer);
        wall.soften(0);
        assert_eq!(first(&wall), default);
        assert!(wall.softened.is_none());
    }
}
