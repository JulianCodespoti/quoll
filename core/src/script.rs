//! Widgets are Lua files. Each runs in an environment of its own; a view that reads a source is run
//! again when that source changes.

pub mod appearance;

use crate::act;
use crate::gfx::Color;
use crate::hub::{self, Value};
use crate::keys;
use crate::tile::Gaps;
use crate::ui::{Align, El, Kind};
use crate::wm::{self, Rule};
use mlua::{Function, HookTriggers, Lua, LuaOptions, MetaMethod, StdLib, Table, UserData, UserDataMethods, VmState};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(PartialEq)]
pub struct Theme {
    pub font: String,
    pub bottom: bool,
    colors: HashMap<String, Color>,
    numbers: HashMap<String, f32>,
}

impl Theme {
    pub fn strip(&self, hidden: bool) -> (f32, f32) {
        let height = if hidden { 0.0 } else { self.number("bar_height") + self.number("bar_margin") };
        if self.bottom { (0.0, height) } else { (height, 0.0) }
    }

    pub fn color(&self, name: &str) -> Color {
        self.colors.get(name).copied().or_else(|| Color::parse(name)).unwrap_or(Color::rgb(255, 0, 255))
    }
    pub fn number(&self, name: &str) -> f32 {
        self.numbers.get(name).copied().unwrap_or(0.0)
    }
}

/// Widget names for the left, middle and right of a bar.
pub type Sides = [Vec<String>; 3];

#[derive(Default, PartialEq)]
pub struct Layout {
    pub main: Sides,
    /// For the bars on the other monitors.
    pub other: Sides,
    /// The widgets that stay while a game is in front. Without this, all of them do.
    pub game: Option<Vec<String>>,
}

pub struct Dock {
    pub size: f32,
    pub zoom: f32,
    pub show: String,
    pub pinned: Vec<String>,
    /// The menu of an app, drawn as a widget's panel.
    pub menu: Widget,
}

pub struct Banner {
    pub time: f32,
    pub view: Widget,
}

pub enum Run {
    Wm(String),
    Lua(Function),
}

pub struct Shortcut {
    pub chord: String,
    pub title: String,
    pub run: Run,
    /// Whether it goes on while the key is held.
    pub held: bool,
}

pub struct Keys {
    pub list: Vec<Shortcut>,
    pub alt_is_super: bool,
    /// Chords with the Windows key that go to Windows.
    pub leave: Vec<u32>,
}

pub struct Command {
    pub title: String,
    pub detail: String,
    pub icon: String,
    pub words: String,
    /// It stands for as many commands as there are games, and is told which.
    pub games: bool,
    /// It cannot be taken back, so it is asked for twice.
    pub sure: bool,
    /// It takes whatever is typed, and is told that.
    pub takes: bool,
    /// It is no command: the title is an app's name, and the words are what else it answers to.
    pub app: bool,
    /// It comes first when all of its name is typed, and is only offered before that.
    pub whole: bool,
    pub run: Function,
}

pub struct Widget {
    pub name: String,
    view: Function,
    panel: Option<Function>,
    pub panel_width: f32,
    pub click: Option<Function>,
    pub menu: Option<Function>,
    pub scroll: Option<Function>,
    /// Sources the last view and the last panel read.
    pub reads: BTreeSet<usize>,
    pub panel_reads: BTreeSet<usize>,
}

impl Widget {
    pub fn has_panel(&self) -> bool {
        self.panel.is_some()
    }
}

pub struct Script {
    lua: Lua,
    /// What the shell comes with.
    pub dir: PathBuf,
    /// While set, the user's own files are left out.
    plain: std::cell::Cell<bool>,
    pub theme: Theme,
    pub appearance: appearance::Appearance,
}

fn number(v: &mlua::Value) -> Option<f32> {
    match v {
        mlua::Value::Integer(i) => Some(*i as f32),
        mlua::Value::Number(n) => Some(*n as f32),
        _ => None,
    }
}

struct Source(usize);
impl UserData for Source {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |_, s, key: String| Ok(hub::read(s.0, &key)));
    }
}

thread_local! {
    static STEPS: RefCell<u32> = const { RefCell::new(0) };
}

/// Lua steps a view may take before it is stopped, in blocks of 100 000.
const PATIENCE: u32 = 50;

fn guarded<T>(f: impl FnOnce() -> mlua::Result<T>) -> Result<T, String> {
    STEPS.set(0);
    f().map_err(|e| explain(&e.to_string()))
}

/// One line that says where and what: `widgets/clock.lua:12: attempt to index a nil value`.
fn explain(error: &str) -> String {
    let what = error.lines().next().unwrap_or_default();
    let what = what.strip_prefix("runtime error: ").or(what.strip_prefix("syntax error: ")).unwrap_or(what);
    if what.contains(".lua:") {
        return what.into();
    }
    // Errors raised by the shell's own functions carry the place only in the traceback.
    let place = error.lines().skip(1).map(str::trim).find_map(|l| {
        let end = l.find(".lua:")? + 5;
        let digits = l[end..].bytes().take_while(u8::is_ascii_digit).count();
        Some(&l[..end + digits])
    });
    place.map_or(what.into(), |p| format!("{p}: {what}"))
}

