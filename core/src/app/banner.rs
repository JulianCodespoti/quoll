//! Notifications that come in: a card in the corner for a few seconds, and the list for the widget.

use super::*;
use crate::notices::{HINT, MOST, OURS, WAITING, dismiss, fresh, look_again};
use crate::script::Banner;
use std::collections::HashSet;

pub struct News {
    pub look: Banner,
    list: Vec<Notice>,
    hint: Option<Notice>,
    /// Those there have been; nothing until Windows' own list was read once.
    known: Option<HashSet<u32>>,
    /// On show, the newest first, and until when.
    up: Vec<(u32, Instant)>,
    pub(super) card: Option<Panel>,
    /// The window of the last card, hidden.
    spare: Option<Surface>,
    held: bool,
    /// Where the pointer was when the card came up. It means nothing there until it moves.
    rest: Option<(i32, i32)>,
    /// Those that came in and have been neither looked at nor dealt with.
    unseen: HashSet<u32>,
    /// The list is open.
    reading: bool,
    /// Nothing is shown until the user wants it again.
    quiet: bool,
    /// Apps whose notifications only go to the list.
    muted: Vec<String>,
    pressed: Option<usize>,
}

const FILE: &str = "muted.txt";
const QUIET: &str = "quiet.txt";
/// More than this at once is a crowd.
const ROOM: usize = 3;

impl News {
    pub fn new(look: Banner) -> News {
        let muted =
            std::fs::read_to_string(helper::cache().join(FILE)).unwrap_or_default().lines().map(String::from).collect();
        News {
            look,
            list: Vec::new(),
            hint: None,
            known: None,
            up: Vec::new(),
            card: None,
            spare: None,
            held: false,
            rest: None,
            unseen: HashSet::new(),
            reading: false,
            quiet: helper::cache().join(QUIET).exists(),
            muted,
            pressed: None,
        }
    }

    pub fn close(&mut self) {
        self.up.clear();
        self.card = None;
    }
}

impl App {
    /// The list as Windows has it now.
    pub(super) fn hear(&mut self, list: Vec<Notice>) {
        let first = self.news.known.is_none();
        let new = fresh(&list, self.news.known.get_or_insert_default());
        self.news.list = list;
        // Only now: one that is let in because another has gone is not new.
        self.news.list.truncate(MOST);
        let time = Duration::from_secs_f32(self.news.look.time);
        for n in new.iter().rev().filter(|n| !first || n.id >= OURS) {
            // What comes while the list is open appears there.
            if self.news.muted.contains(&n.app) || self.news.reading {
                continue;
            }
            self.news.unseen.insert(n.id);
            // Not over a game, nor over a film. What the shell itself has to say was asked for, and may come beside a game.
            if self.gaming && n.id < OURS || self.free().is_none() || self.news.quiet && n.id < OURS {
                continue;
            }
            self.news.up.insert(0, (n.id, Instant::now() + time));
        }
        let there: HashSet<u32> = self.news.list.iter().map(|n| n.id).collect();
        self.news.up.retain(|u| u.0 == HINT || there.contains(&u.0));
        self.news.unseen.retain(|u| there.contains(u));
        self.news.up.truncate(ROOM);
        self.tell_news();
        self.fill_banner();
    }

    /// The monitor for a card: the one in use, or another when a window covers all of that. A bar that is switched off says
    /// nothing about it.
    fn free(&self) -> Option<usize> {
        let covered = |b: usize| self.wm.as_ref().is_some_and(|w| w.covered(self.monitor_of(b)));
        std::iter::once(self.here()).chain(0..self.bars.len()).find(|b| !covered(*b))
    }

    pub(super) fn hint(&mut self, n: Notice) {
        if self.gaming || self.free().is_none() {
            return;
        }
        self.news.hint = Some(n);
        self.news.up.retain(|u| u.0 != HINT);
        self.news.up.insert(0, (HINT, Instant::now() + Duration::from_millis(2500)));
        self.fill_banner();
    }

