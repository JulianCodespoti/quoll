//! The shell itself: bars and their widgets, panels, the dock, windows, and the main loop.

mod appearance;
mod banner;
mod carry;
mod finder;
mod names;
mod osd;
mod overview;
mod quit;
mod snip;
mod switch_strip;
mod switcher;

use crate::act::{self, Ask};
use crate::art::Art;
use crate::dock::{self, Dock, Hit};
use crate::emoji::Emoji;
use crate::games::{self, Games};
use crate::gfx::{Color, Image, Rect};
use crate::glass::{self, Frost, Wall};
use crate::glide::{self, Glide};
use crate::hands;
use crate::helper;
use crate::hub::{self, Note, Value};
use crate::icons::Icons;
use crate::keys;
use crate::motion::Live;
use crate::notices::Notice;
use crate::script::{Command, Keys, Layout, Run, Script, Theme, Widget};
use crate::search::{self, Act, Catalog, Face, Files, Row};
use crate::session;
use crate::shots;
use crate::stage::between;
use crate::text::{Fonts, Style};
use crate::tile::{Key, Tabs};
use crate::tray;
use crate::ui::{Align, Draw, El, Kind, Kit, Scene};
use crate::win::{self, Event, Id, Surface};
use crate::wm::{self, Wm};
use crate::wnd;
use finder::Scope;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// On the desktop. Only ever chosen by the user.
    Live,
    /// Real windows parked far outside every monitor.
    Away,
    /// No windows at all.
    Memory,
}

const AWAY: i32 = 12000;
/// Room around a floating panel for its shadow.
const MARGIN: f32 = 56.0;
/// How far down a panel the light from above reaches.
const SHEEN: f32 = 120.0;

/// One monitor's bar. Everything on it is placed relative to the monitor's corner.
struct Bar {
    /// Windows' name for the monitor.
    name: String,
    area: Rect,
    /// How large things are on it.
    scale: f32,
    surface: Surface,
    wall: Wall,
    dirty: Rect,
    /// Something covers the whole monitor.
    covered: bool,
}

struct Slot {
    widget: Widget,
    live: Live,
    /// The light on the whole capsule while the pointer is on it, and more of it while it is pressed.
    glow: Glide,
    down: Glide,
    lit: f32,
    visible: bool,
    bar: usize,
    /// 0 left, 1 centre, 2 right; 3 is the dock's menu, which has no capsule.
    group: u8,
    x: Glide,
    w: Glide,
    drawn: Rect,
    complaint: String,
}

const MENU: u8 = 3;
const EDITOR: u8 = 4;

impl Slot {
    fn new(widget: Widget, bar: usize, group: u8) -> Self {
        Slot {
            widget,
            live: Live::quiet(),
            glow: Glide::still(0.0),
            down: Glide::still(0.0),
            lit: 0.0,
            visible: group == MENU,
            bar,
            group,
            x: Glide::still(0.0),
            w: Glide::still(0.0),
            drawn: Rect::default(),
            complaint: String::new(),
        }
    }
}

struct Panel {
    slot: usize,
    bar: usize,
    /// The app a menu is for; see `Script::panel`.
    about: Value,
    /// The point it stands on, for a menu above the dock.
    above: Option<(i32, i32)>,
    surface: Surface,
    live: Live,
    frost: Frost,
    /// Where it is to be, where it came from, and how far along it is.
    place: Rect,
    from: Rect,
    way: Glide,
    /// The part of the monitor its window covers, without the shadow: all of the way.
    stand: Rect,
    drawn: Rect,
    stale: bool,
    open: Glide,
    closing: bool,
}

impl Panel {
    fn at(&self) -> Rect {
        between(self.from, self.place, self.way.now())
    }
    /// A point in its window, in the panel's own terms.
    fn inside(&self, x: i32, y: i32, margin: i32) -> (i32, i32) {
        let at = self.at();
        (x - margin - (at.x - self.stand.x), y - margin - (at.y - self.stand.y))
    }

    /// Draws what changed. Returns that part of its window, and whether something still moves.
    fn paint(&mut self, kit: &mut Kit, theme: &Theme) -> (Rect, bool) {
        let k = kit.scale;
        let radius = theme.number("panel_radius") * k;
        let m = (MARGIN * k) as i32;
        let r = self.at().shift(m - self.stand.x, m - self.stand.y);
        let (inner, busy) = self.live.step();
        let window = Rect::new(0, 0, self.surface.w, self.surface.h);
        let dirty =
            if std::mem::take(&mut self.stale) || r != self.drawn { window } else { inner.shift(r.x, r.y).cut(r) };
        self.drawn = r;
        if !dirty.empty() {
            crate::bench::drawn(&self.live);
            let mut c = self.surface.canvas();
            c.clip = dirty;
            c.cast(r, radius, (14.0 * k) as i32, 17.0 * k, 0.55);
            glass::pane(&mut c, r, radius, &self.frost, m, m, k);
            c.clip = dirty.cut(r);
            self.live.paint(kit, &mut c, r.x, r.y);
        }
        (dirty, busy || self.way.moving())
    }

    /// Shows what was drawn. `top` is where the monitor begins.
    fn present(&mut self, k: f32, top: i32, dirty: Rect) {
        let m = (MARGIN * k) as i32;
        let t = self.open.now();
        self.surface.alpha = (t * 255.0) as u8;
        // Panels come from the edge they belong to.
        let away = ((1.0 - t) * 10.0 * k) as i32 * if self.above.is_some() { -1 } else { 1 };
        self.surface.y = self.stand.y - m + top - away;
        let part = dirty.cut(Rect::new(0, 0, self.surface.w, self.surface.h));
        self.surface.present(if part.empty() { Rect::new(0, 0, 1, 1) } else { part });
    }

    /// Makes its window cover this part of the monitor, which starts at `left` on the screen.
    fn stand(&mut self, stand: Rect, frost: Frost, left: i32, k: f32) {
        let m = (MARGIN * k) as i32;
        self.surface.resize(stand.w + 2 * m, stand.h + 2 * m);
        self.surface.x = stand.x - m + left;
        (self.frost, self.stand, self.stale) = (frost, stand, true);
    }

    /// Sends it to a new place and size. Returns the part of the monitor its window has to cover until it is there.
    fn leave_for(&mut self, place: Rect) -> Rect {
        self.from = self.at();
        self.place = place;
        self.way = Glide::still(0.0);
        self.way.go(1.0, 280.0);
        self.from.join(place)
    }
}

/// The search field and its results.
#[derive(Default)]
pub struct Field {
    pub text: String,
    caret: usize,
    anchor: usize,
    pub rows: Vec<Row>,
    /// Files are among the rows.
    filed: bool,
    pick: usize,
    turn: u64,
    scope: Scope,
    /// The first result, or line of emoji, in view.
    base: usize,
    cells: Vec<usize>,
    /// It was opened from the overview, so open windows are what is looked for.
    windows: bool,
}

struct SearchPanel {
    bar: usize,
    surface: Surface,
    frost: Frost,
    place: Rect,
    open: Glide,
    height: Glide,
    closing: bool,
    blink: bool,
    /// The highlight's place, and which list it belongs to.
    pick: Glide,
    turn: u64,
    lit: f32,
    /// How far down the pixels are in use, and what the last paint touched.
    reach: i32,
    touched: Rect,
}

pub struct App {
    mode: Mode,
    host: HWND,
    script: Script,
    layout: Layout,
    commands: Vec<Command>,
    keys: Keys,
    kit: Kit,
    /// A picture chosen on the command line, instead of what is on the monitors.
    wallpaper: Option<String>,
    bars: Vec<Bar>,
    slots: Vec<Slot>,
    pub field: Field,
    emoji: Option<Emoji>,
    /// The window in use when search opened.
    before: Key,
    search: Option<SearchPanel>,
    panel: Option<Panel>,
    news: banner::News,
    overview: Option<overview::Overview>,
    switcher: Option<switcher::Switcher>,
    snip: Option<snip::Snip>,
    osd: Option<osd::Osd>,
    names: Vec<names::Plate>,
    /// Hidden windows kept for the next opening.
    spare: [Option<Surface>; 2],
    wm: Option<Wm>,
    /// Whether the next movement of the mouse is waited for.
    waits: bool,
    /// Whether the keyboard is looked at again in a moment.
    soon: bool,
    dock: Dock,
    tabs: Vec<(Tabs, Surface)>,
    catalog: Catalog,
    /// The picture of each program seen, by path and the name it gives itself.
    pictures: HashMap<(String, Option<String>), String>,
    files: Files,
    hover: Option<(Id, usize, usize)>,
    /// What the keys have chosen on the open panel.
    picked: Option<(u64, Rect)>,
    /// The slider in the user's hand, where the pointer has got to, and the last whole percentage told to
    /// the widget.
    drag: Option<u64>,
    carry: Option<carry::Carry>,
    /// Something on a board that the user moves.
    hand: Option<Hand>,
    pull: Option<i32>,
    pulled: Instant,
    told: f64,
    /// Parts of a notch of the wheel that have not added up to one yet.
    notch: f64,
    pressed: Option<(Id, usize, usize)>,
    /// Where the button went down.
    grip: (i32, i32),
    games: Games,
    /// A game is in front, and the bars show only what the layout keeps for that.
    gaming: bool,
    /// For previews.
    pretend: bool,
    /// Where along the bar a menu hangs.
    below: Option<i32>,
    /// Where the pointer was when search last heard of it.
    mouse: (i32, i32),
    /// The page the open panel was asked for.
    page: String,
    changed: bool,
    bars_off: bool,
    reloaded: bool,
    dimmed: bool,
    preparing: u8,
    /// Whether the search panel was drawn since the last frame.
    drawn: bool,
    /// When it was last checked whether apps or files have changed.
    looked: Instant,
    /// Milliseconds from the press of a shortcut until it was carried out, for the latest ones.
    answers: Vec<f32>,
    pub bench: Option<crate::bench::Bench>,
    pub done: bool,
    /// What the guard is told at the end: 0 when someone wanted it, so that nobody starts it again.
    pub code: u32,
    /// What is going on now began with a shortcut, so the screen is as the user sees it.
    by_key: bool,
    /// The tab the button went down on, and where. When it moves from there, its window is dragged.
    tab: Option<(Key, (i32, i32))>,
    /// How many monitors there were when the session was last written down.
    saved_on: usize,
}

/// Something on a board in the user's hand: which, where it was taken, where the pointer has got to, and whether it has left its place.
struct Hand {
    key: u64,
    from: (i32, i32),
    to: (i32, i32),
    fresh: bool,
    away: bool,
}

const NOWHERE: usize = usize::MAX;