static ASSETS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static HOME: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// Where wallpapers and other files that come with the shell are.
pub fn assets() -> PathBuf {
    ASSETS.get().cloned().unwrap_or_default()
}

/// The folder with the user's own settings. Without one, only what the shell comes with counts.
pub fn set_home(dir: Option<PathBuf>) {
    let _ = HOME.set(dir);
}

pub fn home() -> Option<PathBuf> {
    HOME.get().cloned().flatten()
}

/// A picture by its name: the user's own, or one that comes with the shell.
pub fn asset(name: &str) -> PathBuf {
    home().map(|h| h.join("assets").join(name)).filter(|p| p.exists()).unwrap_or_else(|| assets().join(name))
}

/// Runs a config file and returns its table. Each has an environment of its own.
fn evaluate(lua: &Lua, path: &Path, name: &str) -> Result<Table, String> {
    let code = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    guarded(|| {
        let env = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.set("__index", lua.globals())?;
        env.set_metatable(Some(meta))?;
        lua.load(code).set_name(format!("={name}")).set_environment(env).eval::<Table>()
    })
}

/// Lays the user's own table over the shipped one. Single values take the place of the shipped ones. In a list of the layout, "..." stands
/// for the shipped list. Of the lists, shortcuts replace the
/// one with the same keys and commands the one with the same title; without anything to run they only take it away. Window rules and other
/// words for apps go first, for the first that fits counts; the words for one app replace all the shipped ones for it.
fn merge(file: &str, base: Table, own: Table) -> mlua::Result<Table> {
    for pair in own.pairs::<mlua::Value, mlua::Value>() {
        let (k, v) = pair?;
        match (&k, &v) {
            (mlua::Value::Integer(_), _) => {}
            (mlua::Value::String(s), mlua::Value::Table(rules)) if file == "windows.lua" && *s == "rules" => {
                let mut all: Vec<mlua::Value> = rules.sequence_values().collect::<mlua::Result<_>>()?;
                if let Some(shipped) = base.get::<Option<Table>>("rules")? {
                    all.extend(shipped.sequence_values().collect::<mlua::Result<Vec<mlua::Value>>>()?);
                }
                base.set("rules", all)?;
            }
            (mlua::Value::String(s), mlua::Value::Table(other)) if file == "layout.lua" && *s == "other" => {
                match base.get::<Option<Table>>("other")? {
                    Some(shipped) => base.set("other", merge(file, shipped, other.clone())?)?,
                    None => base.set("other", other.clone())?,
                }
            }
            (_, mlua::Value::Table(list)) if file == "layout.lua" => {
                let shipped: Vec<String> = base.get::<Option<Vec<String>>>(k.clone())?.unwrap_or_default();
                let mut all: Vec<String> = Vec::new();
                for name in list.sequence_values::<String>() {
                    match name?.as_str() {
                        "..." => all.extend(shipped.iter().filter(|s| !all.contains(s)).cloned().collect::<Vec<_>>()),
                        n => all.push(n.into()),
                    }
                }
                base.set(k, all)?;
            }
            _ => base.set(k, v)?,
        }
    }
    let own: Vec<Table> = own.sequence_values().collect::<mlua::Result<_>>()?;
    if own.is_empty() {
        return Ok(base);
    }
    // What two rows have in common when one is meant to replace the other. Other words for an app are no command of its name.
    let name = |r: &Table| -> mlua::Result<Option<String>> {
        if file == "keys.lua" {
            return Ok(r.get::<Option<String>>(1)?.map(|c| keys::parse(&c).map_or(c, |n| n.to_string())));
        }
        let kind = if r.get::<Option<bool>>("app")? == Some(true) { "app" } else { "command" };
        Ok(r.get::<Option<String>>("title")?.map(|t| format!("{kind} {t}")))
    };
    let runs = |r: &Table| -> mlua::Result<bool> {
        let run: mlua::Value = if file == "keys.lua" { r.get(3)? } else { r.get("run")? };
        Ok(!matches!(run, mlua::Value::Nil | mlua::Value::Boolean(false)))
    };
    let theirs: HashSet<String> =
        own.iter().map(name).collect::<mlua::Result<Vec<_>>>()?.into_iter().flatten().collect();
    // Of two apps that answer to a word, the one the user has named for it comes first.
    let (mut first, mut last) = (Vec::new(), Vec::new());
    for r in own {
        if name(&r)?.is_some_and(|n| n.starts_with("app ")) {
            first.push(r);
        } else if runs(&r)? {
            last.push(r);
        }
    }
    let mut rows = first;
    for r in base.clone().sequence_values::<Table>() {
        let r = r?;
        if !name(&r)?.is_some_and(|n| theirs.contains(&n)) {
            rows.push(r);
        }
    }
    rows.append(&mut last);
    for i in 1..=base.raw_len().max(rows.len()) {
        base.set(i, rows.get(i - 1).cloned())?;
    }
    Ok(base)
}

