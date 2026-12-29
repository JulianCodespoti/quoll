//! Lucide icons, stroked from their path data. The file is read when an icon is first needed and only
//! the masks in use stay in memory.

use crate::gfx::Mask;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

type Point = (f32, f32);

pub struct Icons {
    file: PathBuf,
    masks: HashMap<(String, u32, bool), Option<Rc<Mask>>>,
}

impl Icons {
    pub fn new(file: PathBuf) -> Icons {
        Icons { file, masks: HashMap::new() }
    }

    /// `size` is in device pixels. `solid` fills closed shapes, for play, pause and the like.
    pub fn get(&mut self, name: &str, size: f32, solid: bool) -> Option<Rc<Mask>> {
        let key = (name.to_string(), (size * 4.0) as u32, solid);
        if let Some(m) = self.masks.get(&key) {
            return m.clone();
        }
        let text = std::fs::read_to_string(&self.file).unwrap_or_default();
        let data = text.lines().find_map(|l| l.split_once('\t').filter(|(n, _)| *n == name).map(|(_, d)| d));
        if data.is_none() {
            eprintln!("unknown icon: {name}");
        }
        let mask = data.map(|d| Rc::new(stroke(&d.split('|').flat_map(flatten).collect::<Vec<_>>(), size, solid)));
        self.masks.insert(key, mask.clone());
        mask
    }
}

/// Distance to the nearest segment; round caps and joins come for free.
fn stroke(lines: &[Vec<Point>], size: f32, solid: bool) -> Mask {
    let px = size.ceil() as i32;
    let k = size / 24.0;
    // Small icons get slightly lighter lines so they sit well beside text.
    let half = (1.0 * k).max(0.62);
    let mut cover = Vec::with_capacity((px * px) as usize);
    for y in 0..px {
        for x in 0..px {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let mut best = f32::MAX;
            let mut winding = 0;
            for l in lines {
                for s in l.windows(2) {
                    let (a, b) = ((s[0].0 * k, s[0].1 * k), (s[1].0 * k, s[1].1 * k));
                    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                    let len = vx * vx + vy * vy;
                    let t = if len > 0.0 { (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len).clamp(0.0, 1.0) } else { 0.0 };
                    best = best.min((p.0 - a.0 - t * vx).hypot(p.1 - a.1 - t * vy));
                    if (a.1 <= p.1) != (b.1 <= p.1) && a.0 + (p.1 - a.1) / vy * vx > p.0 {
                        winding += if vy > 0.0 { 1 } else { -1 };
                    }
                }
            }
            let c = if solid && winding != 0 { 1.0 } else { (half - best + 0.5).clamp(0.0, 1.0) };
            cover.push((c * 255.0).round() as u8);
        }
    }
    Mask { left: 0, top: 0, w: px, h: px, cover }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self.i < self.b.len() && (self.b[self.i].is_ascii_whitespace() || self.b[self.i] == b',') {
            self.i += 1;
        }
    }
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.b.get(self.i)?;
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }
    fn more(&mut self) -> bool {
        self.skip();
        self.b.get(self.i).is_some_and(|c| !c.is_ascii_alphabetic())
    }
    fn num(&mut self) -> f32 {
        self.skip();
        let from = self.i;
        let (mut dot, mut exp) = (false, false);
        while let Some(&c) = self.b.get(self.i) {
            let first = self.i == from;
            match c {
                b'0'..=b'9' => {}
                b'-' | b'+' if first || matches!(self.b[self.i - 1], b'e' | b'E') => {}
                b'.' if !dot && !exp => dot = true,
                b'e' | b'E' if !exp && !first => exp = true,
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.b[from..self.i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0.0)
    }
    /// Arc flags may be written without separators.
    fn flag(&mut self) -> bool {
        self.skip();
        let c = self.b.get(self.i).copied();
        self.i += 1;
        c == Some(b'1')
    }
}

/// SVG path data to polylines on the 24-unit grid. A file line may hold several paths, split by `|`.
fn flatten(d: &str) -> Vec<Vec<Point>> {
    let mut r = Reader { b: d.as_bytes(), i: 0 };
    let mut out: Vec<Vec<Point>> = Vec::new();
    let (mut p, mut start, mut ctrl): (Point, Point, Point) = Default::default();
    let mut last = b' ';
    while let Some(c) = r.command() {
        let rel = c.is_ascii_lowercase();
        let mut op = c.to_ascii_uppercase();
        loop {
            let o = if rel { p } else { (0.0, 0.0) };
            let pt = |r: &mut Reader| (o.0 + r.num(), o.1 + r.num());
            let smooth = |set: &[u8]| if set.contains(&last) { (2.0 * p.0 - ctrl.0, 2.0 * p.1 - ctrl.1) } else { p };
            match op {
                b'M' => {
                    p = pt(&mut r);
                    start = p;
                    out.push(vec![p]);
                }
                b'Z' => {
                    p = start;
                    push(&mut out, p);
                }
                b'L' => {
                    p = pt(&mut r);
                    push(&mut out, p);
                }
                b'H' => {
                    p.0 = o.0 + r.num();
                    push(&mut out, p);
                }
                b'V' => {
                    p.1 = o.1 + r.num();
                    push(&mut out, p);
                }
                b'C' | b'S' => {
                    let a = if op == b'C' { pt(&mut r) } else { smooth(b"CS") };
                    let b = pt(&mut r);
                    let e = pt(&mut r);
                    let s = p;
                    for i in 1..=12 {
                        let t = i as f32 / 12.0;
                        let u = 1.0 - t;
                        let f = |s: f32, a: f32, b: f32, e: f32| {
                            u * u * u * s + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * e
                        };
                        push(&mut out, (f(s.0, a.0, b.0, e.0), f(s.1, a.1, b.1, e.1)));
                    }
                    ctrl = b;
                    p = e;
                }
                b'Q' | b'T' => {
                    let a = if op == b'Q' { pt(&mut r) } else { smooth(b"QT") };
                    let e = pt(&mut r);
                    let s = p;
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let f = |s: f32, a: f32, e: f32| u * u * s + 2.0 * u * t * a + t * t * e;
                        push(&mut out, (f(s.0, a.0, e.0), f(s.1, a.1, e.1)));
                    }
                    ctrl = a;
                    p = e;
                }
                b'A' => {
                    let (rx, ry, turn) = (r.num(), r.num(), r.num());
                    let (large, sweep) = (r.flag(), r.flag());
                    let e = pt(&mut r);
                    arc(&mut out, p, e, rx, ry, turn.to_radians(), large, sweep);
                    p = e;
                }
                _ => return out,
            }
            last = op;
            if op == b'Z' || !r.more() {
                break;
            }
            if op == b'M' {
                op = b'L';
            }
        }
    }
    out
}

