//! A value on its way somewhere, easing out.

use std::time::Instant;

#[derive(Clone, Copy)]
pub struct Glide {
    pub from: f32,
    pub to: f32,
    start: Instant,
    pub time: f32,
}

thread_local! {
    /// Set by `motion` in theme.lua.
    static DURATION: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

pub fn calm() -> bool {
    DURATION.get() == 0.0
}

pub fn duration(ms: f32) -> f32 {
    ms * DURATION.get()
}

pub fn set_duration(by: f32) {
    DURATION.set(by);
}

impl Glide {
    pub fn still(v: f32) -> Glide {
        Glide { from: v, to: v, start: Instant::now(), time: 0.0 }
    }
    pub fn go(&mut self, to: f32, ms: f32) {
        if self.to != to {
            *self = Glide { from: self.now(), to, start: Instant::now(), time: duration(ms) };
        }
    }
    pub fn now(&self) -> f32 {
        let t = self.start.elapsed().as_secs_f32() * 1000.0;
        if calm() || t >= self.time {
            return self.to;
        }
        let left = 1.0 - t / self.time;
        self.to + (self.from - self.to) * left * left * left * left
    }
    pub fn moving(&self) -> bool {
        !calm() && self.start.elapsed().as_secs_f32() * 1000.0 < self.time
    }
}
