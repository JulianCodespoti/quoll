//! The name of every monitor, written on it for a moment, to tell which is which.

use super::*;

pub struct Plate {
    surface: Surface,
    open: Glide,
    until: Instant,
}

const STAY: Duration = Duration::from_millis(2200);

impl App {
    pub(super) fn show_names(&mut self) {
        self.names.clear();
        for (area, name) in crate::displays::names() {
            let Some(bar) = self.bars.iter().position(|b| (b.area.x, b.area.y) == (area.x, area.y)) else { continue };
            let k = self.on(bar);
            let (area, m) = (self.bars[bar].area, (40.0 * k) as i32);
            let big = self.kit.fonts.line(&name, Style::new(30.0 * k, 600, false));
            let small = self.kit.fonts.line(&format!("{} \u{d7} {}", area.w, area.h), Style::new(14.0 * k, 500, true));
            let (w, h) = (big.width.max(small.width) as i32 + (72.0 * k) as i32, (112.0 * k) as i32);
            let r = Rect::new((area.w - w) / 2, (area.h - h) / 2, w, h);
            let mut surface = Surface::new(Id::Tag, r.shift(area.x, area.y).grow(m), true);
            let t = &self.script.theme;
            let frost =
                self.bars[bar].wall.frost(r, (area.w, area.h), t.color("panel"), t.number("panel_light"), r.y, h);
            let at = Rect::new(m, m, w, h);
            let mut c = surface.canvas();
            c.shadow(at.shift(0, (6.0 * k) as i32), 12.0 * k, 0.5);
            glass::pane(&mut c, at, 28.0 * k, &frost, m, m, k);
            let mid = |l: &crate::text::Line| at.x as f32 + (w as f32 - l.width) / 2.0;
            self.kit.fonts.draw(&mut c, &big, mid(&big), at.y as f32 + 22.0 * k, t.color("text"));
            self.kit.fonts.draw(&mut c, &small, mid(&small), at.y as f32 + 68.0 * k, t.color("dim"));
            let mut open = Glide::still(0.0);
            open.go(1.0, 160.0);
            surface.alpha = 0;
            surface.present(Rect::new(0, 0, w + 2 * m, h + 2 * m));
            self.names.push(Plate { surface, open, until: Instant::now() + STAY });
        }
        unsafe { SetTimer(Some(self.host), 12, STAY.as_millis() as u32 + 20, None) };
    }

    pub(super) fn names_frame(&mut self) -> bool {
        let mut moving = false;
        self.names.retain_mut(|p| {
            if Instant::now() >= p.until {
                p.open.go(0.0, 260.0);
                if !p.open.moving() {
                    return false;
                }
            }
            if p.open.moving() || p.surface.alpha != (p.open.to * 255.0) as u8 {
                p.surface.alpha = (p.open.now() * 255.0) as u8;
                p.surface.present(Rect::new(0, 0, 1, 1));
                moving = true;
            }
            true
        });
        moving
    }
}
