//! Something carried by the mouse, such as a file, a tab or a window, on its way over the bar and the dock. Neither hears of the mouse
//! then, for it belongs to the program the thing comes from. So they are told, and whatever it rests on opens.

use super::*;

pub struct Carry {
    over: Option<Id>,
    /// What it lies on, and since when; nothing more happens there once it has opened.
    on: Option<(Id, usize, usize)>,
    since: Instant,
    open: bool,
}

const TIMER: usize = 11;
const REST: Duration = Duration::from_millis(450);

impl App {
    /// The mouse begins or ends to carry something.
    pub(super) fn carry(&mut self, on: bool) {
        if on == self.carry.is_some() {
            return;
        }
        if on {
            self.carry = Some(Carry { over: None, on: None, since: Instant::now(), open: false });
            unsafe { SetTimer(Some(self.host), TIMER, 40, None) };
        } else {
            let _ = unsafe { KillTimer(Some(self.host), TIMER) };
            if let Some(id) = self.carry.take().and_then(|c| c.over) {
                self.point(id, None);
            }
        }
    }

    /// Where it is now.
    pub(super) fn carried(&mut self) {
        // A window has nothing to look for in the dock. Taken by Alt, Windows does not know of the button.
        let window = self.wm.as_ref().is_some_and(|w| w.moves().is_some());
        if !window && !wnd::held() {
            // Nobody has said so, but it cannot be carried without a button.
            self.wm.iter_mut().for_each(Wm::put_down);
            return self.carry(false);
        }
        let p = wnd::pointer();
        let here = win::own(wnd::hwnd(wnd::at(p)), p)
            .filter(|(id, ..)| matches!(id, Id::Bar(_)) || !window && matches!(id, Id::Dock(_) | Id::Edge(_)));
        let Some(was) = self.carry.as_ref().map(|c| c.over) else { return };
        if let Some(id) = was.filter(|w| here.is_none_or(|h| h.0 != *w)) {
            self.point(id, None);
        }
        let mut on = None;
        if let Some((id, x, y)) = here {
            self.point(id, Some((x, y)));
            on = match id {
                Id::Dock(v) => self.dock.over(v as usize, x + self.dock.left(v as usize)).map(|i| (id, i, 0)),
                _ => self
                    .target(id, x, y)
                    .filter(|(_, slot, hit)| self.slots[*slot].live.scene.hits.get(*hit).is_some_and(|h| h.carry)),
            };
        }
        let c = self.carry.as_mut().unwrap();
        c.over = here.map(|h| h.0);
        if c.on != on {
            (c.on, c.since, c.open) = (on, Instant::now(), false);
        }
        let Some((id, i, hit)) = on.filter(|_| !c.open && c.since.elapsed() >= REST) else { return };
        c.open = true;
        if let Id::Dock(_) = id {
            if let Some(w) = &mut self.wm {
                if let Some(k) = dock::choose(&self.dock.items[i].windows, w) {
                    w.take(k, false);
                }
            }
        } else if let Some(f) = self.slots[i].live.scene.hits.get(hit).and_then(|h| h.click.clone()) {
            // As with a click, the monitor of this bar is the one that is meant.
            self.wm.iter_mut().for_each(Wm::attend);
            self.call(i, &f, 0.0);
        }
    }
}
