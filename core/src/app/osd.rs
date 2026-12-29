//! The level that shows for a moment when the volume keys are used, instead of Windows' own.

use super::*;

pub struct Osd {
    surface: Surface,
    bar: usize,
    level: Glide,
    open: Glide,
    until: Instant,
    drawn: Option<(i32, String)>,
}

const SIZE: (f32, f32) = (264.0, 52.0);
const STAY: Duration = Duration::from_millis(1300);

impl App {
    pub(super) fn show_level(&mut self) {
        let read = |f: &str| hub::peek("audio", f);
        let muted = read("muted") == Some(true.into());
        let Some(Value::Num(v)) = read("volume") else { return };
        let v = if muted { 0.0 } else { v as f32 };
        let bar = self.here();
        let k = self.scale(bar);
        let a = self.bars[bar].area;
        let (w, h) = ((SIZE.0 * k) as i32, (SIZE.1 * k) as i32);
        let m = (24.0 * k) as i32;
        let r = Rect::new(a.x + (a.w - w) / 2, a.bottom() - h - (92.0 * k) as i32, w, h).grow(m);
        let o = self.osd.get_or_insert_with(|| Osd {
            surface: Surface::new(Id::Tag, r, true),
            bar,
            level: Glide::still(v),
            open: Glide::still(0.0),
            until: Instant::now(),
            drawn: None,
        });
        (o.surface.x, o.surface.y, o.bar) = (r.x, r.y, bar);
        o.level.go(v, 140.0);
        o.open.go(1.0, 110.0);
        o.until = Instant::now() + STAY;
        unsafe { SetTimer(Some(self.host), 6, STAY.as_millis() as u32 + 20, None) };
    }

    pub(super) fn osd_frame(&mut self) -> bool {
        let Some(o) = &mut self.osd else { return false };
        if Instant::now() >= o.until {
            o.open.go(0.0, 200.0);
            if !o.open.moving() {
                self.osd = None;
                return false;
            }
        }
        let k = self.bars.get(o.bar).map_or(1.0, |b| b.scale);
        let t = &self.script.theme;
        let muted = hub::peek("audio", "muted") == Some(true.into());
        let v = o.level.now();
        let words = if muted { "Muted".to_string() } else { format!("{:.0}", o.level.to) };
        let look = ((v * 10.0) as i32, words.clone());
        let new = o.drawn.as_ref() != Some(&look);
        if new {
            let m = (24.0 * k) as i32;
            let r = Rect::new(m, m, o.surface.w - 2 * m, o.surface.h - 2 * m);
            let area = self.bars[o.bar].area;
            let at = Rect::new(o.surface.x + m - area.x, o.surface.y + m - area.y, r.w, r.h);
            let frost =
                self.bars[o.bar].wall.frost(at, (area.w, area.h), t.color("panel"), t.number("panel_light"), at.y, r.h);
            let (sw, sh) = (o.surface.w, o.surface.h);
            let mut c = o.surface.canvas();
            c.clear(Rect::new(0, 0, sw, sh));
            c.shadow(r.shift(0, (3.0 * k) as i32), 7.0 * k, 0.5);
            glass::pane(&mut c, r, r.h as f32 / 2.0, &frost, r.x, r.y, k);
            let px = |v: f32| (v * k).round() as i32;
            let name = if muted || v < 0.5 {
                "volume-x"
            } else if v < 50.0 {
                "volume-1"
            } else {
                "volume-2"
            };
            self.kit.icon(&mut c, name, false, Rect::new(r.x + px(18.0), r.y, px(20.0), r.h), t.color("text"));
            let l = self.kit.fonts.line(&words, Style::new(13.0 * k, 600, true));
            self.kit.fonts.draw(
                &mut c,
                &l,
                (r.right() - px(20.0)) as f32 - l.width,
                r.y as f32 + (r.h as f32 - l.height) / 2.0,
                t.color("text"),
            );
            let track = Rect::new(r.x + px(50.0), r.y + (r.h - px(6.0)) / 2, r.w - px(50.0 + 66.0), px(6.0));
            c.fill(track, 3.0 * k, t.color("fill_strong"));
            let full = Rect { w: (track.w as f32 * v / 100.0).round() as i32, ..track };
            if full.w >= full.h {
                c.fill_across(full, 3.0 * k, t.color("accent"), t.color("violet"));
            }
            o.drawn = Some(look);
        }
        let fading = o.open.moving();
        o.surface.alpha = (o.open.now() * 255.0) as u8;
        if new || fading {
            let (w, h) = (o.surface.w, o.surface.h);
            o.surface.present(if new { Rect::new(0, 0, w, h) } else { Rect::new(0, 0, 1, 1) });
        }
        fading || o.level.moving()
    }
}
