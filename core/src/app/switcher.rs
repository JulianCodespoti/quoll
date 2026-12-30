//! Tab walks a snapshot. The desk hears nothing until the modifier comes up.

use super::switch_strip::Strip;
use super::*;

pub(super) const TIMER: usize = 13;
const DELAY: u32 = 150;

pub(super) struct Switcher {
    order: Vec<Key>,
    pick: usize,
    // Pick the monitor on the first Tab, before the strip's delay.
    origin: i32,
    strip: Option<Strip>,
}

impl Switcher {
    fn choose(order: Vec<Key>, focus: Option<Key>, origin: i32, back: bool) -> Option<Self> {
        let first = *order.first()?;
        let here = Some(first) == focus;
        if here && order.len() == 1 {
            return None;
        }
        let pick = if back { order.len() - 1 } else { usize::from(here) };
        Some(Self { order, pick, origin, strip: None })
    }

    fn step(&mut self, back: bool) {
        let n = self.order.len();
        self.pick = (self.pick + if back { n - 1 } else { 1 }) % n;
    }

    // Keep the same window highlighted. If it went away, pick the next surviving one, wrapping at the end.
    fn prune(&mut self, mut keep: impl FnMut(Key) -> bool) {
        let mut before = self.pick;
        self.order.retain(|&k| {
            let stays = keep(k);
            if before > 0 {
                before -= 1;
                self.pick -= usize::from(!stays);
            }
            stays
        });
        if self.pick == self.order.len() {
            self.pick = 0;
        }
    }
}

/// Other bindings of these commands are single steps, just as when chosen from search.
pub(super) fn binding(code: u32, run: &Run) -> Option<u32> {
    let Run::Wm(line) = run else { return None };
    let chord = code & !keys::SHIFT;
    if chord != (keys::SUPER | VK_TAB.0 as u32) && chord != (keys::ALT | VK_TAB.0 as u32) {
        return None;
    }
    match line.as_str() {
        "switch next" => Some(keys::SWITCH_NEXT as u32),
        "switch previous" => Some(keys::SWITCH_PREVIOUS as u32),
        _ => None,
    }
}

impl App {
    fn recent(&self, back: bool) -> Option<Switcher> {
        let wm = self.wm.as_ref()?;
        let desk = wm.desk();
        let origin = desk.monitors().get(wm.command_monitor())?.id();
        let mut order = desk.recent();
        order.retain(|&k| wnd::alive(k) && !wnd::hung(k));
        Switcher::choose(order, desk.focus(), origin, back)
    }

    pub(super) fn switch_once(&mut self, back: bool) {
        if let Some(s) = self.recent(back) {
            self.wm.as_mut().unwrap().switch_to(s.order[s.pick]);
        }
    }

    pub(super) fn cycle(&mut self, back: bool) {
        if let Some(s) = &mut self.switcher {
            s.step(back);
            if s.strip.is_some() {
                self.show_switcher();
            }
        } else if let Some(s) = self.recent(back) {
            // Super may have warmed up a workspace animation. No workspace moves while we choose.
            self.wm.as_mut().unwrap().rest();
            self.switcher = Some(s);
            unsafe { SetTimer(Some(self.host), TIMER, DELAY, None) };
        }
    }

    pub(super) fn show_switcher(&mut self) {
        let Some(mut s) = self.switcher.take() else { return };
        if s.strip.is_none() {
            let _ = unsafe { KillTimer(Some(self.host), TIMER) };
        }
        s.strip.get_or_insert_default().refresh(self, s.origin, &s.order, s.pick);
        self.switcher = Some(s);
    }

    /// The next picture of the strip, while something on it moves.
    pub(super) fn switcher_frame(&mut self) -> bool {
        let strip = self.switcher.as_mut().and_then(|s| s.strip.as_mut());
        strip.is_some_and(|s| s.frame(&mut self.kit.fonts, &self.script.theme))
    }

    pub(super) fn refresh_switcher(&mut self) {
        let (Some(s), Some(w)) = (&mut self.switcher, &self.wm) else { return };
        s.prune(|k| w.desk().has(k));
        if s.order.is_empty() {
            self.cancel_switcher();
        } else if let Some(strip) = &mut s.strip {
            // Display, wallpaper or theme changes can also change the glass under the list.
            strip.stale = true;
            self.show_switcher();
        }
    }

    pub(super) fn finish_switcher(&mut self, accept: bool) {
        let Some(mut s) = self.switcher.take() else { return };
        if s.strip.take().is_none() {
            let _ = unsafe { KillTimer(Some(self.host), TIMER) };
        }
        if !accept {
            return;
        }
        // A close notice can still be in the queue when Alt comes up.
        let Some(w) = &self.wm else { return };
        let (before, from) = s.order.split_at(s.pick);
        if let Some(&k) = from.iter().chain(before).find(|&&k| w.desk().has(k) && wnd::alive(k) && !wnd::hung(k)) {
            self.close_all();
            self.wm.as_mut().unwrap().switch_to(k);
        }
    }

    pub(super) fn cancel_switcher(&mut self) {
        if self.switcher.is_some() {
            keys::cancel_switch();
            self.finish_switcher(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_starts_at_the_previous_window_and_wraps_both_ways() {
        let mut s = Switcher::choose(vec![5, 3, 8], Some(5), 0, false).unwrap();
        assert_eq!(s.order[s.pick], 3);
        s.step(true);
        s.step(true);
        assert_eq!(s.order[s.pick], 8);
        s.step(false);
        assert_eq!(s.order[s.pick], 5);
        let s = Switcher::choose(vec![5, 3, 8], Some(5), 0, true).unwrap();
        assert_eq!(s.order[s.pick], 8);
        assert!(Switcher::choose(vec![5], Some(5), 0, false).is_none());
        let s = Switcher::choose(vec![5, 3], None, 0, false).unwrap();
        assert_eq!(s.order[s.pick], 5);
    }

    #[test]
    fn closing_a_window_does_not_shuffle_the_survivors() {
        let mut s = Switcher::choose(vec![7, 4, 8, 1], Some(7), 0, false).unwrap();
        s.step(false);
        s.prune(|k| k != 4);
        assert_eq!(s.order[s.pick], 8);
        s.prune(|k| k != 8);
        assert_eq!(s.order[s.pick], 1);
        s.prune(|k| k != 1);
        assert_eq!(s.order[s.pick], 7);
        s.prune(|_| false);
        assert!(s.order.get(s.pick).is_none());
    }
}