    /// Notes whether the list is open. The bell stays above it, and what was new has been seen once it closes.
    pub(super) fn heed_list(&mut self) {
        let open = self
            .panel
            .as_ref()
            .is_some_and(|p| !p.closing && self.slots.get(p.slot).is_some_and(|s| s.widget.name == "notices"));
        if open == self.news.reading {
            return;
        }
        self.news.reading = open;
        if open {
            look_again();
            self.news.up.retain(|u| u.0 == HINT);
            self.fill_banner();
        } else if !self.news.unseen.is_empty() {
            self.news.unseen.clear();
            self.tell_news();
        }
    }

    fn picture_of(&self, n: &Notice) -> Value {
        let by_id = (!n.app_id.is_empty()).then(|| self.catalog.of("", Some(&n.app_id))).flatten();
        by_id.or_else(|| self.catalog.named(&n.app)).map_or(Value::Nil, |i| format!("app:{i}").into())
    }

    fn value(&self, n: &Notice) -> Value {
        Value::Map(vec![
            ("id".into(), (n.id as f64).into()),
            ("app".into(), n.app.clone().into()),
            ("title".into(), n.title.clone().into()),
            ("body".into(), n.body.clone().into()),
            ("at".into(), n.at.floor().into()),
            ("icon".into(), self.picture_of(n)),
            ("ours".into(), (n.id >= OURS).into()),
        ])
    }

    pub(super) fn tell_news(&mut self) {
        WAITING.store(!self.news.unseen.is_empty(), std::sync::atomic::Ordering::Relaxed);
        let list = Value::List(self.news.list.iter().map(|n| self.value(n)).collect());
        let muted = Value::List(self.news.muted.iter().map(|m| m.clone().into()).collect());
        let changed: BTreeSet<usize> = hub::deliver(
            "notices",
            vec![
                ("list", list),
                ("unseen", (self.news.unseen.len() as f64).into()),
                ("quiet", self.news.quiet.into()),
                ("muted", muted),
            ],
        )
        .into_iter()
        .collect();
        self.refresh(&changed);
    }

    pub(super) fn notice_command(&mut self, what: &str, id: f64) {
        let id = id as u32;
        if id == HINT {
            self.news.up.retain(|u| u.0 != HINT);
            return self.fill_banner();
        }
        let one = self.news.list.iter().find(|n| n.id == id).cloned();
        match what {
            "quiet" => {
                // It stays so after a restart.
                self.news.quiet = !self.news.quiet;
                if self.panel.is_none() {
                    // From search nothing else would show it.
                    let (title, body) = if self.news.quiet {
                        ("Do not disturb is on", "Messages wait in the list, without a card.")
                    } else {
                        ("Do not disturb is off", "Messages come up as cards again.")
                    };
                    crate::notices::hint(title, body);
                }
                let _ = if self.news.quiet {
                    helper::keep(QUIET, b"")
                } else {
                    std::fs::remove_file(helper::cache().join(QUIET))
                };
            }
            "clear" => {
                self.news.unseen.clear();
                return dismiss(None);
            }
            "dismiss" => return dismiss(Some(id)),
            "mute" => {
                let Some(app) = one.map(|n| n.app) else { return };
                match self.news.muted.iter().position(|m| *m == app) {
                    Some(i) => drop(self.news.muted.remove(i)),
                    None => self.news.muted.push(app),
                }
                let _ =
                    helper::keep(FILE, self.news.muted.iter().map(|m| format!("{m}\n")).collect::<String>().as_bytes());
            }
            "open" => {
                if let Some(n) = one {
                    self.open_sender(&n);
                    dismiss(Some(id));
                }
            }
            _ => eprintln!("unknown notice action \"{what}\""),
        }
        self.tell_news();
    }

    /// Goes to the app a notification came from: to its window, or it is started.
    fn open_sender(&mut self, n: &Notice) {
        self.close_panel();
        if n.id >= OURS {
            return;
        }
        let app = (!n.app_id.is_empty())
            .then(|| self.catalog.of("", Some(&n.app_id)))
            .flatten()
            .or_else(|| self.catalog.named(&n.app));
        let window = self.wm.as_ref().and_then(|w| {
            let own = |v: &wm::Win| {
                v.id.as_deref() == Some(n.app_id.as_str())
                    || app.is_some_and(|a| self.catalog.of(&v.app, v.id.as_deref()) == Some(a))
            };
            w.latest(own)
        });
        match (window, app) {
            (Some(k), _) => self.wm.as_mut().unwrap().take(k, true),
            (None, Some(a)) => helper::open(&Catalog::target(&self.catalog.apps[a].id.clone())),
            _ => {}
        }
    }