fn wallpaper() -> String {
    let mut b = [0u16; 1024];
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            1024,
            Some(b.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    unsafe { PWSTR(b.as_mut_ptr()).to_string() }.unwrap_or_default()
}

/// How large things are on the main monitor.
fn main_scale() -> f32 {
    wnd::screens().iter().find(|s| s.main).map_or(1.0, |s| s.scale)
}

/// The window whose tab is at this place of a strip.
fn tab_at(t: &Tabs, x: i32) -> Key {
    t.keys[(x * t.keys.len() as i32 / t.area.w.max(1)).clamp(0, t.keys.len() as i32 - 1) as usize]
}

fn whole() -> Rect {
    Rect::new(0, 0, i32::MAX / 2, i32::MAX / 2)
}

impl App {
    pub fn new(mode: Mode, config: &Path, scale: Option<f32>, wall: Option<String>) -> Result<App, String> {
        let host = win::host(mode == Mode::Live && wnd::on_stage());
        hub::attach(host);
        let script = Script::new(config)?;
        // Previews and checks must not silently fall back to the shipped layout.
        let (layout, windows) = if mode == Mode::Memory {
            if let Some(e) = &script.appearance.error {
                return Err(e.clone());
            }
            (script.load_layout()?, script.load_windows()?)
        } else {
            (script.sure(Script::load_layout)?, script.sure(Script::load_windows)?)
        };
        let (commands, keys, dock) =
            (script.sure(Script::load_commands)?, script.sure(Script::load_keys)?, script.sure(Script::load_dock)?);
        let script_banner = script.sure(Script::load_banner)?;
        let scale = scale.unwrap_or_else(main_scale);
        let mut fonts = Fonts::new(&config.join("assets/Inter.ttc")).map_err(|e| e.to_string())?;
        fonts.select(&script.theme.font, script.theme.number("font_scale"));
        let kit = Kit { fonts, icons: Icons::new(config.join("assets/icons.tsv")), art: Art::default(), scale };
        glide::set_duration(script.theme.number("motion"));
        shots::set_scale(scale);
        let mut app = App {
            mode,
            host,
            layout,
            commands,
            keys,
            kit,
            script,
            wallpaper: wall,
            bars: Vec::new(),
            slots: Vec::new(),
            field: Field::default(),
            emoji: None,
            before: 0,
            search: None,
            panel: None,
            news: banner::News::new(script_banner),
            overview: None,
            switcher: None,
            snip: None,
            osd: None,
            names: Vec::new(),
            spare: [None, None],
            wm: None,
            waits: false,
            soon: false,
            dock: Dock::new(dock, mode != Mode::Memory),
            tabs: Vec::new(),
            catalog: Catalog::load(),
            pictures: HashMap::new(),
            files: Files::new(mode == Mode::Live),
            looked: Instant::now(),
            drawn: false,
            hover: None,
            picked: None,
            drag: None,
            carry: None,
            hand: None,
            pull: None,
            pulled: Instant::now(),
            told: -1.0,
            notch: 0.0,
            pressed: None,
            grip: (0, 0),
            games: Games::default(),
            gaming: false,
            pretend: false,
            below: None,
            page: String::new(),
            mouse: (0, 0),
            changed: false,
            bars_off: false,
            reloaded: false,
            dimmed: false,
            preparing: 0,
            answers: Vec::new(),
            bench: None,
            done: false,
            code: 0,
            by_key: false,
            tab: None,
            saved_on: 0,
        };
        app.raise_bars();
        if app.catalog.apps.is_empty() {
            app.preparing += 1;
            helper::prepare();
        }
        app.build();
        if mode == Mode::Live {
            app.go_live(windows);
        }
        app.windows_changed();
        Ok(app)
    }

    // ---- monitors ----

    /// The monitors, the main one first and the others from left to right.
    fn screens(&self) -> Vec<wnd::Screen> {
        let k = self.kit.scale;
        let one = |area| vec![wnd::Screen { name: String::new(), area, main: true, scale: k }];
        match self.mode {
            Mode::Live => {
                let mut s = wnd::screens();
                s.sort_by_key(|s| !s.main);
                s
            }
            Mode::Away => one(unsafe { Rect::new(0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }),
            Mode::Memory => one(Rect::new(0, 0, (2560.0 * k) as i32, (1440.0 * k) as i32)),
        }
    }

    /// From here on things are measured and drawn as large as this bar's monitor has them.
    fn on(&mut self, bar: usize) -> f32 {
        self.kit.scale = self.bars.get(bar).map_or(self.kit.scale, |b| b.scale);
        self.kit.scale
    }

    fn scale(&self, bar: usize) -> f32 {
        self.bars.get(bar).map_or(self.kit.scale, |b| b.scale)
    }

    /// The scale of the monitor with the open panel.
    fn panel_scale(&self) -> f32 {
        self.scale(self.panel.as_ref().map_or(0, |p| p.bar))
    }

    /// The corner of the screen that a bar's places are counted from.
    fn origin(&self, bar: usize) -> (i32, i32) {
        match self.mode {
            Mode::Away => (0, AWAY),
            _ => self.bars.get(bar).map_or((0, 0), |b| (b.area.x, b.area.y)),
        }
    }

    /// The window manager counts monitors from left to right; bars start with the main one.
    fn monitor_of(&self, bar: usize) -> usize {
        let area = self.bars[bar].area;
        self.wm.as_ref().and_then(|w| w.desk().monitors().iter().position(|m| m.area == area)).unwrap_or(bar)
    }

    fn bar_on(&self, monitor: usize) -> usize {
        let area = self.wm.as_ref().and_then(|w| w.desk().monitors().get(monitor)).map(|m| m.area);
        self.bars.iter().position(|b| Some(b.area) == area).unwrap_or(0)
    }

    /// Where the user is.
    fn here(&self) -> usize {
        self.wm.as_ref().map_or(0, |w| self.bar_on(w.command_monitor()))
    }

    fn raise_bars(&mut self) {
        let screens = self.screens();
        let tall = self.script.theme.number("bar_height") + 2.0 * self.script.theme.number("bar_margin");
        let mut old: Vec<Bar> = std::mem::take(&mut self.bars);
        for (i, s) in screens.iter().enumerate() {
            let (a, height) = (s.area, (tall * s.scale).round() as i32);
            let top = if self.mode == Mode::Away { AWAY } else { a.y };
            let place = Rect::new(a.x, top + if self.script.theme.bottom { a.h - height } else { 0 }, a.w, height);
            // Bars that exist keep their window, which Windows knows as the owner of the strip.
            let mut surface = if old.is_empty() {
                Surface::new(Id::Bar(i as u8), place, self.mode != Mode::Memory)
            } else {
                old.remove(0).surface
            };
            surface.resize(place.w, place.h);
            (surface.x, surface.y) = (place.x, place.y);
            self.bars.push(Bar {
                name: s.name.clone(),
                area: a,
                scale: s.scale,
                surface,
                wall: Wall::plain(self.script.theme.color("glass")),
                dirty: whole(),
                covered: false,
            });
        }
        if self.mode == Mode::Live {
            for b in old {
                unsafe { SHAppBarMessage(ABM_REMOVE, &mut app_bar(&b.surface)) };
            }
        }
        self.dock.screens(&self.bars.iter().map(|b| (b.area, b.scale)).collect::<Vec<_>>());
        self.dock.inset(self.script.theme.strip(self.bars_off).1);
        self.load_walls();
    }

    fn load_walls(&mut self) {
        let known = helper::walls();
        let mut missing = false;
        for b in &mut self.bars {
            let file = match &self.wallpaper {
                Some(w) => w.clone(),
                None => {
                    known.iter().find(|w| (w.0, w.1) == (b.area.x, b.area.y)).map_or_else(wallpaper, |w| w.2.clone())
                }
            };
            match Wall::load(&helper::map(&file)) {
                Some(mut w) => {
                    w.soften(self.script.theme.number("blur") as usize);
                    b.wall = w;
                }
                None => missing = true,
            }
            b.dirty = whole();
        }
        if (missing || (known.is_empty() && self.mode == Mode::Live)) && self.preparing < 4 {
            self.preparing += 1;
            helper::prepare_walls(self.wallpaper.as_deref());
        }
        self.dock.repaint();
    }

    pub fn preparing(&self) -> bool {
        self.preparing > 0
    }

    // ---- widgets ----

    /// Matches the slots to the layout. Widgets that stay keep their state.
    fn build(&mut self) {
        let active = self.panel.as_ref().map(|p| {
            let s = &self.slots[p.slot];
            (s.bar, s.widget.name.clone())
        });
        let mut old: Vec<Slot> = std::mem::take(&mut self.slots);
        let mut plan: Vec<(usize, u8, String)> = Vec::new();
        for bar in 0..self.bars.len() {
            let sides = if bar == 0 { &self.layout.main } else { &self.layout.other };
            for (g, l) in sides.iter().enumerate() {
                plan.extend(l.iter().map(|n| (bar, g as u8, n.clone())));
            }
        }
        for (bar, group, name) in plan {
            if let Some(i) = old.iter().position(|s| s.widget.name == name && s.bar == bar && s.group < MENU) {
                let mut s = old.remove(i);
                s.group = group;
                self.slots.push(s);
                continue;
            }
            match self.script.sure(|s| s.load_widget(&name)) {
                Ok(widget) => self.slots.push(Slot::new(widget, bar, group)),
                Err(e) => eprintln!("{e}"),
            }
        }
        match self.script.sure(Script::load_dock) {
            Ok(d) => self.slots.push(Slot::new(d.menu, 0, MENU)),
            Err(e) => eprintln!("{e}"),
        }
        if let Some(s) = old.into_iter().find(|s| s.group == EDITOR && s.bar < self.bars.len()) {
            self.slots.push(s);
        }
        if let Some((bar, name)) = active {
            self.hover = None;
            self.pressed = None;
            if let Some(next) = self.slots.iter().position(|s| s.widget.name == name && s.bar == bar) {
                self.panel.as_mut().unwrap().slot = next;
            } else {
                self.close_panel();
                self.panel = None;
            }
        }
        for i in 0..self.slots.len() {
            self.evaluate(i);
        }
        self.arrange(false);
        self.settle();
        tray::refresh();
    }

    fn evaluate(&mut self, i: usize) {
        if self.slots[i].group >= MENU {
            return;
        }
        let bar = self.slots[i].bar;
        let inner = self.script.theme.number("bar_height") * self.on(bar);
        let screen = self.monitor_of(bar) + 1;
        let s = &mut self.slots[i];
        // While a game is in front, what is not meant for that rests, and with it what it reads.
        let quiet = self.gaming && self.layout.game.as_ref().is_some_and(|g| !g.contains(&s.widget.name));
        if quiet {
            s.widget.reads.clear();
        }
        let (tree, complaint) = match if quiet { Ok(None) } else { self.script.view(&mut s.widget, screen) } {
            Ok(t) => (t, String::new()),
            Err(e) => (Some(complaint(&s.widget.name, self.script.theme.color("bad"))), e),
        };
        if complaint != s.complaint {
            if !complaint.is_empty() {
                eprintln!("{complaint}");
            }
            s.complaint = complaint;
        }
        let scene = match tree {
            Some(mut e) => {
                if e.pad == (0.0, 0.0) {
                    e.pad.0 = 14.0;
                }
                let w = self.kit.measure(&e, self.bars[bar].area.w as f32 / 2.0).0.max(inner);
                Some(self.kit.scene(&s.widget.name, &e, w, inner))
            }
            None => None,
        };
        let visible = scene.is_some();
        let scene = scene.unwrap_or_default();
        self.changed |= visible != s.visible || scene.w != s.live.scene.w;
        s.live.show(scene, visible && s.visible, None, self.kit.scale);
        s.visible = visible;
    }

    /// Finds each capsule's place; with `glide` they move there.
    fn arrange(&mut self, glide: bool) {
        for (bar, group) in (0..self.bars.len()).flat_map(|b| (0..3u8).map(move |g| (b, g))) {
            let k = self.bars[bar].scale;
            let (margin, gap) = (self.script.theme.number("bar_margin") * k, self.script.theme.number("gap") * k);
            let shown: Vec<usize> = (0..self.slots.len())
                .filter(|i| self.slots[*i].bar == bar && self.slots[*i].group == group && self.slots[*i].visible)
                .collect();
            let total: f32 = shown.iter().map(|i| self.slots[*i].live.scene.w as f32).sum::<f32>()
                + gap * shown.len().saturating_sub(1) as f32;
            let width = self.bars[bar].area.w as f32;
            let mut x = match group {
                0 => margin,
                1 => {
                    // Keep the centre true until a long side would cover it.
                    let side = |group| {
                        self.slots
                            .iter()
                            .filter(|s| s.bar == bar && s.visible && s.group == group)
                            .map(|s| s.live.scene.w as f32 + gap)
                            .sum::<f32>()
                            + margin
                    };
                    let (low, high) = (side(0), width - side(2) - total);
                    let middle = ((width - total) / 2.).round();
                    if low <= high { middle.clamp(low, high) } else { middle }
                }
                _ => width - margin - total,
            };
            for i in shown {
                let s = &mut self.slots[i];
                let w = s.live.scene.w as f32;
                if glide && s.w.to > 0.0 {
                    s.x.go(x, 260.0);
                    s.w.go(w, 260.0);
                } else {
                    s.x = Glide::still(x);
                    s.w = Glide::still(w);
                    if glide {
                        // It grows out of the gap its neighbours open, so that it never lies over them.
                        s.w.from = 0.0;
                        s.x.from = x + w * group as f32 / 2.0;
                        s.w.time = glide::duration(260.0);
                        s.x.time = s.w.time;
                    }
                }
                x += w + gap;
            }
        }
        for s in self.slots.iter_mut().filter(|s| !s.visible) {
            s.w = Glide::still(0.0);
        }
    }

    /// Sources that no view reads any more stop here.
    fn settle(&mut self) {
        let mut used = BTreeSet::new();
        for (i, s) in self.slots.iter_mut().enumerate() {
            // Nobody sees what a game covers, so it need not be kept up to date.
            if !self.bars[s.bar].covered {
                used.extend(&s.widget.reads);
            }
            if self.panel.as_ref().is_some_and(|p| p.slot == i && !p.closing) {
                used.extend(&s.widget.panel_reads);
            } else {
                s.widget.panel_reads.clear();
            }
        }
        hub::keep(&used);
    }

    fn refresh(&mut self, sources: &BTreeSet<usize>) {
        if sources.is_empty() {
            return;
        }
        self.again(sources, None);
    }

    /// Runs again every view that reads one of these sources, and those of one widget in any case.
    fn again(&mut self, sources: &BTreeSet<usize>, slot: Option<usize>) {
        for i in 0..self.slots.len() {
            if slot == Some(i)
                || (!self.bars[self.slots[i].bar].covered && !self.slots[i].widget.reads.is_disjoint(sources))
            {
                self.evaluate(i);
            }
        }
        if self
            .panel
            .as_ref()
            .is_some_and(|p| slot == Some(p.slot) || !self.slots[p.slot].widget.panel_reads.is_disjoint(sources))
        {
            self.fill_panel();
        }
        if std::mem::take(&mut self.changed) {
            self.arrange(true);
            // An open panel stays under its capsule.
            self.place_panel();
        }
        self.settle();
    }

    /// Runs a function from a config file, then whatever it asked the shell to do.
    fn run_lua(&mut self, name: &str, f: &mlua::Function, arg: impl mlua::IntoLuaMulti) {
        if let Err(e) = self.script.call(f, arg) {
            eprintln!("{name}: {e}");
        }
        for a in act::asked() {
            match a {
                Ask::Toggle(name, _) if name == "search" => self.toggle_search(),
                Ask::Menu(id) => self.menu_below(id as Key),
                Ask::CloseApps(keep) => {
                    if let Some(w) = &self.wm {
                        let named = |app: &str| {
                            let file = app
                                .to_lowercase()
                                .rsplit('\\')
                                .next()
                                .unwrap_or_default()
                                .trim_end_matches(".exe")
                                .to_string();
                            keep.iter().any(|k| *k.to_lowercase() == file)
                        };
                        w.wins.iter().filter(|(_, v)| !named(&v.app)).for_each(|(k, _)| wnd::close(*k));
                    }
                }
                Ask::Level => self.show_level(),
                Ask::Names => self.show_names(),
                // The guard starts it again after any end but one that was meant.
                Ask::End(again) => (self.done, self.code) = (true, if again { 3 } else { 0 }),
                Ask::Toggle(name, _) if name == "overview" => self.toggle_overview(),
                Ask::Toggle(name, _) if name == "snip" => self.start_snip(),
                Ask::Toggle(name, _) if name == "clipboard" => self.toggle_scope(Scope::Clips),
                Ask::Toggle(name, _) if name == "emoji" => self.toggle_scope(Scope::Emoji),
                Ask::Toggle(name, page) => self.toggle_page(&name, page),
                Ask::Search(text) => self.search_for(&text),
                Ask::Launch(name) => self.launch_named(&name),
                Ask::Wm(line) => self.window_command(&line),
                Ask::Front(program) => {
                    self.close_panel();
                    if let Some(w) = &mut self.wm {
                        let of = |app: &str| app.to_lowercase().rsplit('\\').next() == Some(&program);
                        let last = w.latest(|v| of(&v.app));
                        match last {
                            Some(k) => w.take(k, true),
                            // Its window is about to open.
                            None => helper::opens(&program),
                        }
                    }
                }
                Ask::App(what, key) => self.app_command(&what, &key),
                Ask::Quit(how, icon) => self.quit_icon(&icon, how),
                Ask::Notice(what, id) => self.notice_command(&what, id),
            }
        }
    }

    fn launch_named(&mut self, name: &str) {
        let Some(n) = self.catalog.named(name) else {
            return match name {
                "browser" => helper::open(&crate::apps::browser().unwrap_or_default()),
                _ => eprintln!("no app is called \"{name}\""),
            };
        };
        let id = self.catalog.apps[n].id.clone();
        match self.dock.items.iter().position(|i| i.key == id) {
            Some(i) => self.launch(i),
            None if self.reach(n) => {}
            None => helper::open(&Catalog::target(&id)),
        }
    }

    /// Opens an app that has more rights than what we open by its icon in the tray. A second copy of it would ask the first to show its window
    /// and go, and Windows does not let that through. False for any other, which is to be opened as usual.
    fn reach(&mut self, n: usize) -> bool {
        let all = self.running(n);
        let Some((icon, windows)) =
            all.iter().filter(|p| wnd::deaf(p.0)).find_map(|p| Some((tray::icon_of(p.0)?, &p.1)))
        else {
            return false;
        };
        match (windows.first(), &mut self.wm) {
            (Some(k), Some(w)) => w.take(*k, true),
            _ => {
                helper::opens(&Catalog::target(&self.catalog.apps[n].id));
                tray::click(&icon, false);
            }
        }
        true
    }

    /// Runs a widget's handler, then redraws that widget.
    fn call(&mut self, slot: usize, f: &mlua::Function, arg: impl mlua::IntoLuaMulti) {
        let name = self.slots.get(slot).map_or("commands".to_string(), |s| s.widget.name.clone());
        self.run_lua(&name, f, arg);
        if name == "appearance" && self.editor_request() {
            return;
        }
        self.again(&hub::assumed(), Some(slot).filter(|s| *s < self.slots.len()));
    }

    // ---- windows ----

    fn window_command(&mut self, line: &str) {
        if matches!(line, "switch next" | "switch previous") {
            return self.switch_once(line == "switch previous");
        }
        if line == "bar" {
            self.bars_off = !self.bars_off;
            let (top, bottom) = self.script.theme.strip(self.bars_off);
            self.dock.inset(bottom);
            if self.mode == Mode::Live {
                self.reserve();
            }
            let dock = self.dock_height();
            if let Some(w) = &mut self.wm {
                (w.set.top, w.set.bottom) = (top, bottom + dock);
                w.refit();
            }
            return self.windows_changed();
        }
        if let Some(w) = &mut self.wm {
            match line {
                "grab move" => w.grab(false),
                "grab size" => w.grab(true),
                _ if !w.run(line) => eprintln!("unknown window command \"{line}\""),
                _ => {}
            }
        }
    }

    fn app_command(&mut self, what: &str, key: &str) {
        let Some(i) = self.dock.items.iter().position(|i| i.key == key) else { return };
        match what {
            "new" => self.launch(i),
            "pin" | "unpin" => {
                self.dock.pin(key, what == "pin");
                self.windows_changed();
            }
            "quit" => self.dock.items[i].windows.iter().for_each(|k| wnd::close(*k)),
            _ => eprintln!("unknown app action \"{what}\""),
        }
        self.close_panel();
    }

    /// Has the app list and the file index checked, and made anew if they are out of date.
    fn look(&mut self) {
        if self.mode == Mode::Live {
            self.looked = Instant::now();
            self.files.look();
        }
    }

    fn launch(&mut self, i: usize) {
        let key = self.dock.items[i].key.clone();
        if let Some(n) = self.catalog.apps.iter().position(|a| a.id == key) {
            if !self.reach(n) {
                helper::open(&Catalog::target(&key));
            }
            self.catalog.used(&key);
        } else {
            helper::open(&key);
        }
        self.dock.launching(i);
    }

    /// The bar, the dock and the tabs follow what the window manager did.
    fn windows_changed(&mut self) {
        let mut pictures = std::mem::take(&mut self.pictures);
        let mut picture = |exe: &str, id: &Option<String>| {
            let at = (exe.to_string(), id.clone());
            pictures
                .entry(at)
                .or_insert_with(|| {
                    self.catalog.of(exe, id.as_deref()).map_or(format!("exe:{exe}"), |n| format!("app:{n}"))
                })
                .clone()
        };
        let list = match &self.wm {
            Some(w) => {
                let cell = std::cell::RefCell::new(&mut picture);
                let v = w.report(|w| (cell.borrow_mut())(&w.app, &w.id));
                self.dock.sync(w.wins.iter().map(|(k, w)| (*k, w.app.as_str(), w.id.as_deref())), &self.catalog);
                if self.catalog.pins != self.dock.pins {
                    self.catalog.pins = self.dock.pins.clone();
                }
                v
            }
            None => {
                // Previews show the windows that are really there, without touching them.
                let mut found: Vec<(Key, String, Option<String>)> = Vec::new();
                if self.mode == Mode::Memory {
                    found = wnd::all()
                        .into_iter()
                        .filter(|k| wnd::cloaked(*k) == 0 && wnd::sort(*k).is_some())
                        .map(|k| (k, wnd::program(k), wnd::app_id(k)))
                        .collect();
                }
                self.dock.sync(found.iter().map(|(k, e, i)| (*k, e.as_str(), i.as_deref())), &self.catalog);
                let front = wnd::front();
                let windows = found
                    .iter()
                    .take(5)
                    .map(|(k, e, i)| {
                        Value::Map(vec![
                            ("id".into(), (*k as f64).into()),
                            ("icon".into(), picture(e, i).into()),
                            ("focused".into(), (*k == front).into()),
                        ])
                    })
                    .collect();
                let one = |n: f64, active: bool, w: Vec<Value>| {
                    Value::Map(vec![
                        ("index".into(), n.into()),
                        ("name".into(), format!("{n}").into()),
                        ("screen".into(), 1.0.into()),
                        ("active".into(), active.into()),
                        ("windows".into(), Value::List(w)),
                    ])
                };
                Value::List(vec![one(1.0, true, windows)])
            }
        };
        self.pictures = pictures;
        keys::game(self.wm.as_ref().and_then(|w| w.desk().get(w.focused())).is_some_and(|w| w.full() == wm::Full::Own));
        let changed: BTreeSet<usize> = hub::deliver("workspaces", vec![("list", list)]).into_iter().collect();
        for b in 0..self.bars.len() {
            let m = self.monitor_of(b);
            let covered = self.bars_off || self.wm.as_ref().is_some_and(|w| w.covered(m));
            let bar = &mut self.bars[b];
            if covered != bar.covered {
                bar.covered = covered;
                bar.dirty = whole();
                if covered {
                    bar.surface.hide();
                } else {
                    // It has missed whatever happened meanwhile.
                    (0..self.slots.len())
                        .filter(|i| self.slots[*i].bar == b)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .for_each(|i| self.evaluate(i));
                    self.arrange(false);
                }
                self.settle();
            }
        }
        self.refresh(&changed);
        if self.mode == Mode::Live {
            // Written down once things have been quiet for a moment.
            unsafe { SetTimer(Some(self.host), 7, 2500, None) };
        }
        self.follow_game();
        self.paint_tabs();
        self.refresh_overview();
        self.refresh_switcher();
        // The menu of an app follows its windows.
        if let Some(p) = self.panel.as_ref().filter(|p| !p.closing && self.slots[p.slot].group == MENU) {
            let key = match &p.about {
                Value::Map(m) => m.iter().find(|e| e.0 == "key").map(|e| e.1.clone()),
                _ => None,
            };
            match self.dock.items.iter().position(|i| key == Some(Value::Text(i.key.clone()))) {
                Some(i) => {
                    let about = self.about_app(i);
                    self.panel.as_mut().unwrap().about = about;
                    self.fill_panel();
                }
                None => self.close_panel(),
            }
        }
    }

    /// Notices whether a game is in front, or runs behind something else.
    fn follow_game(&mut self) {
        let mut found: Option<(Key, String, Option<String>, bool)> = None;
        if let Some(w) = &self.wm {
            for (k, v) in &w.wins {
                let front = *k == w.focused();
                // A preview needs to know about games behind the first one, too.
                if self.games.has(&v.app) && (front || found.is_none()) {
                    found = Some((*k, v.app.clone(), v.id.clone(), front));
                }
            }
        } else if self.mode == Mode::Memory {
            found = wnd::all()
                .into_iter()
                .map(|k| (k, wnd::program(k)))
                .find(|(_, exe)| self.games.has(exe))
                .map(|(k, exe)| (k, exe, wnd::app_id(k), false));
        }
        let front = self.pretend || found.as_ref().is_some_and(|f| f.3);
        let values = match &found {
            Some((k, exe, id, _)) => {
                let name = self
                    .catalog
                    .of(exe, id.as_deref())
                    .map_or_else(|| wnd::app_name(exe), |n| self.catalog.apps[n].name.clone());
                vec![
                    ("running", true.into()),
                    ("front", front.into()),
                    ("name", name.into()),
                    ("since", games::since(wnd::pid(*k)).map_or(Value::Nil, Value::Num)),
                ]
            }
            None => vec![("running", front.into()), ("front", front.into())],
        };
        let changed: BTreeSet<usize> = hub::deliver("game", values).into_iter().collect();
        if front != self.gaming {
            self.gaming = front;
            for i in 0..self.slots.len() {
                if !self.bars[self.slots[i].bar].covered {
                    self.evaluate(i);
                }
            }
            if std::mem::take(&mut self.changed) {
                self.arrange(true);
                self.place_panel();
            }
            self.settle();
        }
        self.refresh(&changed);
    }

    pub fn pretend_game(&mut self) {
        self.pretend = true;
        self.windows_changed();
    }

    fn about_app(&self, i: usize) -> Value {
        let item = &self.dock.items[i];
        let front = self.wm.as_ref().map_or(0, Wm::focused);
        let windows = item
            .windows
            .iter()
            .map(|k| {
                Value::Map(vec![
                    ("id".into(), (*k as f64).into()),
                    ("title".into(), wnd::title(*k).into()),
                    ("focused".into(), (*k == front).into()),
                    ("small".into(), wnd::minimised(*k).into()),
                ])
            })
            .collect();
        Value::Map(vec![
            ("key".into(), item.key.clone().into()),
            ("name".into(), item.name.clone().into()),
            ("pinned".into(), item.pinned.into()),
            ("windows".into(), Value::List(windows)),
        ])
    }

    /// Tabs above each group of windows.
    fn paint_tabs(&mut self) {
        let Some(w) = &self.wm else { return };
        let want = w.tabs();
        // One that has no group any more is only hidden: a tab may have been taken from it, and with its window Windows would forget
        // that a button is down.
        for (_, s) in self.tabs.iter_mut().skip(want.len()) {
            s.hide();
        }
        for (n, (t, k)) in want.into_iter().enumerate() {
            if self.tabs.len() == n {
                self.tabs.push((t.clone(), Surface::new(Id::Tabs(n as u8), t.area, true)));
            }
            let (old, s) = &mut self.tabs[n];
            *old = t.clone();
            s.resize(t.area.w.max(1), t.area.h.max(1));
            (s.x, s.y) = (t.area.x, t.area.y);
            let theme = &self.script.theme;
            let (gap, high) = ((6.0 * k) as i32, t.area.h - (4.0 * k) as i32);
            let each = (t.area.w - gap * (t.keys.len() as i32 - 1)) / t.keys.len() as i32;
            let mut c = s.canvas();
            c.clear(Rect::new(0, 0, t.area.w, t.area.h));
            for (i, key) in t.keys.iter().enumerate() {
                let r = Rect::new(i as i32 * (each + gap), 0, each, high);
                let on = i == t.shown;
                c.fill(r, 10.0 * k, theme.color("glass").fade(0.86));
                c.fill(r, 10.0 * k, theme.color(if on { "selected" } else { "fill" }));
                if on && *key == w.focused() {
                    c.focus(r, 10.0 * k, k.round().max(1.0) as i32, w.set.ring);
                }
                let l = self.kit.fonts.fit(
                    &wnd::title(*key),
                    Style::new(11.0 * k, if on { 600 } else { 400 }, false),
                    r.w as f32 - 20.0 * k,
                );
                self.kit.fonts.draw(
                    &mut c,
                    &l,
                    r.x as f32 + (r.w as f32 - l.width) / 2.0,
                    (r.h as f32 - l.height) / 2.0,
                    theme.color(if on { "text" } else { "dim" }),
                );
            }
            s.present(Rect::new(0, 0, t.area.w, t.area.h));
            if let Some(h) = s.hwnd {
                let _ = unsafe {
                    SetWindowPos(
                        h,
                        Some(wnd::hwnd(t.keys[t.shown])),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    )
                };
            }
        }
        let strips = self.tabs.iter().filter_map(|(_, s)| s.hwnd).collect();
        if let Some(w) = &mut self.wm {
            w.hung(strips);
        }
    }

    fn chord(&mut self, n: usize) {
        match n {
            keys::SWITCH_NEXT | keys::SWITCH_PREVIOUS => return self.cycle(n == keys::SWITCH_PREVIOUS),
            keys::SWITCH_ACCEPT | keys::SWITCH_CANCEL => return self.finish_switcher(n == keys::SWITCH_ACCEPT),
            _ => {}
        }
        if let Some(w) = self.wm.as_mut().filter(|_| n >= keys::REST) {
            match n {
                keys::LET_GO => w.let_go(),
                keys::READY => w.ready(),
                _ => w.rest(),
            }
            return;
        }
        if let Some(w) = &mut self.wm {
            w.follow_pointer();
            w.pressed();
        }
        // Escape lets a window in the hand go back.
        let escape = self.keys.list.get(n).is_some_and(|s| s.chord.ends_with("esc"));
        if escape && self.wm.as_mut().is_some_and(Wm::call_off) {
            return;
        }
        match self.keys.list.get(n).map(|s| &s.run) {
            // With something of ours open, that is what is to close, not the window behind it.
            Some(Run::Wm(line)) if line == "close" && self.holder().is_some() => self.close_all(),
            Some(Run::Wm(line)) => {
                let line = line.clone();
                self.window_command(&line);
                // Whoever goes elsewhere is done here.
                self.close_all();
            }
            Some(Run::Lua(f)) => {
                let f = f.clone();
                self.run_lua("keys.lua", &f, 0.0);
                self.refresh(&hub::assumed());
            }
            None => {}
        }
    }

    // ---- painting ----

    fn capsule(&self, s: &Slot) -> Rect {
        let k = self.scale(s.bar);
        let y = (self.script.theme.number("bar_margin") * k).round() as i32;
        Rect::new(
            s.x.now().round() as i32,
            y,
            s.w.now().round() as i32,
            (self.script.theme.number("bar_height") * k).round() as i32,
        )
    }

    /// Draws what changed on a bar. Returns the part to show, and whether something there still moves.
    fn paint_bar(&mut self, bar: usize) -> (Rect, bool) {
        let k = self.on(bar);
        let reach = (10.0 * k) as i32;
        let size = Rect::new(0, 0, self.bars[bar].surface.w, self.bars[bar].surface.h);
        let whole = std::mem::take(&mut self.bars[bar].dirty);
        // Separate places are drawn separately: what lies between them has not changed.
        let mut parts: Vec<Rect> = if whole.empty() { Vec::new() } else { vec![whole.cut(size)] };
        let mut moving = false;
        for i in 0..self.slots.len() {
            if self.slots[i].bar != bar || self.slots[i].group >= MENU {
                continue;
            }
            let r = if self.slots[i].visible { self.capsule(&self.slots[i]) } else { Rect::default() };
            let s = &mut self.slots[i];
            let (inner, busy) = s.live.step();
            moving |= busy || s.x.moving() || s.w.moving() || s.glow.moving() || s.down.moving();
            let lit = s.glow.now() + s.down.now();
            if r != s.drawn {
                parts.push(s.drawn.join(r).grow(reach).cut(size));
                s.drawn = r;
            } else if lit != s.lit {
                parts.push(r);
            } else if !inner.empty() {
                parts.push(inner.shift(r.x + (r.w - s.live.scene.w) / 2, r.y).cut(r));
            }
            s.lit = lit;
        }
        parts.retain(|p| !p.empty());
        // Those that touch become one.
        let mut n = 0;
        while n < parts.len() {
            match (n + 1..parts.len()).find(|m| !parts[n].cut(parts[*m]).empty()) {
                Some(m) => {
                    let other = parts.swap_remove(m);
                    parts[n] = parts[n].join(other);
                    n = 0;
                }
                None => n += 1,
            }
        }
        let b = &mut self.bars[bar];
        let (tint, light) = (self.script.theme.color("glass"), self.script.theme.number("glass_light"));
        let screen = (b.area.w, b.area.h);
        let offset = if self.script.theme.bottom { b.area.h - b.surface.h } else { 0 };
        let mut c = b.surface.canvas();
        for part in &parts {
            c.clip = *part;
            c.clear(*part);
            for s in self.slots.iter().filter(|s| s.bar == bar && s.group < MENU) {
                let r = s.drawn;
                if r.w < 4 || r.grow(reach).cut(*part).empty() {
                    continue;
                }
                let radius = (r.h as f32 / 2.0).min(self.script.theme.number("bar_radius") * k);
                c.shadow(r.shift(0, (2.0 * k) as i32).grow(-(2.0 * k) as i32), 4.0 * k, 0.4);
                // Only as much glass as is needed.
                let need = r.cut(*part);
                if need.empty() {
                    continue;
                }
                let frost = b.wall.frost(need.shift(0, offset), screen, tint, light, r.y + offset, (40.0 * k) as i32);
                glass::pane(&mut c, r, radius, &frost, need.x, need.y, k);
                if s.lit > 0.0 && (s.widget.click.is_some() || s.widget.has_panel()) {
                    c.fill(r, radius, self.script.theme.color("hover").fade(s.lit.min(2.0) * 0.8));
                }
                c.clip = need;
                s.live.paint(&mut self.kit, &mut c, r.x + (r.w - s.live.scene.w) / 2, r.y);
                c.clip = *part;
            }
        }
        (parts.iter().fold(Rect::default(), |a, p| a.join(*p)), moving)
    }

    /// Draws what changed on the panel. Returns that part of its window, and whether something still moves.
    fn paint_panel(&mut self) -> (Rect, bool) {
        self.on(self.panel.as_ref().map_or(0, |p| p.bar));
        self.panel.as_mut().map(|p| p.paint(&mut self.kit, &self.script.theme)).unwrap_or_default()
    }

    // ---- widget panels ----

    pub fn toggle_panel(&mut self, name: &str) {
        self.toggle_page(name, String::new());
    }

    pub fn toggle_page(&mut self, name: &str, page: String) {
        if name == "appearance" {
            return self.toggle_editor(page);
        }
        let has = |s: &Slot| s.widget.name == name && s.group != MENU && s.widget.has_panel();
        let here = self.here();
        // The widget on the monitor in use, or the one there is. It need not have a capsule just now.
        let slot = self
            .slots
            .iter()
            .position(|s| has(s) && s.bar == here)
            .or_else(|| self.slots.iter().position(|s| has(s) && s.visible))
            .or_else(|| self.slots.iter().position(has));
        self.toggle_slot(slot, page);
    }

    fn toggle_slot(&mut self, slot: Option<usize>, page: String) {
        let open = self.panel.as_ref().filter(|p| !p.closing).map(|p| (p.slot, p.bar, p.above.is_some()));
        let Some(i) = slot.filter(|i| open.map(|o| o.0) != Some(*i)) else {
            // The same widget on another page goes there instead of closing.
            if let (Some(i), Some((o, _, _)), false) = (slot, open, page.is_empty()) {
                if i == o && self.page != page {
                    return self.turn(i, page);
                }
            }
            return self.close_panel();
        };
        let bar = self.slots[i].bar;
        if self.slots[i].group != EDITOR && self.panel.as_ref().is_some_and(|p| self.slots[p.slot].group == EDITOR) {
            self.close_panel();
            self.open_panel(i, bar, page.into(), None);
            self.discard_editor();
            return;
        }
        match open {
            // One panel turns into the other.
            Some((_, b, false)) if b == bar => self.turn(i, page),
            _ => {
                self.close_panel();
                self.page = page.clone();
                self.open_panel(i, bar, page.into(), None);
            }
        }
    }

    /// Shows another widget, or another page, in the panel that is open.
    fn turn(&mut self, slot: usize, page: String) {
        let Some((bar, was)) = self.panel.as_ref().map(|p| (p.bar, p.slot)) else { return };
        self.page = page.clone();
        let Some((scene, place)) = self.panel_scene(slot, bar, &page.into(), None) else { return self.close_panel() };
        let side = (slot != was).then(|| {
            if self.slots[slot].visible { (self.slots[slot].x.to - self.slots[was].x.to).signum() } else { 1.0 }
        });
        let p = self.panel.as_mut().unwrap();
        p.slot = slot;
        // What a menu was about is no matter of this one.
        p.about = Value::Nil;
        p.live.let_go();
        p.live.show(scene, true, side, self.kit.scale);
        (self.drag, self.hand) = (None, None);
        self.move_panel(place);
        self.settle();
    }

    /// The menu of an app, above its icon on the dock.
    fn open_menu(&mut self, view: usize, i: usize) {
        let Some(slot) = self.slots.iter().position(|s| s.group == MENU) else { return };
        self.close_panel();
        let (x, y) = self.dock.anchor(view, i);
        let (ox, oy) = self.origin(view);
        let about = self.about_app(i);
        self.open_panel(slot, view, about, Some((x - ox, y - oy)));
        self.dock.held = Some(view);
    }

    /// The same menu below the bar, for a window's icon there.
    fn menu_below(&mut self, k: Key) {
        let Some(i) = self.dock.items.iter().position(|i| i.windows.contains(&k)) else { return };
        let Some(slot) = self.slots.iter().position(|s| s.group == MENU) else { return };
        self.close_panel();
        let bar = self.here();
        let about = self.about_app(i);
        self.below = Some(wnd::pointer().0 - self.origin(bar).0);
        self.open_panel(slot, bar, about, None);
    }

    fn open_panel(&mut self, slot: usize, bar: usize, about: Value, above: Option<(i32, i32)>) {
        self.leave_overview(None);
        self.close_search();
        let Some((scene, place)) = self.panel_scene(slot, bar, &about, above) else { return };
        let m = (MARGIN * self.on(bar)) as i32;
        let frost = self.frost_panel(bar, place, place.y);
        let (ox, oy) = self.origin(bar);
        // One that is on its way out is taken up again.
        let old = self.panel.take();
        let begin = old.as_ref().map_or(0.0, |p| p.open.now());
        let r = place.grow(m).shift(ox, oy);
        let surface = match old {
            Some(p) => p.surface.wake(r),
            None => self.surface(Id::Panel, r),
        };
        // The first frame already shows something.
        let mut open = Glide::still(begin.max(0.35));
        open.go(1.0, 220.0);
        // The page is only for opening; from then on the widget keeps track itself.
        let about = if self.slots[slot].group == MENU { about } else { Value::Nil };
        let mut live = Live::default();
        live.show(scene, false, None, self.kit.scale);
        self.panel = Some(Panel {
            slot,
            bar,
            about,
            above,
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
        (self.drag, self.pull, self.picked, self.hand) = (None, None, None, None);
        self.settle();
        self.paint_panel();
        self.present_panel(whole());
        self.keyboard();
        self.make_way();
    }

    fn surface(&mut self, id: Id, r: Rect) -> Surface {
        match self.spare[(id == Id::Panel) as usize].take() {
            Some(s) => s.wake(r),
            None => Surface::new(id, r, self.mode != Mode::Memory),
        }
    }

    fn frost_panel(&self, bar: usize, r: Rect, top: i32) -> Frost {
        let b = &self.bars[bar];
        b.wall.frost(
            r,
            (b.area.w, b.area.h),
            self.script.theme.color("panel"),
            self.script.theme.number("panel_light"),
            top,
            (SHEEN * b.scale) as i32,
        )
    }

    fn panel_scene(
        &mut self,
        slot: usize,
        bar: usize,
        about: &Value,
        above: Option<(i32, i32)>,
    ) -> Option<(Scene, Rect)> {
        let k = self.on(bar);
        let width = self.slots[slot].widget.panel_width;
        let screen = self.monitor_of(bar) + 1;
        let tree = match self.script.panel(&mut self.slots[slot].widget, about.clone(), screen) {
            Ok(t) => t,
            Err(e) => {
                if self.slots[slot].complaint != e {
                    eprintln!("{e}");
                    self.slots[slot].complaint = e;
                }
                Some(complaint(&self.slots[slot].widget.name, self.script.theme.color("bad")))
            }
        };
        let mut e = tree?;
        if e.pad == (0.0, 0.0) {
            e.pad = (16.0, 16.0);
        }
        e.width = Some(width);
        let (w, h) = self.kit.measure(&e, width * k);
        let scene = self.kit.scene(&self.slots[slot].widget.name, &e, w, h);
        let place = self.panel_place(slot, bar, above, (scene.w, scene.h));
        Some((scene, place))
    }

    fn panel_place(&self, slot: usize, bar: usize, above: Option<(i32, i32)>, (w, h): (i32, i32)) -> Rect {
        let k = self.bars[bar].scale;
        let edge = (self.script.theme.number("bar_margin") * k) as i32;
        let right = (self.bars[bar].area.w - edge - w).max(edge);
        let area = self.bars[bar].area;
        if self.slots[slot].group == EDITOR {
            return Rect::new((area.w - w) / 2, (area.h - h) / 2, w, h);
        }
        let y = self.panel_top(bar, h);
        match above {
            Some((x, y)) => Rect::new((x - w / 2).clamp(edge, right), y - h - (12.0 * k) as i32, w, h),
            None if self.slots[slot].group == MENU => {
                let x = self.below.unwrap_or(edge + w / 2);
                Rect::new((x - w / 2).clamp(edge, right), y, w, h)
            }
            None if !self.slots[slot].visible => {
                // Without a capsule it stays where it is, or opens in the corner.
                let now = self
                    .panel
                    .as_ref()
                    .filter(|p| !p.closing && p.slot == slot && p.bar == bar)
                    .map(|p| p.place.x + p.place.w / 2 - w / 2);
                Rect::new(now.unwrap_or(right).clamp(edge, right), y, w, h)
            }
            None => {
                // Where the capsule will come to rest, should it be moving.
                let (at, wide) = (self.slots[slot].x.to, self.slots[slot].w.to);
                Rect::new(((at + wide / 2.0) as i32 - w / 2).clamp(edge, right), y, w, h)
            }
        }
    }

    /// Runs the open panel's view again.
    fn fill_panel(&mut self) {
        let Some((slot, bar, about, above)) =
            self.panel.as_ref().filter(|p| !p.closing).map(|p| (p.slot, p.bar, p.about.clone(), p.above))
        else {
            return;
        };
        let Some((scene, place)) = self.panel_scene(slot, bar, &about, above) else { return self.close_panel() };
        self.panel.as_mut().unwrap().live.show(scene, true, None, self.kit.scale);
        self.move_panel(place);
        self.pick_again();
    }

    /// Keeps the panel by its capsule.
    fn place_panel(&mut self) {
        let Some((slot, bar, above, size)) = self
            .panel
            .as_ref()
            .filter(|p| !p.closing)
            .map(|p| (p.slot, p.bar, p.above, (p.live.scene.w, p.live.scene.h)))
        else {
            return;
        };
        let place = self.panel_place(slot, bar, above, size);
        self.move_panel(place);
    }

    /// Sends the panel to a new place and size.
    fn move_panel(&mut self, place: Rect) {
        let Some(p) = self.panel.as_mut().filter(|p| p.place != place) else { return };
        let stand = p.leave_for(place);
        self.stand_panel(stand);
        self.make_way();
    }

    /// Makes the panel's window cover this part of the monitor.
    fn stand_panel(&mut self, stand: Rect) {
        let Some((bar, top)) = self.panel.as_ref().filter(|p| p.stand != stand).map(|p| (p.bar, p.place.y)) else {
            return;
        };
        let frost = self.frost_panel(bar, stand, top);
        let left = self.origin(bar).0;
        let k = self.scale(bar);
        self.panel.as_mut().unwrap().stand(stand, frost, left, k);
    }

    fn present_panel(&mut self, dirty: Rect) {
        let top = self.panel.as_ref().map_or(0, |p| self.origin(p.bar).1);
        let k = self.panel_scale();
        if let Some(p) = &mut self.panel {
            p.present(k, top, dirty);
        }
    }

    pub fn close_panel(&mut self) {
        if self.drag.is_some() && self.script.appearance.editor.is_some() {
            self.save_editor();
        }
        if let Some(p) = self.panel.as_mut().filter(|p| !p.closing) {
            p.closing = true;
            p.open.go(0.0, 120.0);
            p.live.let_go();
            p.live.hover(None);
            if self.mode == Mode::Memory {
                self.panel = None;
            }
            self.dock.held = None;
            (self.drag, self.pull, self.hand) = (None, None, None);
            self.settle();
            self.make_way();
        }
    }

    // ---- pointer ----

    fn target(&self, id: Id, x: i32, y: i32) -> Option<(Id, usize, usize)> {
        match id {
            Id::Bar(b) => {
                let i = self.slots.iter().position(|s| s.bar == b as usize && s.group != MENU && s.drawn.has(x, y))?;
                let s = &self.slots[i];
                Some((
                    id,
                    i,
                    s.live
                        .scene
                        .hit(x - s.drawn.x - (s.drawn.w - s.live.scene.w) / 2, y - s.drawn.y, |h| {
                            h.click.is_some() || h.hover.is_some()
                        })
                        .unwrap_or(NOWHERE),
                ))
            }
            Id::Panel => {
                let p = self.panel.as_ref().filter(|p| !p.closing)?;
                let (x, y) = p.inside(x, y, (MARGIN * self.scale(p.bar)) as i32);
                Some((
                    id,
                    p.slot,
                    p.live
                        .scene
                        .hit(x, y, |h| h.click.is_some() || h.change.is_some() || h.drag.is_some() || h.shift.is_some())
                        .unwrap_or(NOWHERE),
                ))
            }
            _ => None,
        }
    }

    fn point(&mut self, id: Id, at: Option<(i32, i32)>) {
        match id {
            Id::Search => {
                // Windows also reports a pointer that rests while the window below it changes.
                if at.is_none() || std::mem::replace(&mut self.mouse, wnd::pointer()) == wnd::pointer() {
                    return;
                }
                if let Some(i) = at.and_then(|(x, y)| self.row_at(x, y)).filter(|i| *i != self.field.pick) {
                    self.field.pick = i;
                    self.paint_search();
                    self.present_search(true);
                }
                return;
            }
            Id::Dock(v) => return self.dock.point(v as usize, at.map(|(x, _)| x + self.dock.left(v as usize))),
            Id::Edge(v) => {
                if at.is_some() {
                    self.dock.call(v as usize);
                }
                return;
            }
            _ => {}
        }
        if id == Id::Panel && self.picked.is_some() {
            // The keys have chosen something; the pointer takes over once it really moves.
            if at.is_none() || self.mouse == wnd::pointer() {
                return;
            }
            self.picked = None;
            if let Some(p) = &mut self.panel {
                p.live.hover(None);
            }
        }
        let now = at.and_then(|(x, y)| self.target(id, x, y));
        if now == self.hover || (now.is_none() && self.hover.is_none_or(|h| h.0 != id)) {
            return;
        }
        let was = std::mem::replace(&mut self.hover, now);
        if let Some((Id::Bar(_), i, _)) = was.filter(|w| now.is_none_or(|n| (n.0, n.1) != (w.0, w.1))) {
            if let Some(s) = self.slots.get_mut(i) {
                s.glow.go(0.0, 220.0);
                s.down.go(0.0, 220.0);
                s.live.hover(None);
            }
        }
        if let (Some((Id::Panel, ..)), Some(p)) = (was, &mut self.panel) {
            p.live.hover(None);
        }
        match now {
            Some((Id::Bar(_), i, h)) => {
                self.slots[i].glow.go(1.0, 90.0);
                self.slots[i].live.hover(Some(h).filter(|h| *h != NOWHERE));
            }
            Some((Id::Panel, _, h)) => self.panel.as_mut().unwrap().live.hover(Some(h).filter(|h| *h != NOWHERE)),
            _ => {}
        }
    }

    /// Brings the slider in the user's hand to where the pointer has got to.
    fn slide(&mut self, x: i32) {
        let m = (MARGIN * self.panel_scale()) as i32;
        let Some(p) = &mut self.panel else { return };
        let Some(i) = self.drag.and_then(|key| p.live.scene.hits.iter().position(|h| h.key == key)) else { return };
        let h = &p.live.scene.hits[i];
        let v = ((p.inside(x, 0, m).0 - h.rect.x) as f64 / h.rect.w.max(1) as f64).clamp(0.0, 1.0);
        let (slot, change) = (p.slot, h.change.clone());
        p.live.hold(i, v as f32);
        self.pulled = Instant::now();
        // The slider goes everywhere; the widget is told whole percentages.
        let v = (v * 100.0).round();
        if let Some(f) = change.filter(|_| v != self.told) {
            self.told = v;
            self.call(slot, &f, v);
        }
    }

    /// Tells a part of a board how far it has been moved, in the units of widgets.
    fn follow_hand(&mut self, end: bool) {
        let k = self.panel_scale();
        let (Some(h), Some(p)) = (&mut self.hand, &mut self.panel) else { return };
        h.fresh = false;
        let (x, y) = ((h.to.0 - h.from.0) as f64 / k as f64, (h.to.1 - h.from.1) as f64 / k as f64);
        if !h.away {
            // A hand that only clicks trembles too.
            if x.abs().max(y.abs()) < 4.0 {
                return;
            }
            h.away = true;
            p.live.press(None);
            p.live.carry(h.key);
        }
        if end {
            p.live.let_go();
        }
        self.pulled = Instant::now();
        let Some(f) = p.live.scene.hits.iter().find(|i| i.key == h.key).and_then(|i| i.shift.clone()) else { return };
        let slot = p.slot;
        self.call(slot, &f, (x, y, end));
    }

    /// Moves a slider without holding it: by the wheel or by a key.
    fn nudge(&mut self, hit: usize, by: f64) {
        let Some(p) = &self.panel else { return };
        let Some(((f, from), now)) =
            p.live.scene.hits.get(hit).and_then(|h| h.change.clone().map(|c| (c, h.from))).zip(p.live.level(hit))
        else {
            return;
        };
        let v = ((from.unwrap_or(now) as f64 * 100.0).round() + by).clamp(0.0, 100.0);
        if self.slots[p.slot].group == EDITOR {
            self.call(p.slot, &f, (v, by));
        } else {
            self.call(p.slot, &f, v);
        }
    }

    fn press(&mut self, id: Id, x: i32, y: i32) {
        if let Id::Dock(v) = id {
            let at = x + self.dock.left(v as usize);
            // An icon in the hand may leave the dock; its release must still be heard.
            if let Some(h) = self.dock.window(v as usize) {
                unsafe { SetCapture(h) };
            }
            return self.dock.press(v as usize, at);
        }
        if let Id::Tabs(n) = id {
            // It may become a drag, which goes on outside the strip.
            if let Some((t, s)) = self.tabs.get(n as usize) {
                self.tab = Some((tab_at(t, x), (x, y)));
                s.hwnd.map(|h| unsafe { SetCapture(h) });
            }
            return;
        }
        if id == Id::Panel {
            // The shadow belongs to the window too, and a click there is meant for what lies below.
            let m = (MARGIN * self.panel_scale()) as i32;
            let within = |p: &Panel| {
                let (x, y) = p.inside(x, y, m);
                Rect::new(0, 0, p.live.scene.w, p.live.scene.h).has(x, y)
            };
            if self.panel.as_ref().is_some_and(|p| !within(p)) {
                return self.close_panel();
            }
        }
        self.pressed = self.target(id, x, y);
        self.grip = (x, y);
        if let (Id::Panel, Some((_, _, i)), Some(p)) = (id, self.pressed, &mut self.panel) {
            if let Some(h) = p.live.scene.hits.get(i).filter(|h| h.change.is_some()) {
                (self.drag, self.told) = (Some(h.key), -1.0);
                if let Some(h) = p.surface.hwnd {
                    unsafe { SetCapture(h) };
                }
                self.slide(x);
            } else {
                if let (Some(key), Some(h)) =
                    (p.live.scene.hits.get(i).filter(|h| h.shift.is_some()).map(|h| h.key), p.surface.hwnd)
                {
                    self.hand = Some(Hand { key, from: (x, y), to: (x, y), fresh: false, away: false });
                    unsafe { SetCapture(h) };
                }
                p.live.press(Some(i));
            }
        }
        if let (Id::Bar(_), Some((_, i, h))) = (id, self.pressed) {
            // A part with a handler of its own is pushed in; otherwise it is the capsule.
            match h {
                NOWHERE => self.slots[i].down.go(1.0, 80.0),
                h => self.slots[i].live.press(Some(h)),
            }
        }
    }

    /// A part that stands for a file leaves with the pointer once it is pulled.
    fn pull_away(&mut self, id: Id, at: Option<(i32, i32)>) {
        let Some((Id::Panel, _, hit)) = self.pressed.filter(|p| p.0 == id) else { return };
        let far = (5.0 * self.panel_scale()) as i32;
        if at.is_some_and(|(x, y)| (x - self.grip.0).abs().max((y - self.grip.1).abs()) < far) {
            return;
        }
        let Some(p) = &mut self.panel else { return };
        if let Some(file) = p.live.scene.hits.get(hit).and_then(|h| h.drag.clone()) {
            p.live.press(None);
            self.pressed = None;
            shots::drag(&file);
        }
    }

    fn release(&mut self, id: Id, x: i32, y: i32) {
        if self.drag.is_some() {
            // The last stretch, which may have come together with the release.
            self.pull = None;
            self.slide(x);
            self.drag = None;
            self.save_editor();
            if let Some(p) = &mut self.panel {
                p.live.let_go();
            }
            let _ = unsafe { ReleaseCapture() };
            self.fill_panel();
            return self.point(id, Some((x, y)));
        }
        if let Some(h) = &mut self.hand {
            h.to = (x, y);
            self.follow_hand(true);
            let _ = unsafe { ReleaseCapture() };
            if self.hand.take().is_some_and(|h| h.away) {
                self.pressed = None;
                return self.point(id, Some((x, y)));
            }
        }
        if let Some((_, i, _)) = self.pressed {
            if let Some(s) = self.slots.get_mut(i) {
                s.down.go(0.0, 280.0);
                s.live.press(None);
            }
            if let Some(p) = &mut self.panel {
                p.live.press(None);
            }
        }
        match id {
            Id::Search => {
                if let Some(i) = self.row_at(x, y) {
                    self.run_row(i, false, false);
                }
                return;
            }
            Id::Dock(v) => {
                let at = x + self.dock.left(v as usize);
                let _ = unsafe { ReleaseCapture() };
                let hit = self.dock.release(v as usize, at);
                let mut r = RECT::default();
                let inside = self.dock.window(v as usize).is_some_and(|h| {
                    unsafe { GetClientRect(h, &mut r) }.is_ok() && x >= 0 && x < r.right && y >= 0 && y < r.bottom
                });
                if !inside {
                    // Let go elsewhere, it is no click, and the pointer has left.
                    self.point(id, None);
                }
                match hit.filter(|_| inside) {
                    Some(Hit::Apps) => self.toggle_search(),
                    Some(Hit::Item(i)) => {
                        match self.wm.as_ref().and_then(|w| dock::choose(&self.dock.items[i].windows, w)) {
                            Some(k) => {
                                // With several windows a second click is for the next of them, so the pointer stays where it is.
                                let several = self.dock.items[i].windows.len() > 1;
                                self.wm.as_mut().unwrap().take(k, !several);
                                if !several {
                                    self.dock.point(v as usize, None);
                                }
                            }
                            None => self.launch(i),
                        }
                    }
                    None => {}
                }
                return;
            }
            Id::Tabs(_) => {
                let _ = unsafe { ReleaseCapture() };
                if let Some((k, _)) = self.tab.take() {
                    self.wm.as_mut().unwrap().take(k, false);
                }
                return;
            }
            _ => {}
        }
        let at = self.target(id, x, y);
        let Some((_, slot, hit)) = at.filter(|t| self.pressed == Some(*t)) else { return };
        let scene = if id == Id::Panel {
            self.panel.as_ref().map(|p| &p.live.scene)
        } else {
            Some(&self.slots[slot].live.scene)
        };
        let own = scene.and_then(|s| s.hits.get(hit)).and_then(|h| h.click.clone());
        let bar = matches!(id, Id::Bar(_));
        if let Some(f) = own.or_else(|| if bar { self.slots[slot].widget.click.clone() } else { None }) {
            self.call(slot, &f, 0.0);
        } else if bar {
            self.toggle_slot(Some(slot).filter(|i| self.slots[*i].widget.has_panel()), String::new());
        }
    }

    /// The right button, and the middle one on the dock.
    fn alternate(&mut self, id: Id, x: i32, y: i32, middle: bool) {
        if let Id::Dock(v) = id {
            let at = x + self.dock.left(v as usize);
            if let Some(Hit::Item(i)) = self.dock.release(v as usize, at) {
                if middle { self.launch(i) } else { self.open_menu(v as usize, i) }
            }
            return;
        }
        let m = (MARGIN * self.panel_scale()) as i32;
        let find = |s: &Scene, x: i32, y: i32| s.hit(x, y, |h| h.menu.is_some()).and_then(|i| s.hits[i].menu.clone());
        let Some((_, slot, _)) = self.target(id, x, y).filter(|_| !middle) else { return };
        let f = match id {
            Id::Panel => self.panel.as_ref().and_then(|p| {
                let (x, y) = p.inside(x, y, m);
                find(&p.live.scene, x, y)
            }),
            _ => {
                let s = &self.slots[slot];
                find(&s.live.scene, x - s.drawn.x - (s.drawn.w - s.live.scene.w) / 2, y - s.drawn.y)
                    .or(s.widget.menu.clone())
            }
        };
        if let Some(f) = f {
            self.call(slot, &f, 0.0);
        }
    }

    fn wheel(&mut self, id: Id, x: i32, y: i32, by: f64) {
        if id == Id::Search {
            return self.scroll_search(by);
        }
        let Some((_, slot, hit)) = self.target(id, x, y) else { return };
        let (s, m) = (&self.slots[slot], (MARGIN * self.panel_scale()) as i32);
        let own = match id {
            Id::Panel => self.panel.as_ref().and_then(|p| {
                let (x, y) = p.inside(x, y, m);
                p.live.scene.hit(x, y, |h| h.scroll.is_some()).and_then(|i| p.live.scene.hits[i].scroll.clone())
            }),
            _ => s
                .live
                .scene
                .hit(x - s.drawn.x - (s.drawn.w - s.live.scene.w) / 2, y - s.drawn.y, |h| h.scroll.is_some())
                .and_then(|i| s.live.scene.hits[i].scroll.clone())
                .or(s.widget.scroll.clone()),
        };
        let Some(f) = own else {
            // Every slider follows the wheel.
            if id == Id::Panel && hit != NOWHERE {
                self.nudge(hit, by * 2.0);
            }
            return;
        };
        // Fine wheels and touchpads send parts of a notch.
        if self.notch.signum() != by.signum() {
            self.notch = 0.0;
        }
        self.notch += by;
        let whole = self.notch.trunc();
        if whole != 0.0 {
            self.notch -= whole;
            self.call(slot, &f, whole);
        }
    }

    /// Keys in an open panel: the arrows move the slider under the pointer, or the first one.
    fn panel_key(&mut self, vk: u16) -> bool {
        let Some(p) = self.panel.as_ref().filter(|p| !p.closing) else { return false };
        let (slot, hits, key) = (p.slot, &p.live.scene.hits, VIRTUAL_KEY(vk));
        let mid = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let usable: Vec<usize> =
            (0..hits.len()).filter(|i| hits[*i].click.is_some() || hits[*i].change.is_some()).collect();
        let slides = |i: &usize| hits.get(*i).is_some_and(|h| h.change.is_some());
        let at = self.picked.and_then(|k| hits.iter().position(|h| h.key == k.0));
        let here = at.map(|i| hits[i].rect);
        let go = match key {
            VK_LEFT | VK_RIGHT => {
                let under = self.hover.filter(|h| h.0 == Id::Panel).map(|h| h.2);
                let slider = if at.is_some() {
                    at.filter(slides)
                } else {
                    under.filter(slides).or_else(|| usable.iter().copied().find(slides))
                };
                if let Some(i) = slider {
                    self.nudge(i, if key == VK_LEFT { -2.0 } else { 2.0 });
                    return true;
                }
                // What stands in the same line.
                let side = |i: usize| {
                    (mid(hits[i].rect).0 - here.map_or(0, |r| mid(r).0)) * if key == VK_LEFT { -1 } else { 1 }
                };
                let level = |i: usize| {
                    here.is_some_and(|r| (mid(hits[i].rect).1 - mid(r).1).abs() < r.h.max(hits[i].rect.h) / 2)
                };
                usable.iter().copied().filter(|i| level(*i) && side(*i) > 4).min_by_key(|i| side(*i))
            }
            VK_UP | VK_DOWN => match here {
                Some(r) => {
                    let way = |i: usize| (mid(hits[i].rect).1 - mid(r).1) * if key == VK_UP { -1 } else { 1 };
                    let near = usable.iter().map(|i| way(*i)).filter(|d| *d > 4).min();
                    near.and_then(|n| {
                        usable
                            .iter()
                            .copied()
                            .filter(|i| (n..n + 8).contains(&way(*i)))
                            .min_by_key(|i| (mid(hits[*i].rect).0 - mid(r).0).abs())
                    })
                }
                // The first of the list itself; what stands above it is small.
                None if key == VK_DOWN => usable
                    .iter()
                    .copied()
                    .find(|i| hits[*i].rect.w * 5 > p.live.scene.w * 2)
                    .or(usable.first().copied()),
                None => usable.last().copied(),
            },
            VK_TAB => {
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let n = at.and_then(|i| usable.iter().position(|u| *u == i));
                let to = match (n, back) {
                    (Some(n), false) => (n + 1) % usable.len(),
                    (Some(n), true) => (n + usable.len() - 1) % usable.len(),
                    (None, _) => 0,
                };
                usable.get(to).copied()
            }
            VK_RETURN | VK_SPACE | VK_DELETE => {
                let own = at.map(|i| if key == VK_DELETE { hits[i].delete.clone() } else { hits[i].click.clone() });
                if let Some(f) = own.flatten() {
                    self.call(slot, &f, 0.0);
                }
                return true;
            }
            _ => return false,
        };
        if let Some(i) = go {
            self.hover = None;
            self.mouse = wnd::pointer();
            self.pick(i);
        }
        true
    }

    fn pick(&mut self, i: usize) {
        let (color, line) = (self.script.theme.color("accent"), (1.5 * self.panel_scale()).round().max(1.0) as i32);
        let Some(p) = &mut self.panel else { return };
        self.picked = p.live.scene.hits.get(i).map(|h| (h.key, h.rect));
        p.live.choose(i, color, line);
    }

    /// The panel has been filled anew. When what the keys had chosen is gone, whatever took its place is chosen.
    fn pick_again(&mut self) {
        let (Some((key, was)), Some(p)) = (self.picked, &self.panel) else { return };
        let hits = &p.live.scene.hits;
        let far = |r: Rect| (r.x - was.x).abs() + (r.y - was.y).abs() + (r.w - was.w).abs();
        let same = hits.iter().position(|h| h.key == key);
        let next = same.or_else(|| {
            (0..hits.len())
                .filter(|i| hits[*i].click.is_some() || hits[*i].change.is_some())
                .min_by_key(|i| far(hits[*i].rect))
        });
        match next {
            Some(i) => self.pick(i),
            None => self.picked = None,
        }
    }

    // ---- desktop ----

    fn go_live(&mut self, windows: wm::Settings) {
        let real = wnd::on_stage();
        for b in &self.bars {
            unsafe { SHAppBarMessage(ABM_NEW, &mut app_bar(&b.surface)) };
        }
        if real {
            // Whatever happens to this process, the desktop is put back.
            helper::guard();
            wnd::taskbar(false);
            wnd::snapping(false);
            wnd::stay_open();
            wnd::desktop_icons(windows.icons);
            crate::timers::start();
            crate::clips::start(self.host);
            session::first_to_know();
        }
        // On a desktop of its own, as in the tests, there is no other taskbar, and only programs there find ours.
        tray::start();
        self.reserve();
        let mut left = if real || std::env::var_os("TILESHELL_SESSION").is_some() { session::left() } else { None };
        if let Some((list, _)) = &mut left {
            // A game that starts by itself is no help to anyone.
            list.retain(|l| !self.games.has(&l.program));
        }
        self.wm = Some(Wm::new(self.fit(windows), left));
        self.bring_back();
        self.set_keys();
        keys::start(self.host);
    }

    /// Starts again what was open before the restart and has not come back by itself.
    fn bring_back(&mut self) {
        let Some(w) = self.wm.as_ref().filter(|w| !w.expected.is_empty()) else { return };
        let mut targets: Vec<(String, String)> = Vec::new();
        for l in &w.expected {
            let target = if !l.folder.is_empty() {
                format!("folder:{}", l.folder)
            } else {
                match self.catalog.of(&l.program, Some(l.key.as_str()).filter(|k| !k.is_empty())) {
                    Some(n) => Catalog::target(&self.catalog.apps[n].id),
                    // Not a program one starts by hand.
                    None => continue,
                }
            };
            // Explorer runs in any case, so for Home and the like, which have no folder, it says nothing that it does.
            let always = !l.folder.is_empty() || l.program.to_lowercase().ends_with(r"\explorer.exe");
            if !targets.iter().any(|t| t.0 == target) {
                targets.push((target, if always { String::new() } else { l.program.clone() }));
            }
        }
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
            // Some start with Windows; they get a moment to do so.
            std::thread::sleep(Duration::from_millis(1500));
            for (target, program) in targets {
                if program.is_empty() || !crate::sources::runs(&program) {
                    helper::open(&target);
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        });
    }

    fn save_session(&mut self) {
        let Some(w) = &self.wm else { return };
        // A monitor that sleeps may be gone for Windows. An update that restarts the PC at night is to find it as it was.
        let monitors = w.desk().monitors().len();
        if self.dimmed && monitors < self.saved_on {
            return;
        }
        self.saved_on = monitors;
        let (mut list, views) = w.leaving();
        list.retain(|l| {
            !self.games.has(&l.program) && !(l.small && l.program.to_lowercase().ends_with("windowsterminal.exe"))
        });
        let keys: Vec<Key> = w.wins.keys().copied().collect();
        let titles: Vec<(Key, String)> = keys.iter().map(|k| (*k, wnd::title(*k))).collect();
        crate::hands::give("session", move || {
            if list.iter().any(|l| l.program.to_lowercase().ends_with(r"\explorer.exe")) {
                let folders = session::folders();
                let mut taken: Vec<Key> = Vec::new();
                for l in list
                    .iter_mut()
                    .filter(|l| l.program.to_lowercase().ends_with(r"\explorer.exe") && l.folder.is_empty())
                {
                    let hit = folders
                        .iter()
                        .find(|(k, _)| !taken.contains(k) && titles.iter().any(|t| t.0 == *k && t.1 == l.title));
                    if let Some((k, f)) = hit {
                        taken.push(*k);
                        l.folder = f.clone();
                    }
                }
            }
            session::save(&list, &views);
        });
    }

    /// A dock that never hides needs room of its own.
    fn dock_height(&self) -> f32 {
        if self.dock.set.show == "always" { self.dock.set.size + 34.0 } else { 0.0 }
    }

    fn fit(&self, mut s: wm::Settings) -> wm::Settings {
        (s.top, s.bottom) = self.script.theme.strip(self.bars_off);
        s.bottom += self.dock_height();
        s
    }

    fn set_keys(&self) {
        let list = self
            .keys
            .list
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let code = keys::parse(&s.chord).ok()?;
                let index = i as u32 | if s.held { keys::GOES_ON } else { 0 };
                Some((code, switcher::binding(code, &s.run).unwrap_or(index)))
            })
            .collect();
        keys::set(list, self.keys.alt_is_super);
        keys::leave(self.keys.leave.clone());
    }

    /// Claims the bar edge of each monitor for maximised windows. Explorer answers this, and it
    /// can be busy for a tenth of a second.
    fn reserve(&self) {
        let bottom = self.script.theme.bottom;
        let strips: Vec<(isize, RECT)> = self
            .bars
            .iter()
            .filter_map(|b| {
                let height = if self.bars_off { 0 } else { b.surface.h };
                let y = if bottom { b.area.bottom() - height } else { b.area.y };
                Some((
                    b.surface.hwnd?.0 as isize,
                    RECT { left: b.area.x, top: y, right: b.area.right(), bottom: y + height },
                ))
            })
            .collect();
        hands::give("strips", move || {
            for (h, strip) in strips {
                let mut d = APPBARDATA {
                    cbSize: size_of::<APPBARDATA>() as u32,
                    hWnd: HWND(h as *mut _),
                    uEdge: if bottom { ABE_BOTTOM } else { ABE_TOP },
                    rc: strip,
                    ..Default::default()
                };
                unsafe {
                    SHAppBarMessage(ABM_QUERYPOS, &mut d);
                    d.rc = strip;
                    SHAppBarMessage(ABM_SETPOS, &mut d);
                }
            }
        });
    }

    fn display_changed(&mut self) {
        // The displays widget wants to know of every change, also of those that move nothing here.
        if hub::peek("displays", "list").is_some() {
            crate::displays::look(false);
        }
        let now = self.screens();
        let same = now.len() == self.bars.len()
            && now.iter().zip(&self.bars).all(|(s, b)| (s.area, s.scale, &s.name) == (b.area, b.scale, &b.name));
        if same {
            return;
        }
        // A panel that is open stays so, on the monitor it was on or else on the main one.
        let open = self
            .panel
            .as_ref()
            .filter(|p| !p.closing && p.above.is_none() && self.slots[p.slot].group != MENU)
            .map(|p| (self.slots[p.slot].widget.name.clone(), self.bars[p.bar].name.clone()));
        self.cancel_switcher();
        if self.drag.is_some() {
            self.save_editor();
        }
        (self.panel, self.overview, self.snip, self.hand, self.drag) = (None, None, None, None, None);
        self.names.clear();
        self.news.close();
        self.search = None;
        self.hover = None;
        let before = self.bars.len();
        self.raise_bars();
        if self.on(0) != shots::scale() {
            shots::set_scale(self.kit.scale);
        }
        if self.mode == Mode::Live {
            for b in self.bars.iter().skip(before) {
                unsafe { SHAppBarMessage(ABM_NEW, &mut app_bar(&b.surface)) };
            }
            self.reserve();
        }
        if let Some(w) = &mut self.wm {
            w.screens();
            unsafe { SetTimer(Some(self.host), 10, 400, None) };
        }
        self.build();
        self.windows_changed();
        // Each monitor has a picture of its own, and with it glass of its own.
        if self.mode == Mode::Live {
            self.preparing += 1;
            helper::prepare_walls(None);
        }
        if let Some((widget, monitor)) = open {
            let bar = self.bars.iter().position(|b| b.name == monitor).unwrap_or(0);
            if widget == "appearance" {
                if let Some(s) = self.slots.iter_mut().find(|s| s.group == EDITOR) {
                    s.bar = bar;
                } else {
                    return self.toggle_editor(String::new());
                }
            }
            if let Some(i) = self.slots.iter().position(|s| s.widget.name == widget && s.bar == bar && s.group != MENU)
            {
                self.open_panel(i, bar, Value::Nil, None);
            }
        }
    }

    /// Dims bars nobody has looked at for a while; a static image wears an OLED panel.
    fn rest(&mut self) {
        if self.mode != Mode::Live {
            return;
        }
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let _ = unsafe { GetLastInputInfo(&mut i) };
        let away =
            unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(i.dwTime) > 180_000;
        if away != self.dimmed {
            self.dimmed = away;
            for b in &mut self.bars {
                b.surface.alpha = if away { 70 } else { 255 };
                b.dirty = whole();
            }
        }
    }

    fn edited(&mut self, files: Vec<String>) {
        fn take<T>(r: Result<T, String>, into: &mut T) -> bool {
            match r {
                Ok(v) => *into = v,
                Err(e) => {
                    eprintln!("{e}");
                    return false;
                }
            }
            true
        }
        let has = |f: &str| files.iter().any(|x| x.eq_ignore_ascii_case(f));
        let style = ["theme.lua", "layout.lua", "windows.lua", "looks.lua", crate::script::appearance::FILE];
        if style.iter().any(|f| has(f)) {
            let file_only = files.iter().all(|f| f.eq_ignore_ascii_case(crate::script::appearance::FILE));
            self.reload_style(file_only);
        }
        if has("commands.lua") && take(self.script.load_commands(), &mut self.commands) {
            self.query();
        }
        if has("keys.lua") && take(self.script.load_keys(), &mut self.keys) {
            self.cancel_switcher();
            self.set_keys();
        }
        if has("banner.lua") && take(self.script.load_banner(), &mut self.news.look) {
            self.make_way();
        }
        if has("dock.lua") && take(self.script.load_dock(), &mut self.dock.set) {
            self.build();
            if let Ok(set) = self.script.load_windows() {
                let set = self.fit(set);
                if let Some(w) = &mut self.wm {
                    w.configure(set);
                }
            }
            self.windows_changed();
        }
        let mut changed = false;
        for s in self.slots.iter_mut().filter(|s| s.group < MENU) {
            if has(&format!("widgets\\{}.lua", s.widget.name)) {
                changed |= take(self.script.load_widget(&s.widget.name), &mut s.widget);
            }
        }
        if changed {
            self.redraw_style(false, false);
        }
        self.script.tidy();
    }

    // ---- main loop ----

    pub fn command(&mut self, c: &str) {
        match c {
            "quit" => self.done = true,
            "trace" => crate::bench::trace_on(),
            "bench" => self.bench = Some(crate::bench::Bench::start(self.host)),
            "search" => self.toggle_search(),
            "overview" => self.toggle_overview(),
            "snip" => self.start_snip(),
            "clipboard" => self.toggle_scope(Scope::Clips),
            "emoji" => self.toggle_scope(Scope::Emoji),
            _ => {
                if let Some(line) = c.strip_prefix("wm ") {
                    self.window_command(line);
                } else if let Some(name) = c.strip_prefix("launch ") {
                    self.launch_named(name);
                } else if let Some((name, page)) = c.strip_prefix("page ").and_then(|c| c.split_once(' ')) {
                    self.toggle_page(name, page.into());
                } else if let Some(file) = c.strip_prefix("state ") {
                    let mut text = self.wm.as_ref().map(Wm::state).unwrap_or_default();
                    let mut a = self.answers.clone();
                    a.sort_by(f32::total_cmp);
                    if let Some(most) = a.last() {
                        text += &format!(
                            "shortcuts {} answered in {:.1} ms, 95 of 100 within {:.1}, longest {most:.1}\n",
                            a.len(),
                            a[a.len() / 2],
                            a[a.len() * 95 / 100]
                        );
                    }
                    text += &self.dock.state();
                    text += &tray::state();
                    text += &crate::bench::memory();
                    text += &crate::bench::stalls();
                    text += &crate::bench::traced();
                    // Whoever asks says where to.
                    let _ = crate::rights::as_user(|| std::fs::write(file, text));
                } else {
                    self.toggle_panel(c);
                }
            }
        }
    }

    fn handle(&mut self, e: Event) {
        if !matches!(&e, Event::Timer(_) | Event::Bus | Event::Move(..))
            && !matches!(&e, Event::Command(c) if c.starts_with("state"))
        {
            crate::bench::trace(|| e.name());
        }
        if matches!(e, Event::Hand(true) | Event::Down(..) | Event::Menu(..)) {
            self.cancel_switcher();
        }
        let bar = matches!(
            e,
            Event::Down(Id::Bar(_), ..)
                | Event::Up(Id::Bar(_), ..)
                | Event::Menu(Id::Bar(_), ..)
                | Event::Wheel(Id::Bar(_), ..)
        );
        let dock = matches!(e, Event::Down(Id::Dock(_), ..) | Event::Menu(Id::Dock(_), ..));
        if let Some(w) = self.wm.as_mut().filter(|_| bar || dock) {
            w.on_bar = bar;
            w.attend();
        }
        // What the user does with a click or a key in something of ours may lead to a window. Then that is done.
        let hand = matches!(
            e,
            Event::Down(..) | Event::Up(..) | Event::Menu(..) | Event::Middle(..) | Event::Wheel(..) | Event::Key(..)
        );
        let before = self.wm.as_ref().map(|w| w.desk().wanted().1);
        self.act_on(e);
        let after = self.wm.as_ref().map(|w| w.desk().wanted().1);
        let mut done = hand && before != after;
        if let Some(w) = &mut self.wm {
            w.on_bar = false;
            if let Some(target) = helper::opened() {
                // It gets the keyboard, and what it was started from is done.
                w.intend(self.catalog.programs(&target));
                done = true;
            }
        }
        if done {
            self.close_all();
        }
        if let Some((id, menu)) = tray::clicked() {
            self.keyboard();
            tray::send_click(&id, menu);
        }
    }

    /// Whichever window of the shell's own is open has the keyboard, before any other.
    fn holder(&self) -> Option<Key> {
        if let Some(s) = &self.snip {
            return Some(s.window());
        }
        if let Some(o) = self.overview.as_ref().filter(|o| o.is_open()) {
            return Some(o.window());
        }
        let search = self.search.as_ref().filter(|s| !s.closing).map(|s| &s.surface);
        let panel = self.panel.as_ref().filter(|p| !p.closing).map(|p| &p.surface);
        search.or(panel).and_then(|s| s.hwnd).map(|h| h.0 as Key)
    }

    /// Sees to it that the keyboard is where it belongs. This runs after everything that happens, so nobody else has to
    /// think of it: what opens has the keyboard at once, and when it closes the window in use has it back.
    fn keyboard(&mut self) {
        // Parked windows never take the keyboard from whatever the user is doing.
        if self.mode != Mode::Live {
            return;
        }
        let holder = self.holder();
        // Search and the like keep their keys over a game.
        keys::play(self.gaming && holder.is_none());
        let Some(w) = &mut self.wm else { return };
        // Focus follows the mouse, except while the shell itself holds the keyboard, or nobody has touched the mouse since
        // windows last moved below it.
        let still = w.still();
        // A switcher only watches the modifier. It must not become the foreground window.
        let busy = holder.is_some() || self.switcher.is_some();
        wnd::follow_mouse(w.set.follow_mouse && !busy && !still);
        // The first movement also lights the bars again.
        let waits = w.waits(busy) || self.dimmed;
        if waits != self.waits {
            self.waits = waits;
            wnd::watch_hand(self.host, waits);
        }
        let elsewhere = w.keyboard(holder);
        w.again = false;
        // One that is set already is not put off, however much goes on.
        if std::mem::take(&mut w.unsure) && !std::mem::replace(&mut self.soon, true) {
            unsafe { SetTimer(Some(self.host), 8, w.moment(), None) };
        }
        if elsewhere {
            self.close_all();
        }
    }

    /// Closes whatever of the shell's has the keyboard.
    fn close_all(&mut self) {
        self.end_snip(None, None);
        self.leave_overview(None);
        self.close_search();
        self.close_panel();
    }

    /// The shadow of an open panel lies over the bar. What happens there is meant for the bar.
    fn through(&self, e: Event) -> Event {
        let Some(p) = self
            .panel
            .as_ref()
            .filter(|p| self.drag.is_none() && self.hand.is_none() && !p.closing && p.above.is_none())
        else {
            return e;
        };
        let over = |x: i32, y: i32| {
            let (x, y) = p.inside(x, y, (MARGIN * self.scale(p.bar)) as i32);
            let at = p.at();
            let (x, y) = (x + at.x, y + at.y);
            let b = &self.bars[p.bar];
            let local = y - if self.script.theme.bottom { b.area.h - b.surface.h } else { 0 };
            (local >= 0 && local < b.surface.h && !at.has(x, y)).then_some((Id::Bar(p.bar as u8), x, local))
        };
        match e {
            Event::Move(Id::Panel, x, y) => over(x, y).map_or(e, |(i, x, y)| Event::Move(i, x, y)),
            Event::Down(Id::Panel, x, y) => over(x, y).map_or(e, |(i, x, y)| Event::Down(i, x, y)),
            Event::Up(Id::Panel, x, y) => over(x, y).map_or(e, |(i, x, y)| Event::Up(i, x, y)),
            Event::Menu(Id::Panel, x, y) => over(x, y).map_or(e, |(i, x, y)| Event::Menu(i, x, y)),
            Event::Middle(Id::Panel, x, y) => over(x, y).map_or(e, |(i, x, y)| Event::Middle(i, x, y)),
            Event::Wheel(Id::Panel, x, y, by) => over(x, y).map_or(e, |(i, x, y)| Event::Wheel(i, x, y, by)),
            Event::Leave(Id::Panel) if matches!(self.hover, Some((Id::Bar(_), ..))) => {
                Event::Leave(Id::Bar(p.bar as u8))
            }
            e => e,
        }
    }

    fn act_on(&mut self, e: Event) {
        self.by_key = matches!(e, Event::Chord(..));
        let e = self.through(e);
        let Some(e) = self.snip_event(e).and_then(|e| self.overview_event(e)).and_then(|e| self.banner_event(e)) else {
            return;
        };
        match e {
            Event::Move(_, x, _) if self.drag.is_some() => self.pull = Some(x),
            Event::Move(_, x, y) if self.hand.is_some() => {
                let h = self.hand.as_mut().unwrap();
                (h.to, h.fresh) = ((x, y), true);
            }
            Event::Leave(_) if self.hand.is_some() => {}
            Event::Move(Id::Tabs(_), x, y) => {
                if let Some((k, _)) = self.tab.take_if(|t| (t.1.0 - x).abs().max((t.1.1 - y).abs()) > 8) {
                    self.wm.as_mut().unwrap().grab_tab(k);
                }
            }
            Event::Move(id, x, y) => {
                self.pull_away(id, Some((x, y)));
                self.point(id, Some((x, y)))
            }
            Event::Leave(id) => {
                self.pull_away(id, None);
                self.point(id, None)
            }
            Event::Down(Id::Seam(n), x, y) => {
                if let Some(w) = &mut self.wm {
                    w.grab_seam(n as usize, (x, y));
                }
            }
            Event::Down(id, x, y) => self.press(id, x, y),
            Event::Up(Id::Seam(_), ..) => {
                let _ = unsafe { ReleaseCapture() };
                if let Some(w) = &mut self.wm {
                    w.let_go();
                }
            }
            Event::Up(id, x, y) => self.release(id, x, y),
            Event::Menu(id, x, y) => self.alternate(id, x, y, false),
            Event::Middle(id, x, y) => self.alternate(id, x, y, true),
            Event::Wheel(id, x, y, by) => self.wheel(id, x, y, by),
            Event::Char(c) => self.typed(c),
            Event::Key(k) if self.panel_key(k) => {}
            Event::Key(k) => self.key(k),
            Event::Close(Id::Search) => self.close_search(),
            Event::Close(Id::Panel) => self.close_panel(),
            Event::Close(_) => {}
            // Meters can wait until nothing moves; they are asked again then.
            Event::Timer(1) if self.wm.as_ref().is_some_and(Wm::playing) => {}
            Event::Timer(1) => {
                if let Some(w) = &mut self.wm {
                    w.sweep();
                }
                tray::sweep();
                let changed = hub::tick();
                self.refresh(&changed);
                self.rest();
                if self.looked.elapsed() > Duration::from_secs(600) {
                    self.look();
                }
            }
            // Once, a few seconds after the start: give back the pages only starting needed.
            Event::Timer(4) => {
                let _ = unsafe { KillTimer(Some(self.host), 4) };
                // Started together with Windows, the shell may have been there before the desktop's icons.
                if self.wm.as_ref().is_some_and(|w| !w.set.icons) && wnd::on_stage() {
                    wnd::desktop_icons(false);
                }
                if self.mode == Mode::Live {
                    helper::prepare_walls(None);
                }
                self.script.tidy();
                let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
                self.look();
            }
            // The volume has been shown long enough; the next picture sees to it.
            Event::Timer(6) => {
                let _ = unsafe { KillTimer(Some(self.host), 6) };
            }
            Event::Timer(7) => {
                let _ = unsafe { KillTimer(Some(self.host), 7) };
                self.save_session();
            }
            // Explorer may have started anew. Its taskbar must not come before our tray, nor its icons back.
            Event::Timer(9) => {
                let _ = unsafe { KillTimer(Some(self.host), 9) };
                if self.wm.as_ref().is_some_and(|w| !w.set.icons) && wnd::on_stage() {
                    wnd::desktop_icons(false);
                }
                if tray::again() {
                    // A new Explorer may have forgotten which picture a monitor has.
                    helper::prepare_walls(None);
                }
            }
            Event::Timer(11) => self.carried(),
            Event::Timer(switcher::TIMER) => self.show_switcher(),
            Event::Timer(12) => {
                let _ = unsafe { KillTimer(Some(self.host), 12) };
            }
            Event::Timer(10) => match &mut self.wm {
                Some(w) if w.shaken() => w.true_up(),
                _ => drop(unsafe { KillTimer(Some(self.host), 10) }),
            },
            Event::Hand(down) => {
                let held = self.holder().is_some() || self.switcher.is_some();
                if let Some(w) = &mut self.wm {
                    w.touched(held, down);
                }
            }
            // It wakes the loop, which looks after the keyboard on every turn. What a window that went has caused is over.
            Event::Timer(8) => {
                let _ = unsafe { KillTimer(Some(self.host), 8) };
                self.soon = false;
                let held = self.holder().is_some() || self.switcher.is_some();
                if let Some(w) = &mut self.wm {
                    (w.passing, w.again) = (false, true);
                    w.look(held);
                }
            }
            Event::Timer(2) => {
                if let Some(s) = self.search.as_mut().filter(|s| !s.closing) {
                    s.blink = !s.blink;
                    self.paint_search();
                    self.present_search(true);
                }
            }
            Event::Timer(_) => {
                if let Some(mut b) = self.bench.take() {
                    b.step(self);
                    self.bench = Some(b);
                }
            }
            Event::Bus => {
                let mut changed = BTreeSet::new();
                for n in hub::notes() {
                    match n {
                        Note::Values(key, v) => changed.extend(hub::deliver(&key, v)),
                        Note::Files(turn, hits, asked) => {
                            if self.files_found(turn, hits) && self.search.as_ref().is_some_and(|s| !s.closing) {
                                self.show_files();
                                if let Some(b) = &mut self.bench {
                                    b.files(asked);
                                }
                            }
                        }
                        Note::Edited(files) => self.edited(files),
                        Note::Picture(key, side, px) => self.kit.art.put(key, Image { w: side, h: side, px }),
                        Note::Apps if self.preparing == 0 => {
                            self.preparing += 1;
                            helper::prepare();
                        }
                        Note::Apps => {}
                        Note::Notices(list) => self.hear(list),
                        Note::Hint(n) => self.hint(n),
                        Note::Copied => self.copied(),
                        Note::Ended => tray::sweep(),
                        Note::Named(k, id, app) => {
                            if let Some(w) = &mut self.wm {
                                w.named(k, id, app);
                            }
                        }
                        Note::Least(k, size, asked) => {
                            if let Some(w) = &mut self.wm {
                                w.needs(k, size, asked);
                            }
                        }
                        Note::Indexed => {
                            let showing = self.search.as_ref().is_some_and(|s| !s.closing);
                            self.files.indexed(showing);
                        }
                        Note::Prepared => {
                            self.preparing = self.preparing.saturating_sub(1);
                            self.catalog = Catalog::load();
                            self.kit.art.forget();
                            self.pictures.clear();
                            // They name their app by its place in the list.
                            self.tell_news();
                            if self.search.as_ref().is_some_and(|s| !s.closing) {
                                self.catalog.settings = search::Settings::load();
                                // The results name apps by their place in the old list, so they are made again.
                                let pick = self.field.pick;
                                self.query();
                                self.field.pick = pick.min(self.field.rows.len().saturating_sub(1));
                                self.show_results();
                            }
                            self.windows_changed();
                            self.bars.iter_mut().for_each(|b| b.dirty = whole());
                        }
                        Note::Walls => {
                            self.load_walls();
                            self.refresh_switcher();
                            self.preparing = self.preparing.saturating_sub(1);
                            if hub::peek("displays", "list").is_some() {
                                crate::displays::look(false);
                            }
                        }
                        Note::Icons => {
                            self.dock.refresh();
                            self.bars.iter_mut().for_each(|b| b.dirty = whole());
                            if let Some(p) = &mut self.panel {
                                p.stale = true;
                            }
                        }
                    }
                }
                self.refresh(&changed);
            }
            Event::Command(c) => self.command(&c),
            Event::Chord(n, pressed) => {
                self.chord(n);
                // By now the windows are on their way; the bar and the dock follow.
                if self.answers.len() == 256 {
                    self.answers.remove(0);
                }
                if n < keys::REST {
                    self.answers.push(keys::since(pressed));
                }
            }
            Event::DisplayChanged => self.display_changed(),
            Event::WallpaperChanged => {
                self.preparing += 1;
                helper::prepare_walls(None);
            }
            Event::Copied => crate::clips::changed(),
            Event::AppBar(1) => self.reserve(),
            Event::AppBar(_) => {}
            Event::Quit(code) => (self.done, self.code) = (true, code),
        }
    }

    /// Draws what changed. True while something is still moving.
    pub fn frame(&mut self) -> bool {
        self.changed = false;
        let mut moving = false;
        if let Some(w) = &mut self.wm {
            moving = w.frame();
            // The first picture of a movement is out; the bar and the dock follow with the second.
            if !w.opening() && std::mem::take(&mut w.changed) {
                self.windows_changed();
            }
        }
        // However often the mouse reports, a slider moves once per picture.
        if let Some(x) = self.pull.take() {
            self.slide(x);
        }
        if self.hand.as_ref().is_some_and(|h| h.fresh) {
            self.follow_hand(false);
        }
        moving |= (self.drag.is_some() || self.hand.as_ref().is_some_and(|h| h.away))
            && self.pulled.elapsed() < Duration::from_millis(120);
        for b in 0..self.bars.len() {
            if self.bars[b].covered {
                continue;
            }
            let (dirty, busy) = self.paint_bar(b);
            if !dirty.empty() {
                self.bars[b].surface.present(dirty);
            }
            moving |= busy;
        }
        if let Some(s) = &self.search {
            let full = (s.height.to * self.scale(s.bar)).round() as i32;
            if s.closing && !s.open.moving() {
                self.spare[0] = self.search.take().map(|s| s.surface.rest());
                self.field = Field { turn: self.field.turn, ..Default::default() };
                self.kit.fonts.rest();
                self.kit.art.rest();
                self.script.tidy();
            } else if s.height.moving() {
                // New results have just been drawn; a second drawing would cost the next frame its place.
                if !std::mem::take(&mut self.drawn) {
                    self.paint_search();
                    self.present_search(true);
                }
                moving = true;
            } else if s.open.moving()
                || s.pick.moving()
                || s.pick.now() != s.lit
                || s.surface.alpha != (s.open.to * 255.0) as u8
            {
                let lit = s.pick.now();
                let gliding = lit != s.lit;
                if gliding {
                    self.paint_highlight();
                    self.search.as_mut().unwrap().lit = lit;
                }
                self.present_search(gliding);
                moving = true;
            } else if s.frost.h < full {
                self.paint_search();
                self.present_search(true);
            }
        }
        if let Some(p) = &self.panel {
            if p.closing && !p.open.moving() {
                self.spare[1] = self.panel.take().map(|p| p.surface.rest());
                self.discard_editor();
                self.kit.art.rest();
                self.script.tidy();
            } else {
                let fading = p.open.moving() || p.surface.alpha != (p.open.to * 255.0) as u8;
                // Once it has arrived, its window shrinks to what it needs.
                if !p.way.moving() && p.stand != p.place && p.drawn.w == p.place.w && p.drawn.h == p.place.h {
                    let place = p.place;
                    self.stand_panel(place);
                }
                let (dirty, busy) = self.paint_panel();
                if fading || !dirty.empty() {
                    self.present_panel(dirty);
                }
                moving |= fading || busy;
            }
        }
        self.heed_list();
        moving |=
            self.banner_frame() | self.overview_frame() | self.osd_frame() | self.names_frame() | self.switcher_frame();
        if let Some(w) = &self.wm {
            let views: Vec<Option<bool>> = (0..self.bars.len())
                .map(|b| {
                    let m = self.monitor_of(b);
                    (!w.covered(m) && self.dock.set.show != "never")
                        .then(|| !w.busy(m) && self.dock.set.show == "empty")
                })
                .collect();
            let walls: Vec<&Wall> = self.bars.iter().map(|b| &b.wall).collect();
            moving |= self.dock.frame(|v| views[v], &mut self.kit, &self.script.theme, &walls, w.focused());
        }
        if let Some(b) = &mut self.bench {
            b.frame();
        }
        moving
    }

    /// True once every glide of the search panel has been drawn to its end.
    pub fn searching(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.surface.shown())
    }

    pub fn window(&self) -> HWND {
        self.host
    }

    pub fn panel_open(&self) -> bool {
        self.panel.is_some()
    }

    /// The panel's window and its first slider, for the benchmark.
    pub fn slider(&self) -> Option<(HWND, Rect)> {
        let p = self.panel.as_ref()?;
        let m = (MARGIN * self.scale(p.bar)) as i32;
        Some((p.surface.hwnd?, p.live.scene.hits.iter().find(|h| h.change.is_some())?.rect.shift(m, m)))
    }

    pub fn panel_shown(&self) -> bool {
        self.panel.as_ref().is_some_and(|p| p.surface.shown())
    }

    fn arm(&self) {
        unsafe {
            match hub::wait() {
                Some(d) => {
                    let ms = d.as_millis().clamp(10, 3_600_000) as u32;
                    SetCoalescableTimer(Some(self.host), 1, ms, None, 32);
                }
                None => {
                    let _ = KillTimer(Some(self.host), 1);
                }
            }
        }
    }

    pub fn run(&mut self) {
        unsafe { SetTimer(Some(self.host), 4, 5000, None) };
        let mut moving = self.frame();
        let mut m = MSG::default();
        while !self.done {
            unsafe {
                if moving && self.wm.as_ref().is_some_and(Wm::waiting) {
                    // The compositor is kept awake for a key that is about to come. It must not wait for a picture.
                    MsgWaitForMultipleObjectsEx(None, 3, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                } else if moving {
                    // Drawing keeps step with the compositor.
                    let _ = DwmFlush();
                } else {
                    self.arm();
                    if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                        eprintln!("Windows ended the message loop");
                        self.code = 3;
                        break;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            let mut lap = crate::bench::watch();
            for e in win::events() {
                let name = e.name();
                self.handle(e);
                lap.lap(|| name);
            }
            for n in wm::notices() {
                if let Some(w) = &mut self.wm {
                    let name = n.name();
                    crate::bench::trace(|| format!("{n:?}"));
                    w.handle(n);
                    w.sweep();
                    lap.lap(|| name.into());
                }
            }
            self.carry(self.wm.as_ref().is_some_and(|w| w.carried.is_some() || w.moves().is_some()));
            if self.wm.as_mut().is_some_and(|w| std::mem::take(&mut w.renamed)) {
                self.paint_tabs();
            }
            if self.wm.as_mut().is_some_and(|w| std::mem::take(&mut w.stirred)) {
                unsafe { SetTimer(Some(self.host), 9, 1500, None) };
            }
            self.keyboard();
            if self.dimmed {
                self.rest();
            }
            let began = Instant::now();
            moving = self.frame();
            if std::mem::take(&mut self.reloaded) {
                let editing = self
                    .panel
                    .as_ref()
                    .is_some_and(|p| !p.closing && self.slots[p.slot].group == EDITOR && p.surface.shown());
                crate::bench::stamp(if editing { "reloaded_editor" } else { "reloaded" });
            }
            lap.lap(|| "drawing".into());
            crate::bench::framed(began, moving);
        }
        if self.mode == Mode::Live {
            keys::stop();
            tray::stop();
            for b in &self.bars {
                unsafe { SHAppBarMessage(ABM_REMOVE, &mut app_bar(&b.surface)) };
            }
            if let Some(w) = &mut self.wm {
                w.quit(self.code != 0);
            }
        }
    }

    /// Handles notes for `time`, without drawing. Used by previews, which wait for live data.
    pub fn pump(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            for e in win::events() {
                self.handle(e);
            }
            let changed = hub::tick();
            self.refresh(&changed);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Everything on screen, drawn over the wallpaper. With `dock`, the dock too, and with a share of
    /// its width the pointer over it there.
    /// `during` leaves movements on their way and waits that many milliseconds first.
    pub fn picture(&mut self, dock: Option<f32>, during: Option<u64>) -> Result<Image, String> {
        // Movements are over by the time anyone looks.
        self.arrange(false);
        self.bars[0].dirty = whole();
        self.slots.iter_mut().for_each(|s| s.live.settle());
        self.paint_bar(0);
        let area = self.bars[0].area;
        let file = self.wallpaper.clone().unwrap_or_else(wallpaper);
        let mut out = helper::cover(Path::new(&file), area.w, area.h).map_err(|e| format!("{file}: {e}"))?;
        let (w, h) = (out.w, out.h);
        let mut lay = |s: &mut Surface| {
            let (x, y) = (s.x, if s.y >= AWAY { s.y - AWAY } else { s.y });
            let c = s.canvas();
            for row in 0..c.h {
                for col in 0..c.w {
                    let (px, py) = (col + x, row + y);
                    if px >= 0 && px < w && py >= 0 && py < h {
                        let d = &mut out.px[(py * w + px) as usize];
                        *d = crate::gfx::over(*d, c.px[(row * c.w + col) as usize]);
                    }
                }
            }
        };
        lay(&mut self.bars[0].surface);
        if let Some(at) = dock {
            let hover = (at > 0.0).then(|| self.dock.along(0, at));
            if let Some(s) =
                self.dock.picture(&mut self.kit, &self.script.theme, &self.bars[0].wall, wnd::front(), hover)
            {
                lay(s);
            }
        }
        if self.search.is_some() {
            let h = self.field_height() + self.plan().1;
            self.search.as_mut().unwrap().height = Glide::still(h);
            self.paint_search();
            let m = (MARGIN * self.kit.scale) as i32;
            let s = self.search.as_mut().unwrap();
            s.surface.y = s.place.y - m;
            lay(&mut s.surface);
        }
        if let Some(p) = &mut self.news.card {
            p.live.settle();
            p.paint(&mut self.kit, &self.script.theme);
            p.surface.y = p.stand.y - (MARGIN * self.kit.scale) as i32;
            lay(&mut p.surface);
        }
        if self.panel.is_some() {
            let p = self.panel.as_mut().unwrap();
            match during {
                Some(ms) => std::thread::sleep(Duration::from_millis(ms)),
                None => {
                    p.way = Glide::still(1.0);
                    p.live.settle();
                    let place = p.place;
                    self.stand_panel(place);
                }
            }
            self.paint_panel();
            let m = (MARGIN * self.kit.scale) as i32;
            let p = self.panel.as_mut().unwrap();
            p.surface.y = p.stand.y - m;
            lay(&mut p.surface);
        }
        Ok(out)
    }

    /// How long the dock takes to draw while the pointer runs along it, in ms.
    pub fn time_dock(&mut self) -> Vec<f64> {
        let mut out = Vec::new();
        for n in 0..300 {
            let at = self.dock.along(0, 0.05 + 0.9 * n as f32 / 300.0);
            let t = Instant::now();
            self.dock.picture(&mut self.kit, &self.script.theme, &self.bars[0].wall, 0, Some(at));
            out.push(t.elapsed().as_secs_f64() * 500.0);
        }
        out
    }

    /// Opens the menu of an app on the dock, for previews.
    pub fn show_menu(&mut self, name: &str) -> bool {
        match self.dock.items.iter().position(|i| i.name.eq_ignore_ascii_case(name)) {
            Some(i) => self.open_menu(0, i),
            None => return false,
        }
        true
    }

    /// The part of `picture` that holds one widget and its open panel.
    pub fn close_up(&mut self, name: &str, whole: Image) -> Option<Image> {
        let i = self.slots.iter().position(|s| s.widget.name == name && (s.visible || self.panel.is_some()))?;
        let mut r = if self.slots[i].visible { self.capsule(&self.slots[i]) } else { Rect::default() };
        if self.script.theme.bottom && !r.empty() {
            r = r.shift(0, self.bars[0].area.h - self.bars[0].surface.h);
        }
        if let Some(p) = &self.panel {
            r = r.join(p.place);
        }
        let r = r.grow((24.0 * self.kit.scale) as i32).cut(Rect::new(0, 0, whole.w, whole.h));
        let px = (r.y..r.bottom())
            .flat_map(|y| whole.px[(y * whole.w + r.x) as usize..(y * whole.w + r.right()) as usize].iter().copied())
            .collect();
        Some(Image { w: r.w, h: r.h, px })
    }

    pub fn visible(&self, name: &str) -> bool {
        self.slots.iter().any(|s| s.widget.name == name && s.visible)
    }

    pub fn has_panel(&self, name: &str) -> bool {
        self.slots.iter().any(|s| s.widget.name == name && s.widget.has_panel())
    }

    /// Clicks the capsule of a widget, as the pointer would.
    pub fn click_widget(&mut self, name: &str) {
        if let Some(i) = self.slots.iter().position(|s| s.widget.name == name) {
            match self.slots[i].widget.click.clone() {
                Some(f) => self.call(i, &f, 0.0),
                None => self.toggle_panel(name),
            }
        }
    }

    /// Clicks whatever holds the given text or icon name, in the open panel or on the bar.
    pub fn press_label(&mut self, name: &str, label: &str) -> bool {
        let Some(slot) = self.slots.iter().position(|s| s.widget.name == name) else { return false };
        let find = |s: &Scene| {
            // A label can also occur outside the button (the current look in the header).
            s.items
                .iter()
                .filter(|i| match &i.draw {
                    Draw::Text { text, .. } => text == label,
                    Draw::Icon { name, .. } => name == label,
                    _ => false,
                })
                .find_map(|item| {
                    let r = item.rect;
                    let hit = s.hit(r.x + r.w / 2, r.y + r.h / 2, |h| h.click.is_some())?;
                    s.hits[hit].click.clone()
                })
        };
        let f = self.panel.as_ref().and_then(|p| find(&p.live.scene)).or_else(|| find(&self.slots[slot].live.scene));
        match f {
            Some(f) => {
                self.call(slot, &f, 0.0);
                true
            }
            None => false,
        }
    }

    /// Takes the part of a board that holds this text in the hand and moves it so far, in the units of widgets. With `end` it is let go.
    pub fn drag_label(&mut self, label: &str, by: (f32, f32), end: bool) -> bool {
        let k = self.panel_scale();
        let Some(p) = &self.panel else { return false };
        if self.hand.is_none() {
            let s = &p.live.scene;
            let Some(item) = s.items.iter().find(|i| matches!(&i.draw, Draw::Text { text, .. } if text == label))
            else {
                return false;
            };
            let Some(n) = s.hit(item.rect.x + item.rect.w / 2, item.rect.y + item.rect.h / 2, |h| h.shift.is_some())
            else {
                return false;
            };
            self.hand = Some(Hand { key: s.hits[n].key, from: (0, 0), to: (0, 0), fresh: false, away: false });
        }
        if let Some(h) = &mut self.hand {
            h.to = ((by.0 * k) as i32, (by.1 * k) as i32);
        }
        self.follow_hand(end);
        if end {
            self.hand = None;
        }
        true
    }

    /// Problems the widgets have right now.
    pub fn complaints(&self) -> Vec<&str> {
        self.slots.iter().map(|s| s.complaint.as_str()).filter(|c| !c.is_empty()).collect()
    }

    /// Runs every view and every panel once and says what went wrong.
    pub fn rehearse(&mut self) -> Vec<String> {
        let mut wrong = Vec::new();
        for s in self.slots.iter_mut().filter(|s| s.group != MENU) {
            wrong.extend(self.script.view(&mut s.widget, 1).err());
            if s.widget.has_panel() {
                wrong.extend(self.script.panel(&mut s.widget, Value::Nil, 1).err());
            }
        }
        wrong
    }

    pub fn missing(&self) -> Vec<String> {
        let named =
            self.layout.main.iter().flatten().filter(|n| !self.slots.iter().any(|s| s.widget.name == **n)).cloned();
        // There is one monitor here, so the widgets of the others are only read.
        let other = self.layout.other.iter().flatten().filter(|n| self.script.load_widget(n).is_err()).cloned();
        named.chain(other).collect()
    }
}

fn app_bar(s: &Surface) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: s.hwnd.unwrap_or_default(),
        uCallbackMessage: win::WM_APPBAR,
        uEdge: ABE_TOP,
        ..Default::default()
    }
}

/// What a broken widget shows.
fn complaint(name: &str, color: Color) -> El {
    let leaf = |kind: Kind, size: f32| El {
        kind,
        id: None,
        glide: None,
        depth: 0.0,
        children: Vec::new(),
        gap: 7.0,
        pad: (0.0, 0.0),
        width: None,
        height: None,
        grow: 0.0,
        align: Align::Center,
        justify: Align::Start,
        fill: None,
        fill_to: None,
        hover: None,
        radius: 0.0,
        color,
        size,
        line: None,
        weight: 600,
        tabular: false,
        lines: 1,
        faded: false,
        click: None,
        menu: None,
        delete: None,
        from: None,
        at: (0.0, 0.0),
        shift: None,
        scroll: None,
        change: None,
        drag: None,
        carry: false,
    };
    El {
        children: vec![
            leaf(Kind::Icon { name: "circle-x".into(), solid: false }, 15.0),
            leaf(Kind::Text(name.into()), 13.0),
        ],
        ..leaf(Kind::Row, 13.0)
    }
}
