//! The window manager: workspaces, tiling, focus and movement, with Hyprland's behaviour.
//!
//! What should be is decided in `desk.rs` alone. This file tells the desk what has happened, from Windows' own notices, and
//! makes the real windows look like it. It polls nothing, and keeps nothing of its own about where a window belongs or who
//! has the keyboard.

use crate::desk::{Desk, Facts, Found, Go, Keyboard, Look, Monitor, New, Verdict};
pub use crate::desk::{Full, NAMES, SPECIAL};
use crate::gfx::{Color, Rect};
use crate::hub::Value;
use crate::ring::Ring;
use crate::session::{Left, Views, alike};
use crate::stage::{Path, Stage, Swatch};
use crate::tile::{Gaps, Key, Tabs, Tree};
use crate::wnd::{self, Sort};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

/// How one program's windows are treated; from `rules` in windows.lua.
#[derive(Clone, Default)]
pub struct Rule {
    pub app: String,
    pub title: String,
    pub float: Option<bool>,
    pub ignore: bool,
    pub workspace: Option<i32>,
    pub size: Option<(i32, i32)>,
    /// Popped out from the start, where it opens and as large as it does.
    pub pin: bool,
}

pub struct Settings {
    pub gaps: Gaps,
    pub tile: bool,
    pub follow_mouse: bool,
    /// Whether Windows shows the icons on the desktop.
    pub icons: bool,
    pub motion: bool,
    pub ring: (Color, Color),
    pub quiet: Color,
    pub rules: Vec<Rule>,
    /// Room kept free at the top and bottom of each monitor, in logical pixels.
    pub top: f32,
    pub bottom: f32,
}

/// A real window: what it is, and how far it has been brought to look as the desk says.
pub struct Win {
    pub app: String,
    pub id: Option<String>,
    /// Where the user sees it unless it is on its way there.
    pub at: Rect,
    /// Where the real window was last put. While the stage covers it, it may be behind.
    laid: Rect,
    hidden: bool,
    /// Whether it is minimised, and whether that was asked for and Windows has not said yet that it is so.
    small: bool,
    owed: bool,
    tries: u8,
    /// It has just come back from being minimised, and its frame may not have been the true one.
    doubt: bool,
    /// When its maximise button was last pressed.
    grown: Option<Instant>,
    /// When it was last told where to be. Its program carries that out in its own time.
    put: Instant,
    /// The workspace that is written on it, for a shell that starts after a crash.
    noted: Option<i32>,
    /// Not shown in its place yet; it grows into it.
    fresh: bool,
    /// It lies above all ordinary windows.
    lifted: bool,
    /// When Windows minimised it without being asked by us. It does so with everything on a monitor that goes.
    sunk: Option<Instant>,
    /// The size it was asked for when it was last found to be larger than that.
    probed: Rect,
    /// It came back after a restart at this moment.
    back: Option<Instant>,
}

impl Win {
    pub fn shown(&self) -> bool {
        !self.hidden && !self.small && !self.owed && !self.fresh
    }
}

enum Motion {
    None,
    Flow,
    /// A workspace leaves and another arrives; the step is in shares of the monitor's size.
    Slide {
        monitor: usize,
        step: (f32, f32),
    },
    /// Everything goes straight to its place, as the hand moves it.
    Hand,
}

struct Drag {
    key: Key,
    size: bool,
    tiled: bool,
    start: (i32, i32),
    last: (i32, i32),
    from: Rect,
    corner: (bool, bool),
    /// The gap that is held, when it is one: only this direction counts.
    seam: Option<bool>,
    /// Without Super, so that only the window that has captured the mouse knows where it is.
    bare: bool,
    /// For how many pictures the hand has been still.
    rests: usize,
    /// How everything was before, should the user think better of it.
    before: (i32, Tree, Rect),
}

/// A film has just stopped filling the screen, and the pointer lies on what was behind it. Windows takes that for the hand's doing.
struct Shed {
    film: Key,
    below: Key,
    pointer: (i32, i32),
    at: Instant,
}

pub struct Wm {
    pub set: Settings,
    desk: Desk,
    pub wins: BTreeMap<Key, Win>,
    keyboard: Keyboard,
    /// The shell's own window that is open and has the keyboard.
    holder: Option<Key>,
    /// Who has the keyboard is to be looked at again in a moment.
    pub unsure: bool,
    /// The window Windows named last as the one in front.
    named_front: Key,
    /// A while has passed since something was unsure.
    pub again: bool,
    /// How often in a row nobody was in front.
    waited: u32,
    /// Since when a window nobody sees has been in front.
    hollow: Option<Instant>,
    /// When the hand was looked at last.
    glance: Instant,
    /// When a button of the mouse has gone down somewhere outside of the shell, and on what.
    clicked: Option<(Instant, Key)>,
    /// A window has gone or been minimised since. Windows then puts another in front, also when that one was not.
    pub passing: bool,
    shed: Option<Shed>,
    /// Menus of the window in use that are open, and since when.
    menus: Vec<(Key, Instant)>,
    stages: Vec<Stage>,
    /// The windows that show the tabs of groups, in the order of `Desk::tabs`.
    strips: Vec<HWND>,
    ring: Ring,
    /// Where the window in the hand would go.
    landing: Ring,
    /// What a tile taken by its title came out of: its workspace, the layout there, and where it floats.
    lifted_from: Option<(i32, Tree, Rect)>,
    /// Where a window lay when Windows began to drag or size it.
    native_from: Rect,
    /// The windows in the gaps, two for each monitor, and what they cover now.
    seams: Vec<(HWND, Vec<Rect>)>,
    /// Hears of the mouse while a tab is dragged. Nobody ever sees it.
    grip: Option<HWND>,
    /// The ring in pieces for the stages, one for every scale in use.
    swatches: Vec<(f32, Swatch)>,
    /// Pictures since the stage opened, and whose turn it is to have its real window sized.
    beat: usize,
    /// Workspaces out of sight may have changed.
    unseen: bool,
    /// How often the order of the windows is still to be looked at, and how often it may still be put right: a program that
    /// insists on another order gets its way in the end.
    unstacked: u8,
    patience: u8,
    tried: Instant,
    /// Since when the stage stands ready for a shortcut.
    warm: Option<Instant>,
    drag: Option<Drag>,
    /// Windows that were open before the last restart and have not come back yet, and how long to wait for them.
    pub expected: Vec<Left>,
    pub until: Instant,
    /// Whether windows that have hidden themselves were floating, and where. In the tray they are gone, but they may come back.
    away: HashMap<Key, (bool, Rect)>,
    /// Where tiles that came back were.
    wants: HashMap<Key, Rect>,
    /// Where the pointer was when it was last looked at. When it is elsewhere, a hand has moved it.
    pointer: (i32, i32),
    /// Where it lay when windows last moved below it. Until a hand moves it, it means nothing that it lies on another one now.
    still: Option<(i32, i32)>,
    /// Where the hand was when it was last followed by us.
    led: Option<(i32, i32)>,
    /// What is carried out now comes from the bar, where the pointer is to stay.
    pub on_bar: bool,
    /// The program whose file, tab or text the mouse carries.
    pub carried: Option<u32>,
    /// Whose it was that was let go of last, where and when.
    dropped: Option<(u32, (i32, i32), Instant)>,
    /// The user has started something. Its window gets the keyboard also when Windows does not give it.
    expecting: Option<(Instant, i32, Vec<String>)>,
    /// Explorer has shown its taskbar.
    pub stirred: bool,
    /// When monitors last came or went.
    shaken: Option<Instant>,
    /// The user is moving or sizing a window by its own frame.
    native: Option<Key>,
    hooks: Vec<HWINEVENTHOOK>,
    watch: Option<(u32, HWINEVENTHOOK)>,
    names: Option<HWINEVENTHOOK>,
    /// A window that tabs may show has another title.
    pub renamed: bool,
    /// Set when anything a widget or the dock shows has changed.
    pub changed: bool,
}

#[derive(Debug)]
pub enum Notice {
    Front(Key),
    /// Windows lie above each other in another order.
    Order,
    /// A menu has closed.
    Menu,
    Named(Key),
    Shown(Key),
    Gone(Key),
    Small(Key, bool),
    Dragging(Key, bool),
    /// Something is carried by the mouse, such as a file or a tab. Not a window.
    Carrying(Key, bool),
    Moved(Key),
    Taskbar,
}

impl Notice {
    pub fn name(&self) -> &'static str {
        match self {
            Notice::Front(_) => "window in front",
            Notice::Order => "windows reordered",
            Notice::Menu => "menu closed",
            Notice::Named(_) => "window named",
            Notice::Shown(_) => "window shown",
            Notice::Gone(_) => "window gone",
            Notice::Small(..) => "window minimised",
            Notice::Dragging(..) => "window dragged",
            Notice::Carrying(..) => "something carried",
            Notice::Moved(_) => "window moved",
            Notice::Taskbar => "taskbar",
        }
    }
}

thread_local! {
    static NOTICES: RefCell<Vec<Notice>> = const { RefCell::new(Vec::new()) };
}

pub fn notices() -> Vec<Notice> {
    NOTICES.with_borrow_mut(std::mem::take)
}

unsafe extern "system" fn notice(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    unsafe {
        if event == EVENT_OBJECT_REORDER {
            let last = NOTICES.with_borrow(|v| matches!(v.last(), Some(Notice::Order)));
            if h == GetDesktopWindow() && !last {
                tell(Notice::Order);
            }
            return;
        }
        if matches!(event, EVENT_SYSTEM_MENUEND | EVENT_SYSTEM_MENUPOPUPEND) {
            return tell(Notice::Menu);
        }
        if object != 0 || child != 0 || h.is_invalid() {
            return;
        }
        let k = h.0 as Key;
        let top = || GetAncestor(h, GA_ROOT) == h;
        let n = match event {
            EVENT_SYSTEM_FOREGROUND => Notice::Front(k),
            EVENT_SYSTEM_MOVESIZESTART => Notice::Dragging(k, true),
            EVENT_SYSTEM_MOVESIZEEND => Notice::Dragging(k, false),
            // Whatever program it comes from, the mouse then belongs to a window that Windows makes for it.
            EVENT_SYSTEM_CAPTURESTART | EVENT_SYSTEM_CAPTUREEND if wnd::class(k) == "CLIPBRDWNDCLASS" => {
                Notice::Carrying(k, event == EVENT_SYSTEM_CAPTURESTART)
            }
            EVENT_SYSTEM_MINIMIZESTART => Notice::Small(k, true),
            EVENT_SYSTEM_MINIMIZEEND => Notice::Small(k, false),
            EVENT_OBJECT_LOCATIONCHANGE => {
                // One is enough, however many arrive at once.
                let last = NOTICES.with_borrow(|v| matches!(v.last(), Some(Notice::Moved(l)) if *l == k));
                if last || !top() {
                    return;
                }
                Notice::Moved(k)
            }
            EVENT_OBJECT_NAMECHANGE if top() => Notice::Named(k),
            EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED if top() => {
                if wnd::is_taskbar(k) {
                    Notice::Taskbar
                } else {
                    Notice::Shown(k)
                }
            }
            EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY | EVENT_OBJECT_CLOAKED => Notice::Gone(k),
            _ => return,
        };
        tell(n);
    }
}

fn tell(n: Notice) {
    let first = NOTICES.with_borrow_mut(|v| {
        v.push(n);
        v.len() == 1
    });
    if first {
        crate::win::wake();
    }
}