    /// Runs the card's view for what is on show now.
    fn fill_banner(&mut self) {
        let shown: Vec<Value> = self
            .news
            .up
            .iter()
            .filter_map(|u| self.news.list.iter().chain(&self.news.hint).find(|n| n.id == u.0))
            .map(|n| self.value(n))
            .collect();
        if shown.is_empty() || self.mode == Mode::Memory && self.news.up.is_empty() {
            if let Some(p) = self.news.card.as_mut().filter(|p| !p.closing) {
                p.closing = true;
                p.open.go(0.0, 160.0);
            }
            return;
        }
        let bar = self.news.card.as_ref().filter(|p| !p.closing).map_or(self.free().unwrap_or(self.here()), |p| p.bar);
        let k = self.on(bar);
        let width = self.news.look.view.panel_width;
        let tree = match self.script.panel(&mut self.news.look.view, Value::List(shown), bar + 1) {
            Ok(Some(t)) => t,
            Ok(None) => return,
            Err(e) => return eprintln!("{e}"),
        };
        let mut e = tree;
        e.width = Some(width);
        let (w, h) = self.kit.measure(&e, width * k);
        let scene = self.kit.scene("banner", &e, w, h);
        let edge = (self.script.theme.number("bar_margin") * k) as i32;
        let mut place =
            Rect::new(self.bars[bar].area.w - edge - scene.w, self.panel_top(bar, scene.h), scene.w, scene.h);
        // An open panel is what the user is busy with; the card stands beside it.
        if let Some(p) = self
            .panel
            .as_ref()
            .filter(|p| !p.closing && p.bar == bar && p.above.is_none() && !p.place.cut(place).empty())
        {
            let left = p.place.x - (8.0 * k) as i32 - place.w;
            if left >= edge {
                place.x = left;
            } else {
                place.y = if self.script.theme.bottom {
                    p.place.y - place.h - (8.0 * k) as i32
                } else {
                    p.place.bottom() + (8.0 * k) as i32
                };
            }
        }
        if let Some(p) = self.news.card.as_mut().filter(|p| !p.closing) {
            p.live.show(scene, true, None, k);
            if p.place != place {
                let stand = p.leave_for(place);
                let (frost, left) = (self.frost_panel(bar, stand, place.y), self.origin(bar).0);
                self.news.card.as_mut().unwrap().stand(stand, frost, left, k);
            }
            return;
        }
        let m = (MARGIN * k) as i32;
        let (ox, oy) = self.origin(bar);
        let frost = self.frost_panel(bar, place, place.y);
        let r = place.grow(m).shift(ox, oy);
        let old = self.news.card.take().map(|p| p.surface).or(self.news.spare.take());
        let surface = old.map_or_else(|| Surface::new(Id::Banner, r, self.mode != Mode::Memory), |s| s.wake(r));
        let mut open = Glide::still(0.2);
        open.go(1.0, 260.0);
        let mut live = Live::default();
        live.show(scene, false, None, k);
        self.news.rest = Some(wnd::pointer());
        self.news.card = Some(Panel {
            slot: NOWHERE,
            bar,
            about: Value::Nil,
            above: None,
            surface,
            live,
            frost,
            place,
            from: place,
            way: Glide::still(1.0),
            stand: place,
            drawn: Rect::default(),
            stale: true,
            open,
            closing: false,
        });
    }

    /// A panel has opened, grown or closed.
    pub(super) fn make_way(&mut self) {
        if self.news.card.as_ref().is_some_and(|p| !p.closing) {
            self.fill_banner();
        }
    }