impl Script {
    pub fn new(dir: &Path) -> Result<Script, String> {
        let _ = ASSETS.set(dir.join("assets"));
        let make = || -> mlua::Result<Lua> {
            let lua =
                Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8, LuaOptions::default())?;
            lua.set_hook(HookTriggers::new().every_nth_instruction(100_000), |_, _| {
                STEPS.with_borrow_mut(|n| {
                    *n += 1;
                    if *n > PATIENCE { Err(mlua::Error::runtime("took too long")) } else { Ok(VmState::Continue) }
                })
            })?;
            let g = lua.globals();
            g.set("source", {
                let t = lua.create_table()?;
                let meta = lua.create_table()?;
                meta.set(
                    "__index",
                    lua.create_function(|lua, (_, kind): (Table, String)| {
                        lua.create_function(move |_, args: Option<Table>| {
                            hub::open(&kind, args).map(Source).map_err(mlua::Error::runtime)
                        })
                    })?,
                )?;
                t.set_metatable(Some(meta))?;
                t
            })?;
            act::install(&lua)?;
            g.set("home", home().unwrap_or_default().to_string_lossy().into_owned())?;
            lua.load(include_str!("prelude.lua")).set_name("=prelude").exec()?;
            Ok(lua)
        };
        let lua = make().map_err(|e| e.to_string())?;
        let mut s = Script {
            lua,
            dir: dir.into(),
            plain: Default::default(),
            appearance: Default::default(),
            theme: Theme { font: String::new(), bottom: false, colors: HashMap::new(), numbers: HashMap::new() },
        };
        if let Err(e) = s.initial() {
            eprintln!("{e}");
            s.appearance.error = Some(e);
        }
        s.theme = match s.read_theme() {
            Ok(theme) => theme,
            Err(e) => {
                s.appearance.error = Some(e);
                s.sure(Script::read_theme)?
            }
        };
        Ok(s)
    }

    /// The user's own version of a file, if there is one.
    pub fn own(&self, file: &str) -> Option<PathBuf> {
        home().filter(|_| !self.plain.get()).map(|h| h.join(file)).filter(|p| p.is_file())
    }

    /// For the start: a mistake in the user's own files must not leave anyone without a shell, so what it comes with takes their place.
    pub fn sure<T>(&self, load: impl Fn(&Script) -> Result<T, String>) -> Result<T, String> {
        load(self).or_else(|e| {
            self.plain.set(true);
            let shipped = load(self);
            self.plain.set(false);
            if shipped.is_ok() && home().is_some() {
                eprintln!("{e}");
            }
            shipped.map_err(|_| e)
        })
    }

    fn eval(&self, file: &str) -> Result<Table, String> {
        self.overlay(file, self.appearance.layer.as_ref())
    }

    fn overlay(&self, file: &str, layer: Option<&Table>) -> Result<Table, String> {
        let base = self.base(file)?;
        if !self.plain.get() && matches!(file, "theme.lua" | "layout.lua" | "windows.lua") {
            if let Some(t) = layer {
                return guarded(|| merge(file, base, t.get(file.trim_end_matches(".lua"))?));
            }
        }
        Ok(base)
    }

    fn base(&self, file: &str) -> Result<Table, String> {
        let shipped = self.dir.join(file);
        let Some(own) = self.own(file) else { return evaluate(&self.lua, &shipped, file) };
        let name = format!("your {file}");
        let own = evaluate(&self.lua, &own, &name)?;
        // A widget is taken whole.
        if file.starts_with("widgets/") || !shipped.exists() {
            return Ok(own);
        }
        merge(file, evaluate(&self.lua, &shipped, file)?, own).map_err(|e| format!("{name}: {e}"))
    }

    fn read_theme(&self) -> Result<Theme, String> {
        Self::theme_from(&self.eval("theme.lua")?)
    }

    fn theme_from(t: &Table) -> Result<Theme, String> {
        let mut font = "Inter".to_string();
        let mut bottom = false;
        let (mut colors, mut numbers) = (HashMap::new(), HashMap::new());
        for pair in t.pairs::<String, mlua::Value>() {
            let (k, v) = pair.map_err(|e| e.to_string())?;
            match v {
                mlua::Value::String(s) if k == "font" => font = s.to_string_lossy(),
                mlua::Value::String(s) if k == "bar_position" => {
                    bottom = match s.to_string_lossy().as_str() {
                        "top" => false,
                        "bottom" => true,
                        _ => return Err("theme.lua: bar_position must be top or bottom".into()),
                    };
                }
                mlua::Value::String(s) => {
                    let s = s.to_string_lossy();
                    colors.insert(k.clone(), Color::parse(&s).ok_or(format!("theme.lua: {k} is not a colour"))?);
                }
                v => {
                    numbers.insert(k.clone(), number(&v).ok_or(format!("theme.lua: {k} is not a number"))?);
                }
            }
        }
        if !numbers.contains_key("bar_height") {
            return Err("theme.lua: bar_height is required".into());
        }
        numbers.entry("font_scale".into()).or_insert(1.0);
        numbers.entry("bar_radius".into()).or_insert(32.0);
        for (key, low, high) in [
            ("bar_height", 26., 64.),
            ("bar_margin", 0., 32.),
            ("gap", 0., 32.),
            ("bar_radius", 0., 32.),
            ("panel_radius", 0., 40.),
            ("blur", 0., 24.),
            ("motion", 0., 2.),
            ("font_scale", 0.8, 1.25),
            ("panel_light", 0., 1.),
            ("glass_light", 0., 1.),
            ("dock_light", 0., 1.),
        ] {
            if numbers.get(key).is_some_and(|v| !(low..=high).contains(v)) || colors.contains_key(key) {
                return Err(format!("theme.lua: {key} must be {low} to {high}"));
            }
        }
        if numbers.contains_key("bar_position") || numbers.contains_key("font") || font.trim().is_empty() {
            return Err("theme.lua: font and bar_position must be names".into());
        }
        Ok(Theme { colors, numbers, font, bottom })
    }

    pub fn load_layout(&self) -> Result<Layout, String> {
        Self::layout_from(&self.eval("layout.lua")?)
    }

    fn layout_from(t: &Table) -> Result<Layout, String> {
        let sides = |t: &Table| -> Result<Sides, String> {
            let list = |k: &str| {
                t.get::<Option<Vec<String>>>(k)
                    .map(Option::unwrap_or_default)
                    .map_err(|e| format!("layout.lua: {k}: {e}"))
            };
            let sides = [list("left")?, list("center")?, list("right")?];
            let mut seen = HashSet::new();
            for n in sides.iter().flatten() {
                if n.is_empty() || n.contains(['/', '\\', ':']) || n == "appearance" || !seen.insert(n) {
                    return Err(format!("layout.lua: invalid or repeated widget {n:?}"));
                }
            }
            Ok(sides)
        };
        let other = t.get::<Option<Table>>("other").map_err(|e| format!("layout.lua: other: {e}"))?;
        let game = t.get::<Option<Vec<String>>>("game").map_err(|e| format!("layout.lua: game: {e}"))?;
        Ok(Layout { game, main: sides(t)?, other: other.as_ref().map(sides).transpose()?.unwrap_or_default() })
    }

    /// How notifications look while they come in: `width`, `time` in seconds, and a view of the list.
    pub fn load_banner(&self) -> Result<Banner, String> {
        let t = self.eval("banner.lua")?;
        let bad = |e: mlua::Error| format!("banner.lua: {e}");
        let time = t.get::<Option<f32>>("time").map_err(bad)?.unwrap_or(6.0);
        Ok(Banner { time, view: self.bare("banner", &t)? })
    }

    /// A panel without a capsule.
    fn bare(&self, name: &str, t: &Table) -> Result<Widget, String> {
        let bad = |e: mlua::Error| format!("{name}.lua: {e}");
        Ok(Widget {
            name: name.into(),
            view: self.lua.create_function(|_, ()| Ok(())).map_err(bad)?,
            panel: Some(t.get("view").map_err(|_| format!("{name}.lua: view must be a function"))?),
            panel_width: t.get::<Option<f32>>("width").map_err(bad)?.unwrap_or(260.0),
            click: None,
            menu: None,
            scroll: None,
            reads: BTreeSet::new(),
            panel_reads: BTreeSet::new(),
        })
    }

    pub fn load_dock(&self) -> Result<Dock, String> {
        let t = self.eval("dock.lua")?;
        let bad = |e: mlua::Error| format!("dock.lua: {e}");
        let number = |k: &str, or: f32| t.get::<Option<f32>>(k).map(|v| v.unwrap_or(or)).map_err(bad);
        let menu: Table =
            t.get("menu").map_err(|_| "dock.lua: menu must be a table with a view function".to_string())?;
        Ok(Dock {
            size: number("size", 48.0)?.clamp(24.0, 96.0),
            zoom: number("zoom", 48.0)?.clamp(24.0, 96.0),
            show: t.get::<Option<String>>("show").map_err(bad)?.unwrap_or("empty".into()),
            pinned: t.get::<Option<Vec<String>>>("pinned").map_err(bad)?.unwrap_or_default(),
            menu: self.bare("dock", &menu)?,
        })
    }

    /// Shortcuts are written `{ "super+left", "Title", "focus left" }`; the last part may also be a
    /// function.
    pub fn load_keys(&self) -> Result<Keys, String> {
        let t = self.eval("keys.lua")?;
        let mut list = Vec::new();
        for (i, row) in t.sequence_values::<Table>().enumerate() {
            let read = || -> mlua::Result<Shortcut> {
                let row = row?;
                let run = match row.get::<mlua::Value>(3)? {
                    mlua::Value::Function(f) => Run::Lua(f),
                    mlua::Value::String(s) => Run::Wm(s.to_string_lossy()),
                    _ => return Err(mlua::Error::runtime("the third part must be a window command or a function")),
                };
                let steps = matches!(&run, Run::Wm(l) if ["focus", "resize", "workspace next", "workspace previous", "group next", "group previous"].iter().any(|s| l.starts_with(s)));
                let held = row.get::<Option<bool>>("held")?.unwrap_or(steps);
                Ok(Shortcut { chord: row.get(1)?, title: row.get(2)?, run, held })
            };
            let s = read().map_err(|e| format!("keys.lua: shortcut {}: {}", i + 1, explain(&e.to_string())))?;
            keys::parse(&s.chord).map_err(|e| format!("keys.lua: {e}"))?;
            list.push(s);
        }
        let mut seen = HashMap::new();
        for s in &list {
            if let Some(other) = seen.insert(keys::parse(&s.chord).unwrap(), &s.title) {
                return Err(format!("keys.lua: {} is used twice, for \"{other}\" and \"{}\"", s.chord, s.title));
            }
        }
        let sup: Option<String> = t.get("super").map_err(|e| format!("keys.lua: super: {e}"))?;
        let mut leave = Vec::new();
        for c in t.get::<Option<Vec<String>>>("leave").map_err(|e| format!("keys.lua: leave: {e}"))?.unwrap_or_default()
        {
            leave.push(keys::parse(&c).map_err(|e| format!("keys.lua: leave: {e}"))?);
        }
        Ok(Keys { alt_is_super: sup.as_deref() == Some("alt"), list, leave })
    }

    pub fn load_windows(&self) -> Result<wm::Settings, String> {
        Self::windows_from(&self.eval("windows.lua")?, &self.theme)
    }

    fn windows_from(t: &Table, theme: &Theme) -> Result<wm::Settings, String> {
        let read = || -> mlua::Result<wm::Settings> {
            let whole = |k: &str, or: i32, high: i32| {
                let v = t.get::<Option<i32>>(k)?.unwrap_or(or);
                if !(0..=high).contains(&v) {
                    return Err(mlua::Error::runtime(format!("{k} must be 0 to {high}")));
                }
                Ok(v)
            };
            let yes = |k: &str| t.get::<Option<bool>>(k).map(|v| v.unwrap_or(true));
            let color =
                |k: &str, or: Color| t.get::<Option<String>>(k).map(|c| c.map_or(or, |name| theme.color(&name)));
            let active = color("active", theme.color("accent"))?;
            let mut rules = Vec::new();
            for r in t.get::<Option<Vec<Table>>>("rules")?.unwrap_or_default() {
                rules.push(Rule {
                    app: r.get::<Option<String>>("app")?.unwrap_or_default().to_lowercase(),
                    title: r.get::<Option<String>>("title")?.unwrap_or_default(),
                    float: r.get("float")?,
                    ignore: r.get::<Option<bool>>("ignore")?.unwrap_or(false),
                    workspace: r.get("workspace")?,
                    pin: r.get::<Option<bool>>("pin")?.unwrap_or(false),
                    size: r.get::<Option<Vec<i32>>>("size")?.filter(|s| s.len() == 2).map(|s| (s[0], s[1])),
                });
            }
            let settings = wm::Settings {
                gaps: Gaps {
                    inner: whole("gaps_in", 6, 40)?,
                    outer: whole("gaps_out", 12, 64)?,
                    border: whole("border", 2, 10)?,
                    tabs: 24,
                },
                tile: yes("tile")?,
                follow_mouse: yes("follow_mouse")?,
                icons: yes("desktop_icons")?,
                motion: theme.number("motion") != 0.0,
                ring: (active, color("active_to", active)?),
                quiet: color("inactive", theme.color("glass"))?,
                rules,
                top: theme.strip(false).0,
                bottom: theme.strip(false).1,
            };
            crate::games::set_launchers(t.get::<Option<Vec<String>>>("launchers")?.unwrap_or_default());
            Ok(settings)
        };
        read().map_err(|e| format!("windows.lua: {}", explain(&e.to_string())))
    }

    pub fn load_commands(&self) -> Result<Vec<Command>, String> {
        let t = self.eval("commands.lua")?;
        t.sequence_values::<Table>()
            .map(|c| {
                let c = c?;
                let title: String = c.get("title")?;
                let words =
                    format!("{} {}", title, c.get::<Option<String>>("keywords")?.unwrap_or_default()).to_lowercase();
                Ok(Command {
                    title,
                    words,
                    detail: c.get::<Option<String>>("detail")?.unwrap_or_default(),
                    icon: c.get("icon")?,
                    games: c.get::<Option<bool>>("games")?.unwrap_or(false),
                    sure: c.get::<Option<bool>>("sure")?.unwrap_or(false),
                    takes: c.get::<Option<bool>>("takes")?.unwrap_or(false),
                    app: c.get::<Option<bool>>("app")?.unwrap_or(false),
                    whole: c.get::<Option<bool>>("whole")?.unwrap_or(false),
                    run: c.get("run")?,
                })
            })
            .collect::<mlua::Result<_>>()
            .map_err(|e| format!("commands.lua: {e}"))
    }

    pub fn load_widget(&self, name: &str) -> Result<Widget, String> {
        let t = self.eval(&format!("widgets/{name}.lua"))?;
        let get = |k: &str| t.get::<Option<Function>>(k).map_err(|_| format!("{name}: {k} must be a function"));
        let panel: Option<Table> = t.get("panel").map_err(|_| format!("{name}: panel must be a table"))?;
        let (panel, panel_width) = match panel {
            Some(p) => (
                Some(p.get::<Function>("view").map_err(|_| format!("{name}: panel.view must be a function"))?),
                p.get::<Option<f32>>("width").ok().flatten().unwrap_or(320.0),
            ),
            None => (None, 0.0),
        };
        Ok(Widget {
            name: name.into(),
            view: get("view")?.ok_or(format!("{name}: no view function"))?,
            panel,
            panel_width,
            click: get("on_click")?,
            menu: get("on_menu")?,
            scroll: get("on_scroll")?,
            reads: BTreeSet::new(),
            panel_reads: BTreeSet::new(),
        })
    }

    /// Everything that is set, in words, for `tileshell config`.
    pub fn report(&self) -> Result<String, String> {
        let mut out = format!("shipped  {}\n", self.dir.display());
        out += &match home() {
            Some(h) => format!("yours    {}\n", h.display()),
            None => "yours    not in use, for a folder was named\n".into(),
        };
        if let Some(e) = &self.appearance.error {
            return Err(e.clone());
        }
        let layout = self.load_layout()?;
        let w = self.load_windows()?;
        if !self.appearance.raw.is_empty() {
            out += &format!("yours    appearance.ini\n{}\n", self.appearance.raw);
        }
        out += &format!(
            "\n{} bar, {} high, margin {}, gap {}, font {} x{}, motion {}, border {}, gaps {} / {}\n",
            if self.theme.bottom { "bottom" } else { "top" },
            self.theme.number("bar_height"),
            self.theme.number("bar_margin"),
            self.theme.number("gap"),
            self.theme.font,
            self.theme.number("font_scale"),
            self.theme.number("motion"),
            w.gaps.border,
            w.gaps.inner,
            w.gaps.outer
        );
        let mut widgets: Vec<String> =
            layout.main.iter().chain(&layout.other).flatten().map(|n| format!("widgets/{n}.lua")).collect();
        widgets.sort();
        widgets.dedup();
        for f in ["layout.lua", "theme.lua", "keys.lua", "windows.lua", "dock.lua", "banner.lua", "commands.lua"]
            .into_iter()
            .map(String::from)
            .chain(widgets)
        {
            if self.own(&f).is_some() {
                out += &format!("yours    {f}\n");
            }
        }
        for (name, sides) in [("bar", &layout.main), ("bar on other monitors", &layout.other)] {
            out += &format!(
                "\n{name}\n  left    {}\n  centre  {}\n  right   {}\n",
                sides[0].join(", "),
                sides[1].join(", "),
                sides[2].join(", ")
            );
        }
        let keys = self.load_keys()?;
        out += &format!("\nshortcuts (super is the {} key)\n", if keys.alt_is_super { "Alt" } else { "Windows" });
        for k in &keys.list {
            let what = match &k.run {
                Run::Wm(line) => format!("  [{line}]"),
                Run::Lua(_) => String::new(),
            };
            out += &format!("  {:<28} {}{what}\n", k.chord, k.title);
        }
        out += "\ncommands\n";
        for c in self.load_commands()?.iter().filter(|c| !c.app) {
            out += &format!("  {}\n", c.title);
        }
        Ok(out)
    }

    /// Runs a view for one monitor. `None` means the widget has nothing to show.
    pub fn view(&self, w: &mut Widget, screen: usize) -> Result<Option<El>, String> {
        hub::record();
        let out = guarded(|| w.view.call::<Option<Table>>(screen));
        w.reads = hub::recorded();
        self.tree(out, &w.name, Kind::Row)
    }

    /// `about` is an app, for the dock's menu. For a widget it is the page to open on, given once. `screen` counts from the left.
    pub fn panel(&self, w: &mut Widget, about: Value, screen: usize) -> Result<Option<El>, String> {
        let Some(f) = &w.panel else { return Ok(None) };
        hub::record();
        let out = if w.name == "appearance" {
            guarded(|| {
                let editor = self.appearance.editor.as_ref().ok_or_else(|| mlua::Error::runtime("editor closed"))?;
                editor.set("error", self.appearance.error.as_deref())?;
                f.call::<Option<Table>>((about, screen, editor.clone()))
            })
        } else {
            guarded(|| f.call::<Option<Table>>((about, screen)))
        };
        w.panel_reads = hub::recorded();
        self.tree(out, &w.name, Kind::Column)
    }

    fn tree(&self, out: Result<Option<Table>, String>, name: &str, outer: Kind) -> Result<Option<El>, String> {
        let Some(t) = out? else { return Ok(None) };
        let e = self.element(&t, Some(outer)).map_err(|e| format!("{name}: {}", explain(&e.to_string())))?;
        Ok(Some(e))
    }

    fn element(&self, t: &Table, bare: Option<Kind>) -> mlua::Result<El> {
        let kind: Option<String> = t.get("kind")?;
        let amount = || t.get::<Option<f32>>("value").map(|v| v.unwrap_or(0.0));
        let words = || t.get::<Option<String>>("value").map(Option::unwrap_or_default);
        let kind = match (kind.as_deref(), bare) {
            (None, Some(k)) => k,
            (Some("row"), _) => Kind::Row,
            (Some("column"), _) => Kind::Column,
            (Some("grid"), _) => Kind::Grid(t.get::<Option<usize>>("columns")?.unwrap_or(2).max(1)),
            (Some("board"), _) => Kind::Board,
            (Some("text"), _) => Kind::Text(words()?),
            (Some("icon"), _) => Kind::Icon { name: words()?, solid: t.get::<Option<bool>>("solid")?.unwrap_or(false) },
            (Some("ring"), _) => Kind::Ring(amount()? / 100.0),
            (Some("slider"), _) => Kind::Slider(amount()? / 100.0),
            (Some("graph"), _) => Kind::Graph(
                t.get::<Option<Vec<f32>>>("value")?.unwrap_or_default().into_iter().map(|v| v / 100.0).collect(),
            ),
            (Some("image"), _) => Kind::Image(words()?),
            (Some("space"), _) => Kind::Space,
            (Some("divider"), _) => Kind::Divider,
            (k, _) => {
                return Err(mlua::Error::runtime(format!(
                    "unknown element {k:?}; use row, column, grid, board, text, icon, ring, slider, graph, image, tile, button, spacer or divider"
                )));
            }
        };
        let color = |k: &str| t.get::<Option<String>>(k).map(|c| c.map(|c| self.theme.color(&c)));
        let num = |k: &str| t.get::<Option<f32>>(k);
        let align = |k: &str, default: Align| -> mlua::Result<Align> {
            Ok(match t.get::<Option<String>>(k)?.as_deref() {
                None => default,
                Some("start") => Align::Start,
                Some("center") => Align::Center,
                Some("end") => Align::End,
                Some("stretch") => Align::Stretch,
                Some(o) => {
                    return Err(mlua::Error::runtime(format!("{k} = \"{o}\": use start, center, end or stretch")));
                }
            })
        };
        let pad = match t.get::<mlua::Value>("pad")? {
            mlua::Value::Table(p) => (p.get(1)?, p.get(2)?),
            v => number(&v).map_or((0.0, 0.0), |p| (p, p)),
        };
        let mut children = Vec::new();
        if matches!(kind, Kind::Row | Kind::Column | Kind::Grid(_) | Kind::Board | Kind::Slider(_) | Kind::Ring(_)) {
            // Holes are fine: `condition and element or nil` leaves one.
            let mut found: Vec<(i64, Table)> = Vec::new();
            for pair in t.pairs::<mlua::Value, mlua::Value>() {
                if let (mlua::Value::Integer(i), mlua::Value::Table(c)) = pair? {
                    found.push((i, c));
                }
            }
            found.sort_by_key(|(i, _)| *i);
            for (_, c) in found {
                children.push(self.element(&c, None)?);
            }
        }
        let (gap, across, tint, size, radius) = match kind {
            Kind::Row => (8.0, Align::Center, "text", 13.0, 0.0),
            Kind::Column | Kind::Grid(_) => (8.0, Align::Stretch, "text", 13.0, 0.0),
            Kind::Slider(_) => (8.0, Align::Center, "text", 13.0, 18.0),
            Kind::Icon { .. } => (0.0, Align::Center, "text", 16.0, 0.0),
            Kind::Ring(_) => (2.0, Align::Center, "accent", 16.0, 0.0),
            Kind::Graph(_) => (0.0, Align::Center, "accent", 13.0, 0.0),
            Kind::Image(_) => (0.0, Align::Center, "text", 48.0, 12.0),
            Kind::Divider => (0.0, Align::Center, "edge", 1.0, 0.0),
            _ => (0.0, Align::Center, "text", 13.0, 0.0),
        };
        Ok(El {
            id: t.get::<mlua::Value>("id").map(|v| match v {
                mlua::Value::Nil => None,
                v => v.to_string().ok(),
            })?,
            glide: t.get("glide")?,
            depth: num("depth")?.unwrap_or(0.0),
            children,
            gap: num("gap")?.unwrap_or(gap),
            pad,
            at: (num("x")?.unwrap_or(0.0), num("y")?.unwrap_or(0.0)),
            width: num("width")?,
            height: num("height")?.or(matches!(kind, Kind::Slider(_)).then_some(48.0)),
            grow: num("grow")?.unwrap_or(0.0),
            align: align("align", across)?,
            justify: align("justify", Align::Start)?,
            fill: color("fill")?.or(matches!(kind, Kind::Slider(_)).then(|| self.theme.color("fill"))),
            fill_to: color("fill_to")?,
            hover: color("hover")?.or(matches!(kind, Kind::Slider(_)).then(|| self.theme.color("hover").fade(0.6))),
            radius: num("radius")?.unwrap_or(radius),
            color: color("color")?.unwrap_or_else(|| self.theme.color(tint)),
            size: num("size")?.unwrap_or(size),
            line: num("line")?,
            weight: t.get::<Option<u16>>("weight")?.unwrap_or(500),
            tabular: t.get::<Option<bool>>("tabular")?.unwrap_or(false),
            faded: t.get::<Option<bool>>("faded")?.unwrap_or(false),
            lines: t.get::<Option<usize>>("lines")?.unwrap_or(1).clamp(1, 12),
            click: t.get("on_click")?,
            menu: t.get("on_menu")?,
            delete: t.get("on_delete")?,
            scroll: t.get("on_scroll")?,
            change: t.get("on_change")?,
            from: num("from")?.map(|v| v / 100.0),
            shift: t.get("on_move")?,
            drag: t.get("drag")?,
            carry: t.get::<Option<bool>>("carry")?.unwrap_or(false),
            kind,
        })
    }

    pub fn call(&self, f: &Function, arg: impl mlua::IntoLuaMulti) -> Result<(), String> {
        guarded(|| f.call::<()>(arg))
    }

    /// Frees what the last views left behind; called when the shell has nothing else to do.
    pub fn tidy(&self) {
        let _ = self.lua.gc_collect();
    }
}