fn listen(from: u32, to: u32, thread: u32) -> HWINEVENTHOOK {
    unsafe { SetWinEventHook(from, to, None, Some(notice), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
}

/// Where a window can lie so that all the others stay in sight, the least way from where it wants to be. A strip as high as a
/// title is enough.
fn beside(want: Rect, others: &[Rect], work: Rect) -> Rect {
    const STRIP: i32 = 48;
    let hides = |r: &Rect| {
        others.iter().any(|o| {
            o.x > r.x - STRIP && o.y > r.y - STRIP && o.right() < r.right() + STRIP && o.bottom() < r.bottom() + STRIP
        })
    };
    if !hides(&want) {
        return want;
    }
    let ways = others.iter().flat_map(|o| {
        [
            (0, o.y + STRIP - want.y),
            (0, o.bottom() - STRIP - want.bottom()),
            (o.x + STRIP - want.x, 0),
            (o.right() - STRIP - want.right(), 0),
        ]
    });
    let fits = |r: &Rect| r.x >= work.x && r.y >= work.y && r.right() <= work.right() && r.bottom() <= work.bottom();
    ways.map(|(x, y)| (x.abs() + y.abs(), want.shift(x, y)))
        .filter(|(_, r)| fits(r) && !hides(r))
        .min_by_key(|w| w.0)
        .map_or(want, |w| w.1)
}

fn file(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

impl Settings {
    fn look(&self) -> Look {
        Look { gaps: self.gaps, top: self.top, bottom: self.bottom, tile: self.tile }
    }
}

fn found() -> Vec<Found> {
    wnd::screens().into_iter().map(|s| Found { name: s.name, area: s.area, main: s.main, scale: s.scale }).collect()
}

/// The way of the tabs above a window, which go wherever it goes.
fn strip(tabs: &[(Tabs, f32)], strips: &[HWND], p: Path) -> Option<Path> {
    let n = tabs.iter().position(|(t, _)| t.keys[t.shown] == p.key)?;
    let high = tabs[n].0.area.h;
    let above = |r: Rect| Rect::new(r.x, r.y - high, r.w, high);
    Some(Path { key: strips.get(n)?.0 as Key, from: above(p.from), to: above(p.to), ..p })
}

/// The window that carries these tabs, or the window itself.
fn carrier(tabs: &[(Tabs, f32)], strips: &[HWND], key: Key) -> Key {
    strips.iter().position(|h| h.0 as Key == key).and_then(|n| tabs.get(n)).map_or(key, |(t, _)| t.keys[t.shown])
}

impl Wm {
    /// `left` is what was open before a restart.
    pub fn new(set: Settings, left: Option<(Vec<Left>, Views)>) -> Wm {
        let (ring, landing) = (Ring::new(set.gaps.border, set.ring, true), Ring::new(3, set.ring, true));
        let desk = Desk::new(set.look());
        let mut wm = Wm {
            set,
            desk,
            wins: BTreeMap::new(),
            keyboard: Keyboard::default(),
            holder: None,
            unsure: false,
            named_front: 0,
            again: false,
            waited: 0,
            hollow: None,
            glance: Instant::now(),
            clicked: None,
            passing: false,
            shed: None,
            menus: Vec::new(),
            stages: Vec::new(),
            strips: Vec::new(),
            ring,
            landing,
            lifted_from: None,
            native_from: Rect::default(),
            seams: Vec::new(),
            grip: None,
            swatches: Vec::new(),
            beat: 0,
            unseen: true,
            unstacked: 0,
            patience: 0,
            tried: Instant::now(),
            warm: None,
            drag: None,
            expected: Vec::new(),
            until: Instant::now(),
            away: HashMap::new(),
            wants: HashMap::new(),
            pointer: wnd::pointer(),
            still: None,
            led: None,
            on_bar: false,
            carried: None,
            dropped: None,
            expecting: None,
            stirred: false,
            shaken: None,
            native: None,
            hooks: Vec::new(),
            watch: None,
            names: None,
            renamed: false,
            changed: true,
        };
        wm.hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            // Menus, the mouse belonging to someone, and windows that are moved.
            (EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .map(|(a, b)| listen(a, b, 0))
        .into();
        wm.desk.screens(found());
        wm.cut_swatches();
        if let Some((list, views)) = left {
            wm.desk.reopen(&views);
            wm.expected = list;
            wm.until = Instant::now() + Duration::from_secs(180);
        }
        // From left to right, so that windows keep roughly the order they had.
        let mut all: Vec<Key> = wnd::all();
        // What a shell before this one hid and never brought back.
        all.iter().filter(|k| wnd::noted(**k).is_some()).for_each(|k| wnd::reveal(*k));
        all.sort_by_cached_key(|k| (wnd::bounds(*k).x, wnd::bounds(*k).y));
        for k in all {
            wm.add(k, true);
        }
        let front = wnd::front();
        if wm.desk.get(front).is_some_and(|w| !w.small()) {
            wm.desk.went(front);
        } else {
            let at = wm.desk.monitors().iter().position(|m| m.main).unwrap_or(0);
            wm.desk.attend(at);
        }
        wm.arrange(Motion::Flow);
        wm
    }

    /// What should be.
    pub fn desk(&self) -> &Desk {
        &self.desk
    }

    /// The window in use, or zero.
    pub fn focused(&self) -> Key {
        self.desk.focus().unwrap_or(0)
    }

    /// Takes new settings from an edited file.
    pub fn configure(&mut self, set: Settings) {
        let ring = (set.gaps.border, set.ring) != (self.set.gaps.border, self.set.ring);
        let fit =
            (set.gaps, set.top, set.bottom, set.tile) != (self.set.gaps, self.set.top, self.set.bottom, self.set.tile);
        let quiet = set.quiet != self.set.quiet;
        self.set = set;
        if quiet {
            for &key in self.wins.keys() {
                wnd::hairline(key, Some(self.set.quiet));
            }
        }
        if ring {
            self.ring.restyle(self.set.gaps.border, self.set.ring);
            self.landing.restyle(3, self.set.ring);
            self.cut_swatches();
        }
        if fit || ring {
            self.desk.dress(self.set.look());
            self.arrange(Motion::None);
        }
    }

    /// Fits the windows into the room there is now.
    pub fn refit(&mut self) {
        self.desk.dress(self.set.look());
        self.arrange(Motion::Flow);
    }

    /// Hands every window back to Windows. With `back`, the shell may start again soon, and finds its windows by their notes.
    pub fn quit(&mut self, back: bool) {
        for h in self.hooks.drain(..).chain(self.watch.take().map(|w| w.1)).chain(self.names.take()) {
            let _ = unsafe { UnhookWinEvent(h) };
        }
        self.stages.clear();
        self.seams.drain(..).for_each(|(h, _)| drop(unsafe { DestroyWindow(h) }));
        self.wins.iter().filter(|(_, w)| w.lifted).for_each(|(k, _)| wnd::drop(*k));
        wnd::release();
        for k in self.wins.keys().filter(|_| !back) {
            wnd::note(*k, None);
        }
    }

    // ---- monitors ----

    /// Reads the monitors again.
    pub fn screens(&mut self) {
        let found = found();
        if found.is_empty() {
            return;
        }
        (self.drag, self.lifted_from) = (None, None);
        self.landing.hide();
        self.desk.screens(found);
        self.cut_swatches();
        self.shaken = Some(Instant::now());
        // Windows may have been quicker, and minimised what was on the monitor that went.
        let sunk: Vec<Key> = self
            .wins
            .iter()
            .filter(|(_, w)| w.sunk.is_some_and(|t| t.elapsed() < Duration::from_secs(5)))
            .map(|(k, _)| *k)
            .collect();
        for k in sunk {
            self.desk.unsink(k);
        }
        self.arrange(Motion::None);
        self.pointer = wnd::pointer();
    }

    fn cut_swatches(&mut self) {
        self.stages.clear();
        self.swatches.clear();
        for m in self.desk.monitors() {
            if !self.swatches.iter().any(|s| s.0 == m.scale) {
                self.swatches.push((m.scale, Swatch::new(self.set.gaps.border, self.set.ring, m.scale)));
            }
        }
        // The stages use the swatches, so they are built anew with them.
        self.stages = self
            .desk
            .monitors()
            .iter()
            .map(|m| Stage::new(m.area, self.swatches.iter().find(|s| s.0 == m.scale).map(|s| &s.1)))
            .collect();
    }

    /// Whether something covers a monitor, bar included.
    pub fn covered(&self, monitor: usize) -> bool {
        self.desk.covered(monitor)
    }

    /// Whether a monitor's workspace has windows.
    pub fn busy(&self, monitor: usize) -> bool {
        self.desk.busy(monitor)
    }

    // ---- windows come and go ----

    fn rule(&self, k: Key, app: &str) -> Rule {
        let name = file(app);
        let mut title = None;
        let hit = self.set.rules.iter().find(|r| {
            (r.app.is_empty() || name == r.app || name.strip_suffix(".exe") == Some(&r.app))
                && (r.title.is_empty() || title.get_or_insert_with(|| wnd::title(k)).contains(&r.title))
        });
        hit.cloned().unwrap_or_default()
    }

    fn add(&mut self, k: Key, starting: bool) {
        if self.wins.contains_key(&k) {
            return;
        }
        let noted = wnd::noted(k);
        let hidden = wnd::cloaked(k) != 0;
        if hidden && noted.is_none() {
            return;
        }
        let Some(sort) = wnd::sort(k) else { return };
        let app = wnd::program(k);
        let rule = self.rule(k, &app);
        if rule.ignore {
            return;
        }
        let own = wnd::covers(k);
        let small = wnd::minimised(k);
        let bounds = if small { wnd::normal(k) } else { wnd::bounds(k) };
        // Scripts told to stay out of sight open a minimised terminal. It becomes a window once someone opens it.
        if small && !starting && noted.is_none() {
            return;
        }
        let back = if noted.is_none() { self.recall(k, &app) } else { None };
        // One that the user has just asked for comes to where the user is, wherever it was before the restart. The shell and Windows are
        // still bringing back others.
        let fetched = back.is_some() && !starting && self.asked_for(&app) == Some(true) && wnd::front() == k;
        let was = self.away.remove(&k);
        let float = back.as_ref().map(|b| b.float).or(was.map(|w| w.0)).or(rule.float).unwrap_or(sort == Sort::Float);
        let bounds = was.filter(|w| w.0).map_or(bounds, |w| w.1);
        // It opens where the user is, or was when it was started. A dialog belongs to its window, and what covers a monitor to
        // that one. What floats and nobody waits for stays where its program has put it.
        let there = self.desk.under(bounds.x + bounds.w / 2, bounds.y + bounds.h / 2);
        // A tab that was pulled out of its window becomes one where it was let go of.
        let torn = self
            .dropped
            .filter(|d| {
                !starting
                    && noted.is_none()
                    && !own
                    && !small
                    && d.0 == wnd::pid(k)
                    && d.2.elapsed() < Duration::from_millis(2500)
                    && wnd::owner(k).is_none()
            })
            .map(|d| d.1);
        let back = back.filter(|_| torn.is_none());
        if torn.is_some() {
            self.dropped = None;
        }
        let owner = wnd::owner(k).and_then(|o| self.desk.get(o)).map(|o| o.place());
        let asked = self.awaited_on().and_then(|id| self.desk.monitors().iter().position(|m| m.id() == id));
        // One of an administrator cannot be moved, so it belongs to where it lies.
        let fixed = !wnd::movable(k);
        let stays = own || starting || fixed || float && asked.is_none();
        let m = torn
            .and_then(|p| self.desk.under(p.0, p.1))
            .or(there.filter(|_| stays && !small))
            .or(asked)
            .unwrap_or(self.desk.at());
        let monitor = &self.desk.monitors()[m];
        let known = noted.filter(|p| *p >= SPECIAL || self.desk.monitors().iter().any(|m| m.id() == p / 100));
        let mut place = known
            .or(owner)
            .or(torn.map(|_| monitor.front()))
            .or(rule.workspace.map(|n| monitor.slot(n)))
            .unwrap_or(monitor.front());
        let mut spot = bounds;
        let a = self.desk.work(m);
        if let (Some((w, h)), false) = (rule.size, starting) {
            spot = Rect::new(a.x + (a.w - w) / 2, a.y + (a.h - h) / 2, w, h);
        } else if float && !starting && !small && owner.is_none() && there != Some(m) {
            let (w, h) = (bounds.w.min(a.w), bounds.h.min(a.h));
            spot = Rect::new(a.x + (a.w - w) / 2, a.y + (a.h - h) / 2, w, h);
        }
        // A second one of a program that always opens in the same spot would hide the first.
        let near = |a: Rect, b: Rect| (a.x - b.x).abs() < 8 && (a.y - b.y).abs() < 8;
        while float
            && !starting
            && !small
            && !own
            && self.desk.items().any(|(_, w)| w.float() && !w.small() && w.place() == place && near(w.spot(), spot))
        {
            spot = spot.shift(32, 32);
        }
        // Neither does a larger one hide a smaller.
        if float && !starting && !small && !own {
            let floats: Vec<Rect> = self
                .desk
                .items()
                .filter(|(o, w)| {
                    Some(*o) != wnd::owner(k) && w.float() && !w.small() && !w.pinned() && w.place() == place
                })
                .map(|(_, w)| w.spot())
                .collect();
            spot = beside(spot, &floats, a);
        }
        let mut sink = false;
        if let Some(b) = &back {
            place = if fetched { place } else { self.place_of(b) };
            if float && !b.at.empty() {
                spot = b.at;
            } else if !float {
                self.wants.insert(k, b.at);
            }
            sink = b.small && !small && !fetched;
        }
        // Windows gave it the keyboard, or it is what the user is waiting for, or there is nothing else.
        let takes = !starting
            && (back.is_none() || fetched)
            && (wnd::front() == k || self.awaits() || self.desk.focus().is_none());
        if takes {
            // The pointer may lie elsewhere, and that is not the hand's doing from here on.
            (self.expecting, self.pointer) = (None, wnd::pointer());
        }
        // Asking a window for its name means waiting for its program.
        let id = if starting { wnd::app_id(k) } else { None };
        self.ask_name(k, &app);
        self.wins.insert(
            k,
            Win {
                id,
                app,
                at: bounds,
                laid: bounds,
                hidden,
                small,
                owed: false,
                tries: 0,
                doubt: false,
                grown: None,
                put: Instant::now(),
                noted: Some(place),
                fresh: !starting,
                lifted: false,
                sunk: None,
                probed: Rect::default(),
                back: back.as_ref().filter(|_| !fetched).map(|_| Instant::now()),
            },
        );
        self.desk.add(k, New { place, float, small, own, spot, owner: wnd::owner(k), takes });
        if let Some((x, y)) = torn.filter(|_| !float) {
            self.desk.drop_at(k, x, y);
        }
        if rule.pin && !starting && back.is_none() {
            self.desk.set_pinned(k, true, None);
        }
        wnd::note(k, Some(place));
        if fixed {
            self.desk.lock(k, bounds);
        }
        // Windows blends this line with nothing, so the faint white is laid over the glass colour here.
        wnd::hairline(k, Some(self.set.quiet));
        if back.is_some() {
            self.desk.relay(place, &self.wants);
        }
        if sink {
            self.desk.sink(k);
        }
        if !starting {
            self.arrange(Motion::Flow);
        }
    }

    /// What a new window was before the restart, if it was there.
    fn recall(&mut self, k: Key, app: &str) -> Option<Left> {
        if self.expected.is_empty() {
            return None;
        }
        if Instant::now() > self.until {
            self.expected.clear();
            return None;
        }
        let (name, title) = (file(app), wnd::title(k));
        // Settings and the like come up in a frame that Windows lends them, with their title.
        let mine = |l: &Left| {
            file(&l.program) == name || name == "applicationframehost.exe" && !title.is_empty() && l.title == title
        };
        // By its program alone only what comes by itself. What the user opens, or what follows long after the first
        // window of that program is back, is new.
        let settled = self
            .wins
            .values()
            .any(|w| file(&w.app) == name && w.back.is_some_and(|b| b.elapsed() > Duration::from_secs(10)));
        let loose = !self.asked_for(app).unwrap_or(self.awaits()) && !settled;
        let n = self
            .expected
            .iter()
            .position(|l| mine(l) && l.title == title)
            .or_else(|| self.expected.iter().position(|l| mine(l) && alike(&l.title, &title)))
            .or_else(|| self.expected.iter().position(mine).filter(|_| loose))?;
        Some(self.expected.remove(n))
    }

    fn place_of(&self, l: &Left) -> i32 {
        if l.slot >= SPECIAL {
            return l.slot;
        }
        let all = self.desk.monitors();
        let m = all.iter().find(|m| m.name == l.monitor).or(all.iter().find(|m| m.main)).unwrap_or(&all[0]);
        m.slot(l.slot)
    }

    /// What is open now and where, to find it again after a restart.
    pub fn leaving(&self) -> (Vec<Left>, Views) {
        let name = |place: i32| {
            self.desk.monitors().iter().find(|m| m.id() == place / 100).map(|m| m.name.clone()).unwrap_or_default()
        };
        let one = |(k, w): (Key, &crate::desk::Item)| {
            let real = &self.wins[&k];
            let special = w.place() >= SPECIAL;
            Left {
                key: real.id.clone().unwrap_or_default(),
                program: real.app.clone(),
                title: wnd::title(k),
                folder: String::new(),
                monitor: if special { String::new() } else { name(w.place()) },
                slot: if special { w.place() } else { w.place() % 100 },
                float: w.float(),
                small: w.small(),
                at: if w.float() || w.small() { w.spot() } else { real.at },
            }
        };
        // Those that have not come back are still wanted.
        let waiting = self.expected.iter().filter(|_| Instant::now() < self.until).cloned();
        (
            self.desk.items().map(one).chain(waiting).collect(),
            self.desk.monitors().iter().map(|m| (m.name.clone(), m.active())).collect(),
        )
    }

    fn gone(&mut self, k: Key) {
        // Our own hiding looks the same as a window that went; the window itself tells them apart.
        let Some(w) = self.wins.get(&k) else { return };
        let visible = wnd::alive(k) && unsafe { IsWindowVisible(wnd::hwnd(k)) }.as_bool();
        // One that is out of sight and has hidden itself on top of that, as when it closes to the tray, is gone as well.
        if w.hidden && wnd::alive(k) && (visible || wnd::outright(k)) || visible && wnd::cloaked(k) == 0 {
            return;
        }
        if w.hidden && wnd::alive(k) {
            wnd::unveil(k);
        }
        self.leaves(k);
        let lifted = self.wins.remove(&k).is_some_and(|w| w.lifted);
        (self.passing, self.unsure) = (true, true);
        self.stages.iter_mut().for_each(|s| s.part(k));
        if wnd::alive(k) {
            wnd::note(k, None);
            if lifted {
                wnd::drop(k);
            }
            self.away.extend(self.desk.get(k).map(|w| (k, (w.float(), w.spot()))));
        }
        if self.drag.as_ref().is_some_and(|d| d.key == k) {
            self.drag = None;
        }
        self.desk.remove(k);
        self.arrange(Motion::Flow);
    }

    /// Forgets windows that are gone. Windows says nothing about one whose program ended while it was out of sight.
    pub fn sweep(&mut self) {
        let dead: Vec<Key> = self.wins.keys().copied().filter(|k| !wnd::alive(*k)).collect();
        dead.into_iter().for_each(|k| self.gone(k));
        self.away.retain(|k, _| wnd::alive(*k));
    }

    pub fn handle(&mut self, n: Notice) {
        match n {
            // Who that is, is looked up afterwards, and once more in a moment: Windows sometimes speaks of it before it is so.
            Notice::Front(k) => {
                (self.named_front, self.unsure) = (k, true);
                self.true_up();
            }
            Notice::Order => {
                if self.tried.elapsed() > Duration::from_secs(1) {
                    self.patience = self.patience.max(10);
                }
                if self.patience > 0 {
                    self.unstacked = self.unstacked.max(2);
                }
            }
            Notice::Menu => self.unsure = true,
            Notice::Named(k) => self.renamed |= self.wins.get(&k).is_some_and(|w| !w.hidden),
            Notice::Shown(k) => {
                self.menu_up(k);
                self.add(k, false);
            }
            Notice::Gone(k) => self.gone(k),
            Notice::Small(k, false) if !self.wins.contains_key(&k) => self.add(k, false),
            Notice::Small(k, _) => self.sized_down(k),
            Notice::Dragging(k, start) => self.dragged(k, start),
            Notice::Carrying(k, true) => self.carried = Some(wnd::pid(k)),
            Notice::Carrying(..) => self.put_down(),
            Notice::Moved(k) => self.moved(k),
            Notice::Taskbar => {
                self.stirred = true;
                wnd::taskbar_again();
            }
        }
    }

    /// What the mouse carried has been let go of.
    pub fn put_down(&mut self) {
        // Windows says so, and the button is up; either may come first.
        if let Some(p) = self.carried.take() {
            self.dropped = Some((p, wnd::pointer(), Instant::now()));
        }
    }

    /// The window the hand has, if it is not just an edge of it. Windows itself may be the one that moves it.
    pub fn moves(&self) -> Option<Key> {
        let same = |a: Rect, b: Rect| (a.w, a.h) == (b.w, b.h) && a != b;
        let native = || self.native.filter(|k| self.lifted_from.is_some() || same(wnd::bounds(*k), self.native_from));
        self.drag.as_ref().filter(|d| !d.size && d.seam.is_none()).map(|d| d.key).or_else(native)
    }

    /// The window in use has opened a menu, or a list of suggestions. It closes as soon as another window is in use, so the pointer
    /// may slip over that without anything happening.
    fn menu_up(&mut self, k: Key) {
        // It may still grow, so how large it is counts only later.
        if self.desk.focus().is_some_and(|f| wnd::hangs_on(k, f)) {
            self.menus.push((k, Instant::now()));
            self.hold_mouse();
        }
    }

    fn menu_open(&mut self) -> bool {
        let focus = self.desk.focus();
        // Some programs leave such a window standing for good. After a while it is no menu any more.
        self.menus
            .retain(|(k, t)| focus.is_some_and(|f| wnd::hangs_on(*k, f)) && t.elapsed() < Duration::from_secs(40));
        // Near it the hand has slipped. Farther away it has gone somewhere else, and some panels stay open meanwhile.
        let (x, y) = wnd::pointer();
        let near = self.desk.under(x, y).map_or(100.0, |m| 100.0 * self.desk.monitors()[m].scale) as i32;
        self.menus.iter().any(|m| wnd::is_menu(m.0) && wnd::outer(m.0).grow(near).has(x, y))
    }

    /// The window in use goes, by its own button perhaps. The hand had come to it, not to what lies below it.
    fn leaves(&mut self, k: Key) {
        let at = wnd::pointer();
        if self.desk.focus() == Some(k) && self.wins.get(&k).is_some_and(|w| w.at.has(at.0, at.1)) {
            self.pointer = at;
        }
    }

    /// A window has been minimised or has come back from it. What counts is how it is now, not what was said.
    fn sized_down(&mut self, k: Key) {
        let Some(w) = self.wins.get_mut(&k) else { return };
        let now = wnd::minimised(k);
        if w.owed {
            // Our own doing; it is done once it is so.
            w.owed = now != w.small;
            if !now && !w.small {
                // Its frame has its real size only from now on.
                w.laid = Rect::default();
                if wnd::covers(k) {
                    // A game or a film covers its monitor again.
                    self.desk.own(k, true, wnd::bounds(k));
                    self.arrange(Motion::None);
                } else if !self.lay(k) {
                    self.arrange(Motion::None);
                }
            }
            return;
        }
        if now == w.small {
            // It may have come back while it was looked at, and a game or a film covers its monitor again.
            if !now && wnd::covers(k) {
                self.moved(k);
            }
            return;
        }
        if now && self.shaken.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            // Its monitor has gone, and it has a place on another already.
            w.laid = Rect::default();
            return wnd::restore(k);
        }
        w.small = now;
        if now {
            w.sunk = Some(Instant::now());
            self.leaves(k);
            (self.passing, self.unsure) = (true, true);
            self.desk.sink(k);
        } else {
            (w.sunk, w.laid) = (None, Rect::default());
            let app = w.app.clone();
            if file(&app) == "applicationframehost.exe" {
                // While it was minimised, Windows named only the frame it lends to such programs.
                self.ask_name(k, &app);
            }
            self.desk.rise(k);
            if wnd::covers(k) {
                self.desk.own(k, true, wnd::bounds(k));
            }
            // Whoever calls a window back wants to use it.
            self.desk.went(k);
            self.pointer = wnd::pointer();
        }
        self.arrange(Motion::Flow);
    }

    /// Programs begin and cease to fill a monitor when they like, and only the one in use is listened to all the time. So all
    /// in view are compared with what is known of them whenever another comes forward and when windows have come to rest.
    fn films_true(&mut self) {
        let wrong = |k: &Key| {
            self.desk.get(*k).is_some_and(|w| {
                !w.small()
                    && !w.locked()
                    && w.full() != Full::Screen
                    && (w.full() == Full::Own) != wnd::covers(*k)
                    && !wnd::sinking(*k)
            })
        };
        // One that was told a moment ago to be smaller may not have come to it yet.
        let late = |w: &Win| w.laid != w.at || w.put.elapsed() < Duration::from_millis(400);
        let list: Vec<Key> = self
            .wins
            .iter()
            .filter(|(k, w)| !w.hidden && !w.owed && wrong(k) && !(late(w) && wnd::covers(**k)))
            .map(|(k, _)| *k)
            .collect();
        list.into_iter().for_each(|k| self.moved(k));
    }

    /// Whether monitors have come or gone lately. For some seconds Windows then puts windows where it remembers them from.
    pub fn shaken(&self) -> bool {
        self.shaken.is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }

    /// Puts right what is not where it belongs, whoever has moved it. Windows of programs in the background are not listened to.
    pub fn true_up(&mut self) {
        self.films_true();
        if self.playing() || self.drag.is_some() || self.native.is_some() {
            return;
        }
        let shaken = self.shaken();
        let (mut astray, mut drifted) = (false, Vec::new());
        let desk = &self.desk;
        for (k, w) in self.wins.iter_mut().filter(|(k, w)| {
            !w.hidden
                && !w.small
                && !w.owed
                && w.laid == w.at
                && w.put.elapsed() > Duration::from_millis(300)
                && !wnd::sinking(**k)
        }) {
            let Some(item) = desk.get(*k).filter(|i| !i.locked() && i.full() != Full::Own) else { continue };
            let now = wnd::bounds(*k);
            if now == w.at || now.empty() {
                continue;
            }
            let refused = (now.x, now.y) == (w.at.x, w.at.y) && now.w >= w.at.w && now.h >= w.at.h;
            if !shaken && !desk.tiled(*k) && item.full() == Full::No {
                drifted.push((*k, now));
            } else if w.tries < 4 && (!refused || w.tries == 0) {
                crate::bench::trace(|| format!("{k} is at {now:?} and belongs at {:?}", w.at));
                (w.tries, w.laid, astray) = (w.tries + 1, Rect::default(), true);
            }
        }
        for (k, now) in drifted {
            let w = self.wins.get_mut(&k).unwrap();
            (w.at, w.laid) = (now, now);
            self.desk.moved(k, now);
            self.changed = true;
        }
        if astray {
            self.arrange(Motion::None);
        }
    }

    /// The focused window moved, grew or changed its state by itself.
    fn moved(&mut self, k: Key) {
        let playing = self.playing();
        let (Some(w), Some(item)) = (self.wins.get_mut(&k), self.desk.get(k)) else { return };
        // On its way to being minimised it is moved far away first, and Windows says that before it says why.
        if item.small() || self.drag.is_some() || w.hidden || wnd::sinking(k) {
            return;
        }
        if w.owed {
            // It has come back, and lies where Windows remembers it from. Nobody has moved it.
            return self.sized_down(k);
        }
        let (covers, full, now) = (wnd::covers(k), item.full(), wnd::bounds(k));
        // What covers a monitor may go to another one by itself, too.
        if (covers != (full == Full::Own) || covers && now != w.at) && full != Full::Screen {
            (w.at, w.laid) = (now, now);
            self.stages.iter_mut().for_each(|s| s.part(k));
            if !covers {
                let pointer = wnd::pointer();
                self.shed = Some(Shed { film: k, below: wnd::at(pointer), pointer, at: Instant::now() });
            }
            self.desk.own(k, covers, now);
            return self.arrange(Motion::None);
        }
        if covers {
            return;
        }
        if wnd::maximised(k) {
            // The maximise button fills the workspace, and once more gives it back. Until the program has let go of it, it is
            // still the same click.
            wnd::restore(k);
            if w.grown.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                return;
            }
            w.grown = Some(Instant::now());
            (w.at, w.laid) = (Rect::default(), Rect::default());
            self.desk.fill(k, Full::Work);
            return self.arrange(Motion::Flow);
        }
        let from = self.native_from;
        let taken = || {
            self.desk.tiled(k)
                && (now.w, now.h) == (from.w, from.h)
                && (now.x - from.x).abs().max((now.y - from.y).abs()) > 12
        };
        if self.native == Some(k) && full == Full::No && (self.desk.in_hand(k) || taken()) {
            // A tile taken by its title: like one that is dragged with Super, it leaves the layout, and the others close the gap.
            (w.at, w.laid) = (now, now);
            if self.desk.in_hand(k) {
                self.desk.carry(k, now);
            } else {
                self.lifted_from = Some((item.place(), self.desk.layout(item.place()), item.spot()));
                self.desk.lift(k, now);
            }
            self.arrange(Motion::Flow);
            let (x, y) = wnd::pointer();
            return self.show_landing(k, x, y);
        }
        if self.native == Some(k) {
            (w.at, w.laid) = (now, now);
            return self.outline();
        }
        if playing || now == w.at {
            return;
        }
        // A program may refuse to shrink; then its window hangs over the edge, as in Hyprland.
        let refused = (now.x, now.y) == (w.at.x, w.at.y) && now.w >= w.at.w && now.h >= w.at.h;
        let bound = self.desk.tiled(k) || full != Full::No;
        if bound && !refused {
            w.tries += 1;
            if w.tries < 4 {
                wnd::put(k, w.at);
            }
        } else if !bound {
            (w.at, w.laid) = (now, now);
            self.desk.moved(k, now);
            self.changed = true;
        }
        self.outline();
    }

    // ---- the keyboard ----

    /// The one place where a window is given the keyboard. `holder` is something of the shell's that is open, and has it before
    /// any window. True when the user has gone elsewhere, so that it is to be closed.
    pub fn keyboard(&mut self, holder: Option<Key>) -> bool {
        self.holder = holder;
        self.waited = if wnd::front() == 0 { self.waited } else { 0 };
        // A window nobody sees does not keep the keyboard: the one an icon's menu belonged to, or one of Explorer's that Windows
        // has picked. A program may show its window only a little after it has come forward, so there is some time.
        let front = wnd::front();
        self.hollow =
            if front == self.want().0 || !wnd::hollow(front) { None } else { self.hollow.or(Some(Instant::now())) };
        if let Some(t) = self.hollow {
            self.unsure = true;
            if t.elapsed() > Duration::from_millis(250) {
                self.hollow = None;
                self.desk.insist();
            }
        }
        if let Some((k, a)) = self.desk.focus().map(|k| (k, self.answers(k))).filter(|(k, a)| a != k) {
            crate::bench::trace(|| format!("{a} answers for {k}"));
            let go = self.desk.went(a);
            self.after(Go { still: go.slide.is_none(), ..go });
        }
        for _ in 0..4 {
            let facts = self.facts();
            let now = facts.now;
            let (want, seen) = (facts.want, self.keyboard.seen());
            let verdict = self.keyboard.judge(facts);
            if verdict != Verdict::Fine {
                crate::bench::trace(|| {
                    format!(
                        "keyboard: with {now}, named {}, before {seen}, wanted {want:?}: {verdict:?}{}",
                        self.named_front,
                        if self.clicked.is_some() { ", after a click" } else { "" }
                    )
                });
            }
            match verdict {
                Verdict::Fine => return false,
                Verdict::Give(0) => wnd::focus_nothing(),
                Verdict::Give(k) => wnd::focus(k),
                Verdict::Went(k) => {
                    self.clicked = None;
                    let at = wnd::pointer();
                    // Windows can deliver its own hover activation before our mouse event.
                    let hover = self.set.follow_mouse
                        && !facts.button
                        && !facts.held
                        && at != self.pointer
                        && self.desk.seen(k)
                        && self.hit(at) == Some(k);
                    self.pointer = at;
                    // Programs come forward when they start. After a restart that does not take the user along to their workspace.
                    if self.wins.get(&k).is_some_and(|w| w.back.is_some_and(|b| b.elapsed() < Duration::from_secs(8)))
                        && self.desk.shows(self.desk.get(k).unwrap().place()).is_none()
                    {
                        self.desk.insist();
                        continue;
                    }
                    let go = if hover { self.desk.hover(k) } else { self.desk.went(k) };
                    self.changed = true;
                    self.after(Go { still: go.slide.is_none(), ..go });
                    return holder.is_some();
                }
                Verdict::Desktop => {
                    // The monitor whose bare desktop was clicked is the one in use. Between windows the click means nothing, and
                    // the one with the bright edge goes on. The right button opens the desktop's own menu, which needs the keyboard.
                    let (x, y) = wnd::pointer();
                    self.pointer = (x, y);
                    if let Some(m) = self.desk.under(x, y) {
                        self.attend_to(m);
                    }
                    if wnd::held_right() {
                        let want = self.want();
                        self.keyboard.leave(want);
                    } else {
                        self.desk.insist();
                    }
                    if holder.is_some() {
                        return true;
                    }
                }
                Verdict::Away => return holder.is_some() && now != 0,
                Verdict::Wait => {
                    self.waited += 1;
                    self.unsure = true;
                    return false;
                }
            }
        }
        self.unsure = true;
        false
    }

    /// The window that is used when this one is: a dialog of it may have to be dealt with first.
    fn answers(&self, k: Key) -> Key {
        Some(wnd::answers(k)).filter(|a| self.desk.get(*a).is_some_and(|w| !w.small())).unwrap_or(k)
    }

    /// How long until the keyboard is looked at again. While Windows asks for a password nobody is in front, for minutes perhaps.
    pub fn moment(&self) -> u32 {
        if self.waited > 20 { 1000 } else { 40 }
    }

    /// A shortcut was pressed. What the user did last is what counts, not a click before it.
    pub fn pressed(&mut self) {
        self.clicked = None;
    }

    /// Whether the next movement of the mouse is worth knowing: nobody has moved it since windows last moved below it, or no
    /// window is in use, and then the monitor it is on is the one in use.
    pub fn waits(&self, held: bool) -> bool {
        // What is open closes when the user clicks elsewhere, but not when a program comes forward on its own.
        held || self.set.follow_mouse
            && !self.films()
            && !self.deaf()
            && (self.still.is_some() || self.guides() || self.desk.focus().is_none() && self.desk.monitors().len() > 1)
    }

    /// A game or a film is in use.
    fn films(&self) -> bool {
        self.desk.focus().and_then(|k| self.desk.get(k)).is_some_and(|w| w.full() == Full::Own)
    }

    /// A window of an administrator is in use. Windows does not tell us of the mouse then, so it follows it by itself.
    fn deaf(&self) -> bool {
        self.desk.focus().and_then(|k| self.desk.get(k)).is_some_and(|w| w.locked())
    }

    /// The scratchpad or the console is open. What lies below it is in use only when it is clicked, which Windows does not know.
    fn guides(&self) -> bool {
        !self.films() && self.desk.monitors().iter().any(|m| m.special().is_some())
    }

    /// Windows are about to move. Windows would give the keyboard to whatever comes to lie below the pointer.
    fn hold_mouse(&mut self) {
        if self.set.follow_mouse {
            wnd::follow_mouse(false);
            (self.still, self.led) = (Some(wnd::pointer()), None);
        }
    }

    /// Whether what lies below the pointer means nothing, because nobody has taken it there.
    pub fn still(&self) -> bool {
        self.drag.is_some() || self.films() || !self.deaf() && (self.still.is_some() || self.guides())
    }

    /// A hand has moved the mouse.
    pub fn touched(&mut self, held: bool, down: bool) {
        if down {
            // Windows says only afterwards whom that has put in front, and a busy program takes its time.
            let on = wnd::at(wnd::pointer());
            (self.clicked, self.unsure) = ((wnd::pid(on) != std::process::id()).then(|| (Instant::now(), on)), true);
            // No foreground change follows a click on an already focused hover target.
            if !held && self.desk.focus() == Some(on) && self.desk.get(on).is_some_and(|w| w.hovered()) {
                self.desk.went(on);
                self.arrange(Motion::None);
            }
        }
        if !down && self.still.is_none() && self.glance.elapsed() < Duration::from_millis(8) {
            // A mouse speaks up to a thousand times a second. The last word is heard in any case.
            self.unsure = true;
            return;
        }
        self.glance = Instant::now();
        // The mouse speaks before the pointer has moved. If it does so only once, it is worth another look.
        self.unsure |= self.still == Some(wnd::pointer());
        self.look(held);
    }

    /// Once the pointer has moved, the window it is on is in use, unless something of the shell's is open.
    pub fn look(&mut self, held: bool) {
        if self.drag.is_some() || self.films() {
            // A drag or a full-screen game owns the pointer.
            return;
        }
        if !held && !self.menus.is_empty() && self.menu_open() {
            return self.hold_mouse();
        }
        if held {
            // What the hand does while something of ours is open means nothing for the windows, then or later.
            self.pointer = wnd::pointer();
        }
        // With nothing in use, the monitor it is on is the one in use, and any window it comes to.
        let idle = self.desk.focus().is_none() && wnd::pointer() != self.pointer;
        if idle && !held {
            self.follow_pointer();
        }
        let now = wnd::pointer();
        let was = self.still.take_if(|at| *at != now).or(self.led.take_if(|at| *at != now));
        let guided = self.guides() && self.still.is_none() && self.led != Some(now);
        if was.is_none() && !idle && !guided {
            if self.led.take().is_some() && !self.films() && !self.deaf() {
                // The hand rests. Windows is to follow it only while it moves: else it puts the pointer in the middle of the
                // window it picks when one is closed with a key.
                self.hold_mouse();
            }
            return;
        }
        crate::bench::trace(|| format!("the hand is at {now:?}, the pointer lay at {was:?}"));
        // From here on Windows follows the mouse again. It may have come further while Windows did not, so it is looked at
        // until it rests.
        (self.led, self.unsure) = (Some(now), true);
        if self.set.follow_mouse && !held && self.drag.is_none() && !wnd::held() {
            let k = self.hit(wnd::pointer()).map_or(0, |k| self.answers(k));
            let below = self
                .desk
                .get(k)
                .is_some_and(|w| self.desk.monitors().iter().any(|m| m.special().is_some() && m.place() == w.place()));
            if self.wins.get(&k).is_some_and(|w| !w.hidden && !w.small) && self.desk.focus() != Some(k) && !below {
                self.pointer = now;
                let go = self.desk.hover(k);
                self.after(Go { still: go.slide.is_none(), ..go });
                (self.still, self.led) = (None, Some(now));
            } else if let Some(m) = self.desk.under(now.0, now.1).filter(|m| (below || k == 0) && *m != self.desk.at())
            {
                // A gap or an open scratchpad still belongs to the monitor the hand entered.
                self.pointer = now;
                self.attend_to(m);
            }
        }
    }

    fn want(&self) -> (Key, u64) {
        let (focus, wish) = self.desk.wanted();
        (self.holder.or(focus).unwrap_or(0), wish)
    }

    fn facts(&self) -> Facts {
        let (now, seen) = (wnd::front(), self.keyboard.seen());
        let want = self.want();
        if now == want.0 && now != 0 {
            // Nearly always, and nothing else matters then.
            return Facts {
                want,
                now,
                desktop: false,
                known: true,
                ours: false,
                there: true,
                passing: false,
                sure: true,
                button: false,
                held: false,
            };
        }
        // When a film stops filling the screen, the pointer comes to lie on a neighbour, and Windows gives that the keyboard.
        // Word of either may come first.
        let shrunk = self.desk.get(seen).is_some_and(|w| w.full() == Full::Own) && !wnd::covers(seen)
            || self.shed.as_ref().is_some_and(|s| {
                s.film == seen
                    && s.below == now
                    && s.pointer == wnd::pointer()
                    && s.at.elapsed() < Duration::from_millis(300)
            });
        let there = seen == 0 || wnd::in_sight(seen) || wnd::is_desktop(seen);
        // A click counts for what was clicked. Where that was a window's own button to close it, Windows picks the next one.
        let meant = |on: Key| {
            on == now
                || wnd::answers(on) == now
                || wnd::owner(on) == Some(now)
                || wnd::is_desktop(on) && wnd::is_desktop(now)
        };
        let button = self.clicked.is_some_and(|(t, on)| t.elapsed() < Duration::from_secs(1) && meant(on))
            || wnd::held() && meant(wnd::at(wnd::pointer()));
        Facts {
            want,
            now,
            desktop: wnd::is_desktop(now),
            known: self.desk.get(now).is_some_and(|w| !w.small()),
            ours: now != 0 && wnd::pid(now) == std::process::id(),
            there,
            passing: self.passing || shrunk,
            sure: self.again || self.named_front == now,
            button,
            held: self.holder.is_some(),
        }
    }

    // ---- making it so ----

    /// Where the tiles of a workspace out of sight will be when it is shown. One window that has another size goes
    /// there now, for the overview shows it. True when there are more.
    fn foresee(&mut self) -> bool {
        let mut late = Vec::new();
        for (k, r) in self.desk.later() {
            if let Some(w) = self.wins.get_mut(&k).filter(|w| w.hidden) {
                w.at = r;
                if (w.laid.w, w.laid.h) != (r.w, r.h) {
                    late.push(k);
                }
            }
        }
        if let Some(w) = late.first().and_then(|k| self.wins.get_mut(k)) {
            w.laid = w.at;
            wnd::put(late[0], w.at);
        }
        late.len() > 1
    }

    /// What a command has changed, made visible.
    fn after(&mut self, go: Go) {
        self.changed = true;
        if let Some(k) = go.close {
            self.hold_mouse();
            return wnd::close(k);
        }
        if let Some(n) = go.empty {
            return crate::notices::hint(
                ["The scratchpad is empty", "The console is empty"][n],
                ["Alt + Win + S puts the window in use there.", "Alt + Shift + ` puts the window in use there."][n],
            );
        }
        self.arrange(match go.slide {
            Some((monitor, step)) => Motion::Slide { monitor, step },
            // What is on its way goes on.
            None if go.still && !self.playing() => Motion::None,
            None => Motion::Flow,
        });
        if go.warp {
            self.warp();
        }
    }

    /// Takes the pointer along to the window in use, unless the hand is busy with the bar: it may want to go on there.
    fn warp(&mut self) {
        if !self.on_bar && self.drag.is_none() && self.moves().is_none() && self.carried.is_none() {
            crate::bench::trace(|| format!("pointer taken along from {:?}", wnd::pointer()));
            wnd::point_at(self.desk.focus().map_or(self.desk.here().area, |k| self.desk.rect(k)));
        }
        self.pointer = wnd::pointer();
        self.still = self.still.map(|_| self.pointer);
    }

    /// Brings every window to where the desk has it.
    fn arrange(&mut self, motion: Motion) {
        self.changed = true;
        crate::bench::trace(|| format!("arrange for {:?} on monitor {}", self.desk.focus(), self.desk.at() + 1));
        self.hold_mouse();
        if let Some(k) = self.moves() {
            self.desk.along(k);
        }
        let plan = self.desk.plan();
        let held = self.drag.as_ref().map(|d| d.key).or(self.native.filter(|k| self.desk.in_hand(*k)));
        // One that comes back from being minimised has no picture until it does.
        for (k, item) in self.desk.items() {
            let w = self.wins.get_mut(&k).unwrap();
            if w.small != item.small() {
                (w.small, w.owed, w.sunk) = (item.small(), true, None);
                if w.small {
                    wnd::minimise(k);
                } else {
                    w.laid = Rect::default();
                    (w.fresh, w.doubt) = (true, true);
                    wnd::restore(k);
                }
            }
        }
        let moving = held.is_some() || self.set.motion && !matches!(motion, Motion::None);
        let time = |t: f32| {
            if self.set.motion && !matches!(motion, Motion::Hand | Motion::None) {
                crate::glide::duration(t)
            } else {
                0.0
            }
        };
        let order: HashMap<Key, usize> = self.desk.stack().into_iter().enumerate().map(|(i, s)| (s.0, i + 1)).collect();
        let bar = crate::win::bar();
        let tabs = self.desk.tabs();
        // The one that was in front of the same group until now.
        let mate = |k: Key| {
            tabs.iter()
                .find(|(t, _)| t.keys[t.shown] == k)?
                .0
                .keys
                .iter()
                .copied()
                .find(|j| *j != k && self.wins.get(j).is_some_and(|w| !w.hidden && !w.small && !w.fresh))
        };
        for i in 0..self.stages.len() {
            if !moving {
                self.stages[i].stop();
                continue;
            }
            let mut cast: Vec<Path> = Vec::new();
            let mut any = held.is_some();
            let area = self.desk.monitors()[i].area;
            let slide = match motion {
                Motion::Slide { monitor, step } if monitor == i => {
                    Some(((area.w as f32 * step.0) as i32, (area.h as f32 * step.1) as i32))
                }
                _ => None,
            };
            let long = time(if slide.is_some() { 420.0 } else { 450.0 });
            // One that is carried or sent over an edge is seen on both monitors.
            let own = |k: &Key| self.desk.get(*k).is_some_and(|w| w.full() == Full::Own);
            let leaves =
                |k: &Key| self.wins.get(k).is_some_and(|w| !w.hidden && !w.fresh && !own(k) && !w.at.cut(area).empty());
            for (k, to, _) in plan.iter().filter(|p| p.2 == i || held == Some(p.0) || leaves(&p.0)) {
                let w = &self.wins[k];
                let (mut from, mut fade) = self.stages[i].now(*k).unwrap_or((w.at, 1.0));
                let before = if w.hidden || w.fresh {
                    mate(*k).map(|j| (j, self.stages[i].now(j).unwrap_or((self.wins[&j].at, 1.0))))
                } else {
                    None
                };
                if let Some((j, now)) = before {
                    (from, fade) = now;
                    if w.fresh {
                        // It has not painted yet, so the other one is seen until it has.
                        cast.push(Path { key: j, from, to: *to, fade: (fade, 1.0), time: long });
                        fade = 0.0;
                    }
                } else if w.hidden {
                    fade = 0.0;
                    from = match slide {
                        Some((x, y)) => to.shift(x, y),
                        None => to.grow(-to.w.min(to.h) * 3 / 100),
                    };
                } else if w.fresh {
                    from = to.grow(-to.w.min(to.h) * 3 / 100);
                    fade = 0.0;
                }
                any |= from != *to || fade != 1.0;
                let path =
                    Path { key: *k, from, to: *to, fade: (fade, 1.0), time: if held == Some(*k) { 0.0 } else { long } };
                cast.push(path);
                cast.extend(strip(&tabs, &self.strips, path));
            }
            if let Some((x, y)) = slide {
                for (k, w) in
                    self.wins.iter().filter(|(k, w)| !w.hidden && !w.small && !plan.iter().any(|p| p.0 == **k))
                {
                    if w.at.cut(area).empty() {
                        continue;
                    }
                    let (from, fade) = self.stages[i].now(*k).unwrap_or((w.at, 1.0));
                    any = true;
                    cast.push(Path { key: *k, from, to: w.at.shift(-x, -y), fade: (fade, 0.0), time: long });
                }
            }
            any |= self.stages[i].strays(&cast);
            let film = cast.iter().any(|p| own(&p.key));
            if any && !film {
                self.warm = None;
                // Those that leave lie below whatever arrives.
                let height = |p: &Path| order.get(&carrier(&tabs, &self.strips, p.key)).copied().unwrap_or(0);
                cast.sort_by_key(height);
                let holder = self.ringed();
                if !self.stages.iter().any(|s| s.playing) {
                    self.beat = 0;
                }
                let scale = self.desk.monitors()[i].scale;
                let swatch = self.swatches.iter().find(|s| s.0 == scale).map(|s| &s.1);
                self.stages[i].play(&cast, bar, holder, swatch);
            } else if film {
                self.stages[i].stop();
            }
        }
        // Below the stage, the real windows go to their places.
        let covered: Vec<bool> = self.stages.iter().map(|s| s.playing).collect();
        for (k, r, i) in &plan {
            let locked = self.desk.get(*k).is_some_and(|w| w.locked());
            let own = self.desk.get(*k).is_some_and(|w| w.full() == Full::Own);
            let w = self.wins.get_mut(k).unwrap();
            (w.tries, w.fresh) = (0, false);
            let elsewhere = w.at != *r;
            w.at = *r;
            if locked || own {
                // Its program or Windows has put it there, unless its monitor has gone or its workspace is on another one now.
                w.laid = *r;
                if own && elsewhere && wnd::bounds(*k) != *r {
                    wnd::put(*k, *r);
                }
            }
            // Windows needs several pictures' time when many windows change their size at once. Below the stage
            // nobody sees them, so `frame` does that one at a time.
            if !own && (!covered[*i] || w.hidden || (w.laid.w, w.laid.h) == (r.w, r.h)) && !self.lay(*k) {
                return self.arrange(Motion::None);
            }
            let w = self.wins.get_mut(k).unwrap();
            if w.hidden {
                w.hidden = false;
                wnd::hide(*k, false);
            }
        }
        self.unseen = true;
        for (k, w) in self.wins.iter_mut() {
            if !w.hidden && !w.small && !plan.iter().any(|p| p.0 == *k) {
                w.hidden = true;
                wnd::hide(*k, true);
            }
            let place = self.desk.get(*k).map(|i| i.place());
            if w.noted != place {
                w.noted = place;
                wnd::note(*k, place);
            }
        }
        // Explorer does the hiding, and would be busy with a change of the window in front if that came first.
        let want = self.want();
        if let Some(k) = self.keyboard.due(want) {
            if k == 0 { wnd::focus_nothing() } else { wnd::focus(k) }
        }
        self.follow();
        (self.unstacked, self.patience) = (6, 40);
        // Below the stage nobody sees which lies above which, and the compositor has enough to do.
        if !self.playing() {
            self.stack();
        }
        self.outline();
    }

    /// Only the window in use is watched for movement; the others stay where they were put.
    fn follow(&mut self) {
        // The titles of windows are worth knowing while tabs show them.
        let tabs = !self.desk.tabs().is_empty();
        if tabs != self.names.is_some() {
            match self.names.take() {
                Some(h) => drop(unsafe { UnhookWinEvent(h) }),
                None => self.names = Some(listen(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, 0)),
            }
        }
        let thread = self.desk.focus().map_or(0, |k| unsafe { GetWindowThreadProcessId(wnd::hwnd(k), None) });
        if self.watch.as_ref().map_or(0, |w| w.0) != thread {
            if let Some((_, h)) = self.watch.take() {
                let _ = unsafe { UnhookWinEvent(h) };
            }
            if thread != 0 {
                self.watch = Some((thread, listen(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, thread)));
                // Nobody has listened to it until now. A game may have come to cover its monitor meanwhile, or have ceased to.
                let other = |k: &Key| wnd::covers(*k) != self.desk.get(*k).is_some_and(|w| w.full() == Full::Own);
                self.desk.focus().filter(other).into_iter().for_each(|k| tell(Notice::Moved(k)));
            }
        }
    }

    /// Puts the windows above each other as the desk has them, where they are not. Their own programs carry that out, each in
    /// its time, so it is looked at again until it is so.
    /// True when all was right.
    fn stack(&mut self) -> bool {
        if self.unstacked == 0 {
            return true;
        }
        self.unstacked -= 1;
        // That puts them in another order, and Windows says so: then it is looked at again.
        let height: HashMap<Key, usize> = wnd::all().into_iter().rev().enumerate().map(|(i, k)| (k, i)).collect();
        let order: Vec<(Key, bool)> = self
            .desk
            .stack()
            .into_iter()
            .filter(|(k, _)| self.desk.get(*k).is_some_and(|w| !w.locked()) && height.contains_key(k))
            .collect();
        let mut right = true;
        // Every program carries out what is asked of its windows in its own time. So only one is moved at a time, each to its
        // place beside one that stays; moved all at once, the last to come would win.
        let tops: Vec<Key> = order.iter().rev().filter(|o| o.1).map(|o| o.0).collect();
        for (k, w) in self.wins.iter_mut().filter(|(k, w)| w.lifted && !w.hidden && !tops.contains(k)) {
            w.lifted = false;
            right = false;
            wnd::drop(*k);
        }
        let low = self
            .stages
            .iter()
            .map(Stage::window)
            .min_by_key(|s| height.get(&(s.0 as Key)).copied().unwrap_or(usize::MAX));
        let astray = (0..tops.len())
            .find(|i| !self.wins[&tops[*i]].lifted || *i > 0 && height[&tops[*i]] > height[&tops[*i - 1]]);
        // Among the others it only matters where two lie over each other.
        let rest: Vec<Key> = order.iter().filter(|o| !o.1).map(|o| o.0).collect();
        let rect = |k: &Key| self.wins[k].at;
        let over = |i: usize| {
            rest[i + 1..]
                .iter()
                .filter(|b| height[&rest[i]] > height[b] && !rect(&rest[i]).cut(rect(b)).empty())
                .min_by_key(|b| height[b])
        };
        if let Some(i) = astray {
            right = false;
            if let Some(under) = if i == 0 { low } else { Some(wnd::hwnd(tops[i - 1])) } {
                wnd::lift(tops[i], under);
                self.wins.get_mut(&tops[i]).unwrap().lifted = true;
            }
        } else if let Some((r, i)) = rest
            .iter()
            .find_map(|r| Some((*r, tops.iter().position(|t| height[r] > height[t] && !rect(r).cut(rect(t)).empty())?)))
        {
            // One of these lies above one of those.
            right = false;
            match if i == 0 { low } else { Some(wnd::hwnd(tops[i - 1])) } {
                Some(under) if !wnd::on_top_of_all(r) => wnd::lift(tops[i], under),
                _ => wnd::drop(r),
            }
        } else if let Some((k, b)) = (0..rest.len()).find_map(|i| Some((rest[i], *over(i)?))) {
            right = false;
            wnd::below(k, b);
        }
        // The ring lies right below the window it belongs to.
        if let Some(h) = self.ringed().and_then(|k| height.get(&k)).filter(|_| !self.playing()) {
            right &= self.ring.windows().iter().all(|s| height.get(&(s.0 as Key)).is_none_or(|r| r < h && r + 5 > *h));
        }
        if right {
            self.unstacked = 0;
            // The strips of tabs lie as high as the windows they belong to.
            self.renamed |= self.names.is_some();
        } else {
            self.hold_mouse();
            self.patience = self.patience.saturating_sub(1);
            self.unstacked = if self.patience == 0 { 0 } else { self.unstacked.max(2) };
            self.tried = Instant::now();
            let line = |k: &Key| format!("{k}:{}", height.get(k).copied().unwrap_or(0));
            let ring: Vec<Key> = self.ring.windows().iter().map(|s| s.0 as Key).collect();
            let list = |v: &[Key]| v.iter().map(line).collect::<Vec<_>>().join(" ");
            crate::bench::trace(|| {
                format!(
                    "order put right; {} more looks; tops {}; others from the ground {}; ring {} of {:?}",
                    self.unstacked,
                    list(&tops),
                    list(&rest),
                    list(&ring),
                    self.ringed()
                )
            });
        }
        right
    }

    /// Puts the real window where it belongs. False when Windows does not let us.
    fn lay(&mut self, k: Key) -> bool {
        let locked = self.desk.get(k).is_some_and(|w| w.locked());
        let Some(w) = self.wins.get_mut(&k).filter(|w| w.laid != w.at && !locked) else { return true };
        if w.owed {
            if wnd::minimised(k) {
                // It is still on its way back, and gets its size once it is there.
                return true;
            }
            w.owed = false;
            if wnd::covers(k) {
                self.desk.own(k, true, wnd::bounds(k));
                return false;
            }
        }
        if wnd::maximised(k) {
            wnd::restore(k);
        }
        crate::bench::trace(|| format!("{k} from {:?} to {:?}", wnd::bounds(k), w.at));
        if w.laid.w > 0 && (w.at.w, w.at.h) != (w.laid.w, w.laid.h) {
            let grows = w.at.w > w.laid.w || w.at.h > w.laid.h;
            self.stages.iter_mut().for_each(|s| s.hold(k, grows));
        }
        if wnd::put(k, w.at) {
            (w.laid, w.put) = (w.at, Instant::now());
            return true;
        }
        if wnd::movable(k) {
            // It is just going.
            w.laid = w.at;
            return true;
        }
        // It runs as administrator. Windows moves it for the user but not for us.
        let now = wnd::bounds(k);
        (w.at, w.laid) = (now, now);
        self.desk.lock(k, now);
        self.changed = true;
        false
    }

    /// Windows whose real place is still behind.
    fn behind(&self) -> Vec<Key> {
        let bound = |k: &Key| self.desk.get(*k).is_some_and(|w| !w.locked() && w.full() != Full::Own);
        self.wins
            .iter()
            .filter(|(k, w)| w.laid != w.at && !w.hidden && !w.small && !w.owed && bound(k))
            .map(|(k, _)| *k)
            .collect()
    }

    /// The window that has the coloured edge, if it is to be seen.
    fn ringed(&self) -> Option<Key> {
        self.desk.focus().filter(|k| matches!(self.desk.get(*k).unwrap().full(), Full::No | Full::Work))
    }

    /// Draws the focused window's border around the real window. On the stage, copies of it move along.
    fn outline(&mut self) {
        if !self.playing() {
            return self.settle_ring();
        }
        let holder = self.ringed();
        self.stages.iter_mut().filter(|s| s.playing).for_each(|s| s.crown(holder));
    }

    fn settle_ring(&mut self) {
        self.settle_seams();
        let Some(k) = self.ringed().filter(|k| !self.wins[k].hidden) else {
            return self.ring.hide();
        };
        let i = self.desk.shows(self.desk.get(k).unwrap().place()).unwrap_or(self.desk.at());
        let scale = self.desk.monitors().get(i).map_or(1.0, |m| m.scale);
        self.ring.show(self.wins[&k].at, 255, scale);
        self.ring.below(k);
    }

    /// Whether a movement has shown just its first picture.
    pub fn opening(&self) -> bool {
        self.beat < 2 && self.playing()
    }

    /// Finds out what a window's app calls itself, and which program it is when Windows has only lent it a frame so far.
    fn ask_name(&self, k: Key, app: &str) {
        let lent = file(app) == "applicationframehost.exe";
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
            let mut own = String::new();
            for _ in 0..if lent { 40 } else { 0 } {
                std::thread::sleep(Duration::from_millis(25));
                own = wnd::program(k);
                if file(&own) != "applicationframehost.exe" {
                    break;
                }
            }
            let least = wnd::least(k).unwrap_or_default();
            crate::hub::post(crate::hub::Note::Least(k, least, None));
            crate::hub::post(crate::hub::Note::Named(k, wnd::app_id(k).unwrap_or_default(), own));
            // Some decide only once they are up.
            std::thread::sleep(Duration::from_secs(2));
            let later = wnd::least(k).unwrap_or_default();
            if later != least {
                crate::hub::post(crate::hub::Note::Least(k, later, None));
            }
        });
    }

    /// A window's least size has been found out.
    /// `asked` is the place it was seen to outgrow; what was learned from another one is out of date.
    pub fn needs(&mut self, k: Key, size: (i32, i32), asked: Option<Rect>) {
        let Some(w) = self.wins.get(&k) else { return };
        if self.desk.get(k).is_none_or(|i| i.least() == size) || asked.is_some_and(|a| a != w.at) || self.drag.is_some()
        {
            return;
        }
        let tight = !w.hidden && self.desk.tiled(k) && (w.at.w < size.0 || w.at.h < size.1);
        self.desk.needs(k, size);
        if tight {
            self.arrange(Motion::Flow);
        }
        self.unseen = true;
    }

    /// The name an app gives its window has been found out.
    pub fn named(&mut self, k: Key, id: String, app: String) {
        let Some(w) = self.wins.get_mut(&k) else { return };
        w.id = Some(id).filter(|i| !i.is_empty()).or(w.id.take());
        self.changed = true;
        if app.is_empty() || app == w.app {
            return;
        }
        // Its first window was only the frame Windows lends it. Now that its name is known, its rule is too.
        w.app = app.clone();
        let back = w.back.is_some();
        let rule = self.rule(k, &app);
        let Some(item) = self.desk.get(k).filter(|i| rule.float.is_some_and(|f| f != i.float()) && !back) else {
            return;
        };
        let m = self.desk.shows(item.place()).unwrap_or(self.desk.at());
        let (float, a) = (!item.float(), self.desk.work(m));
        let spot = rule
            .size
            .map(|(w, h)| (w.min(a.w), h.min(a.h)))
            .map(|(w, h)| Rect::new(a.x + (a.w - w) / 2, a.y + (a.h - h) / 2, w, h));
        self.desk.set_float(k, float, spot);
        self.arrange(Motion::Flow);
    }

    pub fn playing(&self) -> bool {
        self.stages.iter().any(|s| s.playing)
    }

    /// One step of whatever is moving. True while there is more to come.
    pub fn frame(&mut self) -> bool {
        if self.drag.is_some() {
            self.pull();
        }
        if !self.playing() {
            if self.unstacked > 0 {
                if !self.stack() {
                    self.settle_ring();
                }
                return self.unstacked > 0 || self.drag.is_some();
            }
            if std::mem::take(&mut self.unseen) && self.foresee() {
                self.unseen = true;
                return true;
            }
            // Copies of new windows are made while nothing moves, one at a time. A game is never copied: Windows
            // could then no longer hand its pictures straight to the screen.
            let desk = &self.desk;
            let new = |s: &mut Stage, m: &Monitor| {
                desk.items()
                    .filter(|(_, w)| {
                        !w.small() && w.full() != Full::Own && (w.place() / 100 == m.id() || w.place() >= SPECIAL)
                    })
                    .any(|(k, _)| s.meet(k))
            };
            let met = self.stages.iter_mut().zip(desk.monitors()).any(|(s, m)| new(s, m));
            return met || self.drag.is_some();
        }
        self.beat += 1;
        if let Some(bar) = crate::win::bar() {
            let mut floats: Vec<HWND> =
                self.wins.iter().filter(|(_, w)| w.lifted && !w.hidden).map(|(k, _)| wnd::hwnd(*k)).collect();
            floats.extend(self.ring.windows());
            self.stages.iter().filter(|s| s.playing).for_each(|s| s.guard(bar, &floats));
        }
        let mut more = false;
        for i in 0..self.stages.len() {
            if self.stages[i].playing {
                let scale = self.desk.monitors()[i].scale;
                more |= self.stages[i].step(self.swatches.iter().find(|s| s.0 == scale).map(|s| &s.1));
            }
        }
        let warm = self.warm.is_some_and(|t| t.elapsed() < Duration::from_millis(700));
        if warm && !more {
            self.stages[self.desk.at()].breathe();
            return true;
        }
        let behind = self.behind();
        // Every other picture one real window gets its size. That keeps the compositor busy for several pictures, so
        // under the hand it waits for the moments when the hand is still, of which there are many.
        let time = self.beat.is_multiple_of(2) && self.drag.as_ref().is_none_or(|d| d.rests > 1);
        if let Some(k) = behind.get(self.beat / 2 % behind.len().max(1)).filter(|_| time) {
            if !self.lay(*k) {
                self.arrange(Motion::None);
                return self.playing();
            }
        }
        if more || self.drag.is_some() || !behind.is_empty() || self.stages.iter().any(Stage::waits) {
            return true;
        }
        // Programs that were just starting may have moved their window since.
        let desk = &self.desk;
        let mut grown: Vec<(Key, Rect)> = Vec::new();
        for (k, w) in self.wins.iter_mut().filter(|(k, w)| {
            !w.hidden
                && !w.small
                && w.tries < 3
                && !wnd::sinking(**k)
                && desk.get(**k).is_some_and(|i| !i.locked() && i.full() != Full::Own)
        }) {
            let now = wnd::bounds(*k);
            if now != w.at && wnd::covers(*k) && desk.get(*k).is_some_and(|i| i.full() != Full::Screen) {
                continue;
            }
            let refused = (now.x, now.y) == (w.at.x, w.at.y) && now.w >= w.at.w && now.h >= w.at.h;
            if desk.tiled(*k)
                && desk.get(*k).is_some_and(|i| i.full() == Full::No)
                && w.probed != w.at
                && (now.w > w.at.w + 24 || now.h > w.at.h + 24)
            {
                // It is still busy, or its program allows no less. The latter is worth knowing.
                w.probed = w.at;
                let (k, asked) = (*k, w.at);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    // One that is busy does not answer, and its size says nothing until it does.
                    let Some(said) = (0..20).find_map(|_| wnd::least(k)) else { return };
                    let now = wnd::bounds(k);
                    let side = |said: i32, asked: i32, now: i32| if now > asked + 24 { said.max(now) } else { said };
                    crate::hub::post(crate::hub::Note::Least(
                        k,
                        (side(said.0, asked.w, now.w), side(said.1, asked.h, now.h)),
                        Some(asked),
                    ));
                });
            }
            // Tiles are asked twice, and so is one that has just come back from being minimised: it had no true frame yet.
            if now != w.at && (!refused || w.tries == 0 && (desk.tiled(*k) || std::mem::take(&mut w.doubt))) {
                w.tries += 1;
                w.laid = Rect::default();
                more = true;
            } else if now != w.at && !desk.tiled(*k) && desk.get(*k).is_some_and(|i| i.full() == Full::No) {
                // What floats may have grown to fit what is in it.
                (w.at, w.laid) = (now, now);
                grown.push((*k, now));
            }
        }
        grown.into_iter().for_each(|(k, now)| self.desk.moved(k, now));
        self.films_true();
        // Neither do they lie above each other as they should until now.
        self.stack();
        if more || self.unstacked > 0 {
            return true;
        }
        // What lies below is as it should be; the ring goes there before the stage opens.
        self.settle_ring();
        self.stages.iter_mut().for_each(Stage::stop);
        false
    }

    /// Super is down, and a shortcut follows in a moment. Windows' compositor sleeps while nothing moves and is
    /// late with its first pictures, so it is woken now: the stage opens with everything where it is.
    pub fn ready(&mut self) {
        let at = self.command_monitor();
        if self.playing() || self.drag.is_some() || !self.set.motion || self.covered(at) || !self.behind().is_empty() {
            return;
        }
        let area = self.desk.monitors()[at].area;
        let still = |(k, _): (Key, bool)| {
            self.wins.get(&k).filter(|w| !w.hidden && !w.at.cut(area).empty()).map(|w| Path {
                key: k,
                from: w.at,
                to: w.at,
                fade: (1.0, 1.0),
                time: 0.0,
            })
        };
        let tabs = self.desk.tabs();
        let cast: Vec<Path> = self
            .desk
            .stack()
            .into_iter()
            .filter_map(still)
            .flat_map(|p| [Some(p), strip(&tabs, &self.strips, p)])
            .flatten()
            .collect();
        let (holder, scale) = (self.ringed(), self.desk.monitors()[at].scale);
        let swatch = self.swatches.iter().find(|s| s.0 == scale).map(|s| &s.1);
        self.stages[at].play(&cast, crate::win::bar(), holder, swatch);
        self.beat = 2;
        self.warm = Some(Instant::now());
    }

    /// Whether nothing moves and the stage only stands ready.
    pub fn waiting(&self) -> bool {
        self.warm.is_some() && self.drag.is_none() && self.playing() && !self.stages.iter().any(Stage::busy)
    }

    /// Super is up again.
    pub fn rest(&mut self) {
        self.warm = None;
    }

    // ---- the mouse ----

    /// The user took hold of a window's own frame, or let go of it.
    fn dragged(&mut self, k: Key, start: bool) {
        if start {
            // Word of it comes late when the hand is quick. Where it belongs is where it came from, unless it is larger than that.
            let (now, at) = (wnd::bounds(k), self.wins.get(&k).map_or(Rect::default(), |w| w.at));
            (self.native, self.native_from) = (Some(k), if (now.w, now.h) == (at.w, at.h) { at } else { now });
            // Tiles lie side by side, so nobody has cared so far which is higher. One that was in use already, because the
            // pointer had come to it, is not raised by Windows either.
            if self.wins.get(&k).is_some_and(|w| !w.lifted) {
                wnd::raise(k);
                self.outline();
            }
            return;
        }
        self.native = None;
        self.landing.hide();
        let Some(item) = self.desk.get(k) else { return };
        let now = wnd::bounds(k);
        if let Some((place, tree, spot)) = self.lifted_from.take() {
            // Escape ends it with the button still down, and Windows puts the window back.
            if wnd::held() {
                self.desk.call_off(k, place, spot);
                self.desk.relayout(place, tree);
            } else {
                let (x, y) = wnd::pointer();
                self.desk.drop_at(k, x, y);
            }
            (self.pointer, self.wins.get_mut(&k).unwrap().laid) = (wnd::pointer(), now);
            return self.arrange(Motion::Flow);
        }
        let bound = self.desk.tiled(k) && item.full() == Full::No;
        self.wins.get_mut(&k).unwrap().laid = now;
        if !bound {
            self.wins.get_mut(&k).unwrap().at = now;
            self.desk.moved(k, now);
            return self.arrange(Motion::None);
        }
        let was = self.desk.rect(k);
        // Escape ends it with the button still down, and Windows puts the window back.
        if now == was || wnd::held() {
            return self.arrange(Motion::Flow);
        }
        if (now.w, now.h) != (was.w, was.h) {
            let (left, top) = (now.x != was.x, now.y != was.y);
            let dx = if left { now.x - was.x } else { now.right() - was.right() };
            let dy = if top { now.y - was.y } else { now.bottom() - was.bottom() };
            self.desk.resize(k, dx, dy, Some((left, top)));
        } else if (now.x - self.native_from.x).abs().max((now.y - self.native_from.y).abs()) > 12 {
            let (x, y) = wnd::pointer();
            self.desk.drop_at(k, x, y);
        }
        // A click on a title that slipped by a few pixels moves nothing.
        self.arrange(Motion::Flow);
    }

    /// The window at a place of the screen. While windows move, that is the one that will be there.
    fn hit(&self, (x, y): (i32, i32)) -> Option<Key> {
        if !self.playing() || self.waiting() {
            return Some(wnd::at((x, y))).filter(|k| self.wins.contains_key(k));
        }
        self.desk
            .stack()
            .into_iter()
            .rev()
            .map(|s| s.0)
            .find(|k| self.wins.get(k).is_some_and(|w| !w.hidden && w.at.has(x, y)))
    }

    /// Super and a mouse button: move or size the window under the pointer.
    pub fn grab(&mut self, size: bool) {
        let (x, y) = crate::keys::place();
        // Between the windows it is the nearest that is meant.
        let under = wnd::at((x, y));
        let gap = || wnd::is_desktop(under) || self.seams.iter().any(|s| s.0.0 as Key == under);
        let Some(k) = self
            .hit((x, y))
            .or_else(|| self.desk.laid_at(x, y).filter(|_| gap()))
            .filter(|k| self.desk.get(*k).is_some_and(|w| matches!(w.full(), Full::No | Full::Work) && !w.locked()))
        else {
            return;
        };
        self.take(k, false);
        if self.desk.get(k).unwrap().full() == Full::Work {
            // One that fills the workspace gets its own size back below the hand.
            self.desk.fill(k, Full::Work);
            let r = self.desk.rect(k);
            self.wins.get_mut(&k).unwrap().at =
                if r.has(x, y) { r } else { Rect::new(x - r.w / 2, y - r.h / 2, r.w, r.h) };
        }
        self.hold(k, size, (x, y), false);
    }

    /// A tab is dragged with the bare mouse: its window comes along, out of the group.
    pub fn grab_tab(&mut self, k: Key) {
        if self.desk.tiled(k) && self.desk.get(k).is_some_and(|w| w.full() == Full::No) {
            self.take(k, false);
            self.hold(k, false, wnd::pointer(), true);
            // The strip may go with the group, and a window that is hidden loses the mouse. This one always stays as it is.
            let grip = *self.grip.get_or_insert_with(|| crate::win::seam(u8::MAX));
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(grip) };
        }
    }

    /// From here on the window is in the hand.
    fn hold(&mut self, k: Key, size: bool, (x, y): (i32, i32), bare: bool) {
        let (from, tiled, item) = (self.wins[&k].at, self.desk.tiled(k), self.desk.get(k).unwrap());
        let before = (item.place(), self.desk.layout(item.place()), item.spot());
        let corner = (x < from.x + from.w / 2, y < from.y + from.h / 2);
        self.drag = Some(Drag {
            key: k,
            size,
            tiled,
            start: (x, y),
            last: (x, y),
            from,
            corner,
            seam: None,
            bare,
            rests: 0,
            before,
        });
        if tiled && !size {
            // Lifted out; the others close the gap.
            self.desk.lift(k, from);
        }
        self.arrange(Motion::Flow);
    }

    fn pull(&mut self) {
        self.pull_to(wnd::pointer());
    }

    fn pull_to(&mut self, (x, y): (i32, i32)) {
        let Some(d) = &mut self.drag else { return };
        if (x, y) == d.last {
            d.rests += 1;
            // Where it would land is shown once it moves. Until then there is time to draw that, a side at a time.
            let (k, n) = (d.key, d.rests);
            if let Some((r, scale)) = (d.tiled && !d.size && n <= 4).then(|| self.lands(k, x, y)).flatten() {
                self.landing.prepare(n - 1, r, scale);
            }
            return;
        }
        d.rests = 0;
        let step = (x - d.last.0, y - d.last.1);
        let step = match d.seam {
            None => step,
            Some(true) => (step.0, 0),
            Some(false) => (0, step.1),
        };
        d.last = (x, y);
        let (k, from, corner) = (d.key, d.from, d.corner);
        let (dx, dy) = (x - d.start.0, y - d.start.1);
        if d.size && d.tiled {
            self.desk.resize(k, step.0, step.1, Some(corner));
            return self.arrange(Motion::Hand);
        }
        let to = if d.size {
            let (l, t) = (if corner.0 { dx } else { 0 }, if corner.1 { dy } else { 0 });
            let (w, h) = (from.w + if corner.0 { -dx } else { dx }, from.h + if corner.1 { -dy } else { dy });
            Rect::new(from.x + l, from.y + t, w.max(160), h.max(100))
        } else {
            from.shift(dx, dy)
        };
        let tile = d.tiled && !d.size;
        self.desk.carry(k, to);
        self.arrange(Motion::Flow);
        if tile {
            self.show_landing(k, x, y);
        }
    }

    /// Shows where the window in the hand goes when it is let go of.
    fn show_landing(&mut self, k: Key, x: i32, y: i32) {
        match self.lands(k, x, y) {
            Some((r, scale)) => {
                if self.landing.show(r, 200, scale) {
                    self.landing.stack(HWND_TOPMOST);
                }
            }
            None => self.landing.hide(),
        }
    }

    fn lands(&self, k: Key, x: i32, y: i32) -> Option<(Rect, f32)> {
        let scale = self.desk.under(x, y).map_or(1.0, |m| self.desk.monitors()[m].scale);
        self.desk.landing(k, x, y).map(|r| (r, scale))
    }

    /// Puts what is in the hand back to where it was. False when the hand is empty.
    pub fn call_off(&mut self) -> bool {
        let Some(d) = self.drag.take() else { return false };
        self.landing.hide();
        self.desk.call_off(d.key, d.before.0, d.before.2);
        if d.tiled {
            self.desk.relayout(d.before.0, d.before.1);
        }
        self.arrange(Motion::Flow);
        self.pointer = wnd::pointer();
        true
    }

    /// The gap between two windows is held: its edge follows the pointer, and both windows with it.
    /// `at` is where in the window of the gaps it was pressed: the hand may have left the gap since.
    pub fn grab_seam(&mut self, n: usize, at: (i32, i32)) {
        let across = n % 2 == 1;
        let Some(o) = self.seams.get(n).map(|s| wnd::outer(s.0.0 as Key)) else { return };
        let (x, y) = (o.x + at.0, o.y + at.1);
        let Some(m) = self.desk.under(x, y) else { return };
        let gap = self.desk.seams(m).into_iter().find(|(r, a)| *a == across && r.has(x, y));
        // The window before the gap has the edge that moves on its right or below it.
        let Some(k) = gap.and_then(|(r, _)| if across { self.desk.laid_at(r.x, y) } else { self.desk.laid_at(x, r.y) })
        else {
            return;
        };
        let item = self.desk.get(k).unwrap();
        let before = (item.place(), self.desk.layout(item.place()), item.spot());
        self.drag = Some(Drag {
            key: k,
            size: true,
            tiled: true,
            start: (x, y),
            last: (x, y),
            from: self.wins[&k].at,
            corner: (false, false),
            seam: Some(across),
            bare: true,
            rests: 0,
            before,
        });
        // The edge may lag a little behind the hand, and the window the pointer is on for that moment is not meant.
        self.hold_mouse();
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(self.seams[m * 2 + across as usize].0) };
    }

    /// Lets the mouse have the gaps between the windows, all of them: Windows' own edges reach over half of each.
    fn settle_seams(&mut self) {
        for m in 0..self.desk.monitors().len() {
            let (area, all) = (self.desk.monitors()[m].area, self.desk.seams(m));
            for across in [false, true] {
                let n = m * 2 + across as usize;
                let want: Vec<Rect> = all.iter().filter(|s| s.1 == across).map(|s| s.0).collect();
                if self.seams.len() <= n {
                    if want.is_empty() {
                        continue;
                    }
                    while self.seams.len() <= n {
                        self.seams.push((crate::win::seam(self.seams.len() as u8), Vec::new()));
                    }
                }
                let (h, drawn) = &mut self.seams[n];
                if *drawn != want {
                    crate::win::shape(*h, area, &want);
                    *drawn = want;
                }
                if !drawn.is_empty() {
                    // Right above the highest window of the layout, below all that floats.
                    if let Some(top) = self.desk.stack().iter().rev().map(|s| s.0).find(|k| {
                        self.desk.tiled(*k) && self.wins.get(k).is_some_and(|w| !w.hidden && !w.at.cut(area).empty())
                    }) {
                        wnd::just_above(*h, top);
                    }
                }
            }
        }
        // A monitor that has gone.
        for (h, drawn) in self.seams.iter_mut().skip(self.desk.monitors().len() * 2).filter(|s| !s.1.is_empty()) {
            crate::win::shape(*h, Rect::default(), &[]);
            drawn.clear();
        }
    }

    pub fn let_go(&mut self) {
        if self.drag.as_ref().is_none_or(|d| d.seam.is_none()) {
            let at = if self.drag.as_ref().is_some_and(|d| d.bare) { wnd::pointer() } else { crate::keys::place() };
            self.pull_to(at);
        }
        let Some(d) = self.drag.take() else { return };
        self.landing.hide();
        if d.seam.is_some() {
            self.hold_mouse();
        }
        if d.tiled && !d.size {
            let (x, y) = d.last;
            self.desk.drop_at(d.key, x, y);
        } else if !d.tiled {
            self.desk.moved(d.key, self.wins[&d.key].at);
            self.desk.went(d.key);
        }
        self.arrange(Motion::Flow);
        self.pointer = wnd::pointer();
    }

    // ---- commands ----

    /// Goes to a window, and takes the pointer along when `warp` is set, as Hyprland does for keys.
    pub fn take(&mut self, k: Key, warp: bool) {
        if self.desk.has(k) {
            let go = self.desk.take(k);
            self.after(Go { warp, ..go });
        }
    }

    /// Only the final choice changes focus. The pointer stays on its original monitor.
    pub fn switch_to(&mut self, k: Key) {
        self.pressed();
        self.pointer = wnd::pointer();
        let go = self.desk.switch_to(k);
        self.after(go);
    }

    /// Shows a workspace; the window used last on it gets the keyboard.
    pub fn visit(&mut self, place: i32) {
        let go = self.desk.visit(place);
        self.after(go);
    }

    fn attend_to(&mut self, m: usize) {
        if m != self.desk.at() {
            self.desk.attend(m);
            self.changed = true;
            self.follow();
            self.outline();
        }
    }

    /// The user clicked something of the shell's: the monitor that is on is the one in use.
    pub fn attend(&mut self) {
        let at = wnd::pointer();
        self.pointer = at;
        if let Some(m) = self.desk.under(at.0, at.1) {
            self.attend_to(m);
        }
    }

    /// Choose a monitor for a new command, independently of which window still has the keyboard.
    pub fn command_monitor(&self) -> usize {
        let pointer = (self.set.follow_mouse && self.drag.is_none()).then(wnd::pointer);
        self.desk.command_monitor(pointer)
    }

    /// Something was started. Its window gets the keyboard, whatever comes to the front meanwhile.
    /// `programs` are the names it may have, as far as known.
    pub fn intend(&mut self, programs: Vec<String>) {
        crate::bench::trace(|| format!("something was opened: {programs:?}"));
        let monitor = self.desk.monitors()[self.command_monitor()].id();
        self.expecting = Some((Instant::now(), monitor, programs));
    }

    /// Whether this program is the one the user waits for. Nothing when that cannot be told.
    fn asked_for(&self, app: &str) -> Option<bool> {
        let (_, _, programs) = self.expecting.as_ref().filter(|_| self.awaits()).filter(|e| !e.2.is_empty())?;
        // The windows of Steam belong to steamwebhelper.
        Some(programs.iter().any(|p| file(app).starts_with(p.as_str())))
    }

    /// Whether the user waits for something to open. Programs have eight seconds for it.
    fn awaits(&self) -> bool {
        self.awaited_on().is_some()
    }

    /// The monitor where the user was when it was started.
    fn awaited_on(&self) -> Option<i32> {
        self.expecting.as_ref().filter(|e| e.0.elapsed() < Duration::from_secs(8)).map(|e| e.1)
    }

    /// The monitor in use is the one the pointer was taken to, also when there is no window that could get the keyboard.
    pub fn follow_pointer(&mut self) {
        let at = wnd::pointer();
        if self.set.follow_mouse && at != self.pointer && self.drag.is_none() && !self.films() {
            // A dialog in use may lie on another monitor than its window.
            if self.desk.focus().is_some() && self.hit(at) == self.desk.focus() {
                self.pointer = at;
                return;
            }
            self.attend();
        }
    }

    /// Carries out a command such as `focus left` or `move 3 silent`. False when it is not one.
    pub fn run(&mut self, line: &str) -> bool {
        self.expecting = None;
        crate::bench::trace(|| format!("run {line}"));
        if line.split_whitespace().next() == Some("workspace") {
            self.attend_to(self.command_monitor());
        }
        match self.desk.run(line) {
            Some(go) => {
                self.after(go);
                true
            }
            None => false,
        }
    }

    /// Gives a window to another workspace, wherever that is. Neither the user nor the keyboard goes along.
    pub fn hand_over(&mut self, k: Key, place: i32) {
        self.desk.give(k, place);
        self.arrange(Motion::None);
        self.foresee();
    }

    // ---- what others show ----

    /// Every window for search, the one used last first: its title, where it is, its program and its name.
    pub fn titles(&self) -> Vec<(Key, String, String, String, Option<String>)> {
        let mut all: Vec<_> = self.desk.items().collect();
        all.sort_by_key(|w| std::cmp::Reverse(w.1.used()));
        let place = |w: &crate::desk::Item| match w.place() {
            _ if w.small() => "Minimised".to_string(),
            SPECIAL => "Scratchpad".into(),
            p if p > SPECIAL => "Console".into(),
            p => format!("Workspace {}", p % 100),
        };
        all.into_iter()
            .map(|(k, w)| (k, wnd::title(k), place(w), self.wins[&k].app.clone(), self.wins[&k].id.clone()))
            .collect()
    }

    /// The tabs in view, for the shell to draw.
    pub fn tabs(&self) -> Vec<(Tabs, f32)> {
        self.desk.tabs()
    }

    /// The windows that show them have been painted.
    pub fn hung(&mut self, strips: Vec<HWND>) {
        let new = strips.len() > self.strips.len();
        self.strips = strips;
        if new && self.playing() && self.drag.is_none() {
            self.arrange(Motion::Flow);
        }
    }

    /// Every workspace with windows and those in view, this monitor's first, and one more to begin something on: its
    /// place, monitor and name.
    pub fn spaces_in_use(&self) -> Vec<(i32, usize, String)> {
        let mut out = Vec::new();
        let (all, at) = (self.desk.monitors(), self.desk.at());
        let n = all.len();
        for i in (0..n).map(|i| (at + i) % n) {
            let m = &all[i];
            let side = if n == 1 || i == at {
                ""
            } else if m.area.x < all[at].area.x {
                " on the left screen"
            } else {
                " on the right screen"
            };
            let used = self.desk.occupied(m);
            let free = (1..=10).find(|s| !used.contains(s)).filter(|_| i == at);
            let mut slots: Vec<i32> = used.into_iter().chain(free).collect();
            slots.sort();
            out.extend(slots.iter().map(|s| (m.slot(*s), i, format!("Workspace {s}{side}"))));
        }
        for (n, name) in NAMES.iter().enumerate() {
            let place = SPECIAL + n as i32;
            if self.desk.items().any(|(_, w)| w.place() == place && !w.small()) {
                out.push((place, at, if *name == "scratch" { "Scratchpad".into() } else { "Console".into() }));
            }
        }
        out
    }

    /// The window used last among some.
    pub fn latest(&self, among: impl Fn(&Win) -> bool) -> Option<Key> {
        self.desk.items().filter(|(k, _)| among(&self.wins[k])).max_by_key(|(_, w)| w.used()).map(|(k, _)| k)
    }

    /// Minimised windows, with the title of each.
    pub fn sunk(&self) -> Vec<(Key, String)> {
        self.desk.items().filter(|(_, w)| w.small()).map(|(k, _)| (k, wnd::title(k))).collect()
    }

    /// Workspaces for the `workspaces` source. `icon` names the picture of a window's app.
    pub fn report(&self, icon: impl Fn(&Win) -> String) -> Value {
        let mut list = Vec::new();
        let focus = self.focused();
        for (i, m) in self.desk.monitors().iter().enumerate() {
            let mut places: Vec<(i32, bool)> =
                self.desk.occupied(m).into_iter().map(|s| (m.slot(s), s == m.active())).collect();
            places.extend(m.special().map(|s| (s, true)));
            for (place, active) in places {
                let mut wins: Vec<(bool, Rect, Key)> = self
                    .desk
                    .items()
                    .filter(|(_, w)| w.place() == place)
                    .map(|(k, w)| (w.small(), self.wins[&k].at, k))
                    .collect();
                wins.sort_by_key(|w| (w.0, w.1.x, w.1.y));
                let windows = wins
                    .into_iter()
                    .map(|(small, _, k)| {
                        Value::Map(vec![
                            ("id".into(), (k as f64).into()),
                            ("icon".into(), icon(&self.wins[&k]).into()),
                            ("focused".into(), (k == focus).into()),
                            ("small".into(), small.into()),
                        ])
                    })
                    .collect();
                list.push(Value::Map(vec![
                    ("index".into(), (if place >= SPECIAL { 0.0 } else { (place % 100) as f64 }).into()),
                    (
                        "name".into(),
                        if place >= SPECIAL {
                            NAMES[(place - SPECIAL) as usize].into()
                        } else {
                            format!("{}", place % 100).into()
                        },
                    ),
                    ("screen".into(), (i as f64 + 1.0).into()),
                    ("active".into(), active.into()),
                    ("windows".into(), Value::List(windows)),
                ]));
            }
        }
        Value::List(list)
    }

    /// Every window and place as text, for tests and for `tileshell send state`.
    pub fn state(&self) -> String {
        let mut out = String::new();
        for (i, m) in self.desk.monitors().iter().enumerate() {
            out += &format!(
                "monitor {} {} workspace {} former {} special {:?} {:?}{}\n",
                i + 1,
                m.name,
                m.active(),
                m.former(),
                m.special().map(|s| NAMES[(s - SPECIAL) as usize]),
                m.area,
                if i == self.desk.at() { " here" } else { "" }
            );
        }
        let focus = self.desk.focus();
        for (k, w) in &self.wins {
            let Some(i) = self.desk.get(*k) else { continue };
            out += &format!(
                "window {k} {} place {} {:?}{}{}{}{}{}{}{}{} used {} at {} {} {} {}\n",
                file(&w.app),
                i.place(),
                i.full(),
                if i.float() { " float" } else { "" },
                if i.pinned() { " pinned" } else { "" },
                if i.passing() { " passing" } else { "" },
                if i.small() { " small" } else { "" },
                if w.hidden { " hidden" } else { "" },
                if i.locked() { " locked" } else { "" },
                self.desk.behind(*k).map_or(String::new(), |o| format!(" behind {o}")),
                if Some(*k) == focus { " focused" } else { "" },
                i.used(),
                w.at.x,
                w.at.y,
                w.at.w,
                w.at.h
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_window_leaves_a_small_one_in_sight() {
        let work = Rect::new(0, 42, 2560, 1398);
        let (small, large) = (Rect::new(1151, 506, 322, 534), Rect::new(680, 311, 1200, 860));
        let r = beside(large, &[small], work);
        assert!(
            r != large && r.w == 1200 && r.y - small.y == 48
                || r.bottom() == small.bottom() - 48
                || r.x - small.x == 48
                || r.right() == small.right() - 48,
            "{r:?}"
        );
        // What is in sight anyway, or cannot be helped, changes nothing.
        assert_eq!(beside(small, &[large], work), small);
        assert_eq!(beside(work, &[small], work), work);
        assert_eq!(beside(large, &[], work), large);
    }
}