    /// One step of the card. True while something moves.
    pub(super) fn banner_frame(&mut self) -> bool {
        let Some(p) = &self.news.card else { return false };
        // A panel in the same corner is what the user looks at; the card waits below it.
        if p.closing && !p.open.moving() {
            self.news.spare = self.news.card.take().map(|p| p.surface.rest());
            return false;
        }
        let k = self.on(p.bar);
        let p = self.news.card.as_ref().unwrap();
        let top = self.origin(p.bar).1;
        if !p.way.moving() && p.stand != p.place && p.drawn.w == p.place.w && p.drawn.h == p.place.h {
            let (bar, place) = (p.bar, p.place);
            let (frost, left) = (self.frost_panel(bar, place, place.y), self.origin(bar).0);
            self.news.card.as_mut().unwrap().stand(place, frost, left, k);
        }
        let p = self.news.card.as_mut().unwrap();
        let fading = p.open.moving() || p.surface.alpha != (p.open.to * 255.0) as u8;
        let (dirty, busy) = p.paint(&mut self.kit, &self.script.theme);
        if fading || !dirty.empty() {
            p.present(k, top, dirty);
        }
        if !self.news.up.is_empty() {
            // Wakes the shell when the next one has had its time.
            let next = self.news.up.iter().map(|u| u.1).min().unwrap().saturating_duration_since(Instant::now());
            unsafe { SetTimer(Some(self.host), 5, next.as_millis().clamp(10, 60_000) as u32, None) };
        }
        fading || busy
    }

    /// What the pointer does on the card. Gives back everything that is not for it.
    pub(super) fn banner_event(&mut self, e: Event) -> Option<Event> {
        if matches!(e, Event::Timer(5)) {
            let _ = unsafe { KillTimer(Some(self.host), 5) };
            let now = Instant::now();
            if !self.news.held && self.news.up.iter().any(|u| u.1 <= now) {
                self.news.up.retain(|u| u.1 > now);
                self.fill_banner();
            }
            return None;
        }
        let (Event::Move(Id::Banner, x, y)
        | Event::Down(Id::Banner, x, y)
        | Event::Up(Id::Banner, x, y)
        | Event::Menu(Id::Banner, x, y)
        | Event::Middle(Id::Banner, x, y)) = e
        else {
            if matches!(e, Event::Leave(Id::Banner)) {
                self.news.held = false;
                let later = Instant::now() + Duration::from_secs(2);
                self.news.up.iter_mut().for_each(|u| u.1 = u.1.max(later));
                if let Some(p) = &mut self.news.card {
                    p.live.hover(None);
                    p.live.press(None);
                }
                return None;
            }
            return Some(e);
        };
        let m = (MARGIN * self.scale(self.news.card.as_ref().map_or(0, |p| p.bar))) as i32;
        let p = self.news.card.as_mut().filter(|p| !p.closing)?;
        let (x, y) = p.inside(x, y, m);
        let hit = p.live.scene.hit(x, y, |h| h.click.is_some());
        let mut run = None;
        match e {
            // It came up below a pointer that rests, and Windows speaks of that as well.
            Event::Move(..) if self.news.rest == Some(wnd::pointer()) => {}
            Event::Move(..) => {
                self.news.rest = None;
                self.news.held = Rect::new(0, 0, p.live.scene.w, p.live.scene.h).has(x, y);
                p.live.hover(hit);
            }
            Event::Down(..) => {
                self.news.pressed = hit;
                p.live.press(hit);
            }
            Event::Up(..) => {
                p.live.press(None);
                run = hit
                    .filter(|h| self.news.pressed.take() == Some(*h))
                    .and_then(|h| p.live.scene.hits[h].click.clone());
            }
            _ => run = p.live.scene.hit(x, y, |h| h.menu.is_some()).and_then(|h| p.live.scene.hits[h].menu.clone()),
        }
        if let Some(f) = run {
            self.news.held = false;
            self.run_lua("banner.lua", &f, 0.0);
            self.refresh(&hub::assumed());
        }
        None
    }

    /// For previews: some notifications as if they had just come in.
    pub fn pretend_news(&mut self) {
        let one = |id: u32, app: &str, title: &str, body: &str| Notice {
            id,
            app: app.into(),
            app_id: String::new(),
            title: title.into(),
            body: body.into(),
            at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64()
                - id as f64 * 170.0,
        };
        self.news.known = Some(HashSet::new());
        self.hear(vec![
            one(1, "Mail", "Ada Lovelace", "The new numbers are in. Shall we look at them at three?"),
            one(OURS + 1, "Tileshell", "Timer", "The tea is ready."),
            one(3, "Microsoft Edge", "Download finished", "field-notes.zip"),
        ]);
    }
}