impl mlua::IntoLua for Value {
    fn into_lua(self, lua: &Lua) -> mlua::Result<mlua::Value> {
        Ok(match self {
            Value::Nil => mlua::Value::Nil,
            Value::Bool(b) => mlua::Value::Boolean(b),
            // Whole numbers print without a decimal point.
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => mlua::Value::Integer(n as i64),
            Value::Num(n) => mlua::Value::Number(n),
            Value::Text(s) => mlua::Value::String(lua.create_string(s)?),
            Value::List(l) => mlua::Value::Table(lua.create_sequence_from(l)?),
            Value::Map(m) => mlua::Value::Table(lua.create_table_from(m)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(file: &str, base: &str, own: &str, show: &str) -> String {
        let lua = Lua::new();
        let table = |code: &str| lua.load(code).eval::<Table>().unwrap();
        lua.globals().set("t", merge(file, table(base), table(own)).unwrap()).unwrap();
        lua.load(show).eval::<String>().unwrap()
    }

    #[test]
    fn own_settings_lie_over_the_shipped_ones() {
        assert_eq!(merged("theme.lua", "{ accent = '#1', gap = 8 }", "{ accent = '#2' }", "t.accent .. t.gap"), "#28");
        let keys =
            "{ super = 'alt', { 'super+a', 'One', 'x' }, { 'super+b', 'Two', 'x' }, { 'super+c', 'Three', 'x' } }";
        let list = "local o = t.super; for i, k in ipairs(t) do o = o .. ' ' .. k[2] end; return o";
        // The same keys in another order are the same shortcut, and one without anything to run is gone.
        assert_eq!(
            merged(
                "keys.lua",
                keys,
                "{ super = 'win', { 'super+b', 'Mine', 'y' }, { 'super+c' }, { 'super+d', 'New', 'y' } }",
                list
            ),
            "win One Mine New"
        );
        let commands = "{ super = '', { title = 'A', run = 1 }, { title = 'App', app = true, run = 1 }, { title = 'B', run = 1 } }";
        let titles = "local o = ''; for i, k in ipairs(t) do o = o .. ' ' .. k.title .. k.run end; return o";
        assert_eq!(
            merged(
                "commands.lua",
                commands,
                "{ { title = 'B', run = 2 }, { title = 'A', run = false }, { title = 'App', app = true, run = 2 } }",
                titles
            ),
            " App2 B2"
        );
        let layout = "{ right = { 'a', 'b' }, left = { 'l' }, other = { right = { 'c' }, center = { 'd' } } }";
        let own = "{ right = { 'new', '...' }, other = { right = { '...', 'end' } } }";
        let sides = "table.concat(t.right) .. table.concat(t.left) .. table.concat(t.other.right) .. table.concat(t.other.center)";
        assert_eq!(merged("layout.lua", layout, own, sides), "newablcendd");
        assert_eq!(
            merged(
                "windows.lua",
                "{ rules = { { app = 'a' } } }",
                "{ rules = { { app = 'b' } } }",
                "t.rules[1].app .. t.rules[2].app"
            ),
            "ba"
        );
    }

    #[test]
    fn errors_name_the_file_and_line() {
        let raised = "runtime error: unknown source \"x\"\nstack traceback:\n\t[C]: in ?\n\twidgets/a.lua:7: in function <widgets/a.lua:6>";
        assert_eq!(explain(raised), "widgets/a.lua:7: unknown source \"x\"");
        assert_eq!(
            explain("syntax error: widgets/a.lua:1: unexpected symbol\nmore"),
            "widgets/a.lua:1: unexpected symbol"
        );
        assert_eq!(explain("something else"), "something else");
    }
}
