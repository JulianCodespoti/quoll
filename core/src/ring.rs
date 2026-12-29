//! The coloured edge around the focused window: four thin strips, so that a border around a large
//! window costs a few hundred kilobytes instead of the window's whole area.

use crate::gfx::{Color, Rect};
use crate::tile::Key;
use crate::win::{Id, Surface};
use crate::wnd::hwnd;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The corner radius of windows in Windows 11, in logical pixels.
pub const CORNER: f32 = 8.0;

pub struct Ring {
    strips: Vec<Surface>,
    drawn: Option<(Rect, u8)>,
    line: i32,
    colors: (Color, Color),
    scale: f32,
}

/// How much of a pixel lies inside a rounded rectangle.
pub fn inside(px: f32, py: f32, r: Rect, radius: f32) -> f32 {
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let (dx, dy) = ((px - cx).abs() - (r.w as f32 / 2.0 - radius), (py - cy).abs() - (r.h as f32 / 2.0 - radius));
    let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - d).clamp(0.0, 1.0)
}

impl Ring {
    pub fn new(line: i32, colors: (Color, Color), windowed: bool) -> Ring {
        let strips = (0..4).map(|_| Surface::new(Id::Ring, Rect::new(0, 0, 1, 1), windowed)).collect();
        Ring { strips, drawn: None, line, colors, scale: 1.0 }
    }

    pub fn recolor(&mut self, colors: (Color, Color)) {
        if self.colors != colors {
            self.colors = colors;
            self.drawn = None;
        }
    }

    pub fn restyle(&mut self, line: i32, colors: (Color, Color)) {
        if line == 0 {
            self.hide();
        }
        self.line = line;
        self.colors = colors;
        if let Some((area, alpha)) = self.drawn.take() {
            self.show(area, alpha, self.scale);
        }
    }

    /// Draws the ring around `r`. Nothing is redrawn while only the place changes. True when anything did.
    pub fn show(&mut self, r: Rect, alpha: u8, scale: f32) -> bool {
        let same = self.drawn.is_some_and(|(d, _)| (d.w, d.h) == (r.w, r.h)) && self.scale == scale;
        if self.line == 0 || same && self.drawn == Some((r, alpha)) {
            return false;
        }
        self.scale = scale;
        for n in 0..self.strips.len() {
            self.strip(n, r, alpha, same);
        }
        self.drawn = Some((r, alpha));
        true
    }

    /// Draws one side of a ring that is about to be shown, still unseen. All four at once take a picture's time.
    pub fn prepare(&mut self, n: usize, r: Rect, scale: f32) {
        if self.line == 0 || self.drawn.is_some() || n >= self.strips.len() || n > 0 && self.scale != scale {
            return;
        }
        self.scale = scale;
        self.strip(n, r, 0, false);
        if n + 1 == self.strips.len() {
            self.drawn = Some((r, 0));
        }
    }

    fn strip(&mut self, n: usize, r: Rect, alpha: u8, same: bool) {
        let line = (self.line as f32 * self.scale).round() as i32;
        let radius = CORNER * self.scale;
        let o = r.grow(line);
        let c = line + radius.ceil() as i32 + 1;
        let p = match n {
            0 => Rect::new(o.x, o.y, o.w, c),
            1 => Rect::new(o.x, o.bottom() - c, o.w, c),
            2 => Rect::new(o.x, o.y + c, line, (o.h - 2 * c).max(1)),
            _ => Rect::new(o.right() - line, o.y + c, line, (o.h - 2 * c).max(1)),
        };
        let s = &mut self.strips[n];
        (s.x, s.y, s.alpha) = (p.x, p.y, alpha);
        if !same {
            s.resize(p.w, p.h);
            let (from, to) = self.colors;
            let canvas = s.canvas();
            for y in 0..p.h {
                for x in 0..p.w {
                    let (sx, sy) = (p.x + x, p.y + y);
                    // Between the corners only the line itself has colour.
                    let straight = p.w > 2 * c && x >= c && x < p.w - c;
                    let cover = if straight || p.w == line {
                        let edge = straight && (sy - o.y).min(o.bottom() - 1 - sy) >= line;
                        if edge { 0.0 } else { 1.0 }
                    } else {
                        let (fx, fy) = (sx as f32 + 0.5, sy as f32 + 0.5);
                        inside(fx, fy, o, radius + line as f32) * (1.0 - inside(fx, fy, r, radius))
                    };
                    canvas.px[(y * p.w + x) as usize] =
                        if cover > 0.0 { from.diagonal(to, o, sx, sy).premul((cover * 255.0) as u32) } else { 0 };
                }
            }
        }
        let part = if same { Rect::new(0, 0, 1, 1) } else { Rect::new(0, 0, p.w, p.h) };
        s.present(part);
    }

    pub fn hide(&mut self) {
        self.drawn = None;
        self.strips.iter_mut().filter(|s| s.shown()).for_each(Surface::hide);
    }

    pub fn windows(&self) -> Vec<HWND> {
        self.strips.iter().filter_map(|s| s.hwnd).collect()
    }

    /// Puts the ring right below a window, so that whatever lies over the window lies over the ring.
    pub fn below(&self, k: Key) {
        self.stack(hwnd(k));
    }

    pub fn stack(&self, under: HWND) {
        for h in self.strips.iter().filter_map(|s| s.hwnd) {
            let _ = unsafe { SetWindowPos(h, Some(under), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stationary_window_repaints_when_its_focus_color_changes() {
        let old = Color::rgb(122, 101, 214);
        let accent = Color::rgb(126, 224, 192);
        let mut ring = Ring::new(2, (old, old), false);
        let r = Rect::new(60, 60, 480, 320);
        ring.show(r, 255, 1.0);
        assert_eq!(ring.strips[0].canvas().px[240], old.premul(255));
        ring.recolor((accent, accent));
        ring.show(r, 255, 1.0);
        assert_eq!(ring.strips[0].canvas().px[240], accent.premul(255));
    }
}