fn push(out: &mut Vec<Vec<Point>>, p: Point) {
    match out.last_mut() {
        Some(l) => l.push(p),
        None => out.push(vec![p]),
    }
}

/// Endpoint to centre form, as in the SVG specification, appendix B.2.4.
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<Vec<Point>>, s: Point, e: Point, rx: f32, ry: f32, turn: f32, large: bool, sweep: bool) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || s == e {
        return push(out, e);
    }
    let (sin, cos) = turn.sin_cos();
    let (hx, hy) = ((s.0 - e.0) / 2.0, (s.1 - e.1) / 2.0);
    let (x1, y1) = (cos * hx + sin * hy, cos * hy - sin * hx);
    let fit = (x1 / rx).powi(2) + (y1 / ry).powi(2);
    if fit > 1.0 {
        rx *= fit.sqrt();
        ry *= fit.sqrt();
    }
    let den = (rx * y1).powi(2) + (ry * x1).powi(2);
    let mut k = (((rx * ry).powi(2) - den) / den).max(0.0).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (s.0 + e.0) / 2.0, sin * cx1 + cos * cy1 + (s.1 + e.1) / 2.0);
    let from = ((y1 - cy1) / ry).atan2((x1 - cx1) / rx);
    let to = ((-y1 - cy1) / ry).atan2((-x1 - cx1) / rx);
    let mut span = to - from;
    if sweep && span < 0.0 {
        span += std::f32::consts::TAU;
    } else if !sweep && span > 0.0 {
        span -= std::f32::consts::TAU;
    }
    let n = (span.abs() * 5.0).ceil().max(2.0) as i32;
    for i in 1..=n {
        let (y, x) = (from + span * i as f32 / n as f32).sin_cos();
        push(out, (cos * rx * x - sin * ry * y + cx, sin * rx * x + cos * ry * y + cy));
    }
}
