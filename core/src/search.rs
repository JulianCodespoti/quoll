//! Search: apps, settings, commands and sums on every keystroke, files a moment later.

use crate::helper;
use crate::hub::{Note, post};
use crate::index;
use crate::keys;
use crate::script::{Command, Shortcut};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct App {
    pub name: String,
    lower: String,
    pub id: String,
    /// The program it starts, in lower case; empty when Windows does not say.
    program: String,
    /// What its program is called, if it is known by that: "winword". Empty for all but one of the apps that share a program.
    stem: String,
}

impl App {
    /// Whether it lies where games lie. Some are only known by the file that starts them.
    fn game(&self) -> bool {
        if [&self.program, &self.id]
            .iter()
            .any(|t| t.contains("steam://rungameid/") || t.contains("com.epicgames.launcher://apps/"))
        {
            return true;
        }
        // A launcher's shortcuts to its games all start the launcher.
        if let Some(own) = crate::games::launcher(&self.program) {
            return !self.lower.contains(own.split(' ').next().unwrap_or_default());
        }
        let place =
            if self.program.is_empty() { self.id.strip_prefix("file:").unwrap_or_default() } else { &self.program };
        crate::games::by_path(place) == Some(true)
    }
}

#[derive(Default)]
pub struct Catalog {
    pub apps: Vec<App>,
    pub settings: Settings,
    usage: HashMap<String, (f64, f64)>,
    /// Those that are pinned to the dock. They go ahead of their equals.
    pub pins: Vec<String>,
}

/// Web apps share the browser's program, and scripts share a terminal; the browser and the terminal answer to its name.
fn name_stems(apps: &mut [App]) {
    let mut best: HashMap<String, usize> = HashMap::new();
    for (i, a) in apps.iter().enumerate().filter(|(_, a)| !a.program.is_empty()) {
        let stem = a.program.rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe");
        let order = |n: usize| (!apps[n].lower.contains(stem), apps[n].lower.len());
        best.entry(a.program.clone())
            .and_modify(|b| {
                if order(i) < order(*b) {
                    *b = i
                }
            })
            .or_insert(i);
    }
    for (program, i) in best {
        // chrome_proxy.exe only starts web apps.
        apps[i].stem = program
            .rsplit('\\')
            .next()
            .and_then(|p| p.strip_suffix(".exe"))
            .filter(|p| !p.ends_with("_proxy"))
            .unwrap_or_default()
            .into();
    }
}

fn today() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() / 86400.0)
}

impl Catalog {
    pub fn load() -> Catalog {
        let dir = helper::cache();
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        let mut apps: Vec<App> = read("apps.tsv")
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, '\t');
                let (name, id) = (p.next()?, p.next()?);
                Some(App {
                    name: name.into(),
                    lower: name.to_lowercase(),
                    id: id.into(),
                    program: p.next()?.to_lowercase(),
                    stem: String::new(),
                })
            })
            .collect();
        name_stems(&mut apps);
        let usage = read("usage.tsv")
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, '\t');
                let (score, day) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
                Some((p.next()?.to_string(), (score, day)))
            })
            .collect();
        Catalog { apps, usage, settings: Settings::default(), pins: Vec::new() }
    }

    /// What to open to start an app.
    pub fn target(id: &str) -> String {
        id.strip_prefix("file:").map_or_else(|| format!("shell:AppsFolder\\{id}"), String::from)
    }

    /// How the program behind something that was opened may be called, without its ending. Nothing for files and the like.
    pub fn programs(&self, target: &str) -> Vec<String> {
        let stem = |path: &str| {
            path.to_lowercase().rsplit(['\\', '/']).next().and_then(|f| f.strip_suffix(".exe").map(String::from))
        };
        match self.apps.iter().find(|a| Catalog::target(&a.id) == target) {
            Some(a) => stem(&a.program).into_iter().chain([a.lower.replace(' ', "")]).collect(),
            None => stem(target).into_iter().collect(),
        }
    }

    pub fn program(&self, n: usize) -> &str {
        &self.apps[n].program
    }

    pub fn named(&self, name: &str) -> Option<usize> {
        self.apps.iter().position(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// The app a window belongs to, by the name the window gives itself or by its program.
    pub fn of(&self, exe: &str, id: Option<&str>) -> Option<usize> {
        let exe = exe.to_lowercase();
        let id = if exe.ends_with(r"\explorer.exe") { Some("Microsoft.Windows.Explorer") } else { id };
        if let Some(i) = id.and_then(|id| self.apps.iter().position(|a| a.id.eq_ignore_ascii_case(id))) {
            return Some(i);
        }
        // Shortcuts to scripts start a shell such as PowerShell, so the app named like the program goes first.
        let stem = exe.rsplit('\\').next()?.strip_suffix(".exe")?;
        let starts = |a: &&App| a.program == exe;
        if let Some(best) =
            self.apps.iter().filter(starts).find(|a| a.lower.contains(stem)).or_else(|| self.apps.iter().find(starts))
        {
            return self.apps.iter().position(|a| std::ptr::eq(a, best));
        }
        // Programs that update themselves move to a new folder each time; their name stays.
        if let Some(i) = self.apps.iter().position(|a| a.lower == stem || a.lower.replace(' ', "") == stem) {
            return Some(i);
        }
        // What starts a game is often another program than the game, but the folder it lies in has its name.
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let folders: Vec<&str> = exe.split('\\').collect();
        let folders = &folders[..folders.len() - 1];
        if let Some(from) = folders.iter().position(|f| *f == "common" || f.contains("games")) {
            return folders[from + 1..]
                .iter()
                .map(|f| plain(f))
                .filter(|f| f.len() > 2)
                .find_map(|f| self.apps.iter().position(|a| plain(&a.lower) == f));
        }
        // steamwebhelper.exe somewhere below steam.exe, or blender.exe beside blender-launcher.exe.
        let kin = |a: &App| {
            let (folder, file) = a.program.rsplit_once('\\')?;
            let own = file.strip_suffix(".exe")?;
            (own.len() > 3
                && exe.strip_prefix(folder)?.starts_with('\\')
                && (stem.starts_with(own) || own.starts_with(stem)))
            .then_some(folder.len())
        };
        self.apps.iter().enumerate().filter_map(|(i, a)| Some((kin(a)?, i))).max().map(|m| m.1)
    }

    /// Launches fade by half every two weeks.
    fn habit(&self, id: &str) -> f64 {
        self.usage.get(id).map_or(0.0, |(score, day)| score * 0.5f64.powf((today() - day) / 14.0))
    }

    pub fn used(&mut self, id: &str) {
        let score = self.habit(id) + 1.0;
        self.usage.insert(id.into(), (score, today()));
        let text: String = self.usage.iter().map(|(id, (s, d))| format!("{s:.3}\t{d:.2}\t{id}\n")).collect();
        let _ = helper::keep("usage.tsv", text.as_bytes());
    }
}

/// More than any app can have: all of its name was typed.
const SURE: u32 = 3000;

/// The words that say what is wanted: "how do I turn on dark mode" asks for dark mode.
fn meant(q: &str) -> Vec<&str> {
    let filler = [
        "how", "to", "do", "i", "the", "a", "an", "my", "is", "of", "in", "on", "for", "change", "set", "turn", "make",
        "enable", "disable", "adjust", "manage", "open", "windows", "settings", "setting",
    ];
    let all: Vec<&str> = q.split_whitespace().collect();
    let some: Vec<&str> = all.iter().copied().filter(|w| !filler.contains(w)).collect();
    if some.is_empty() { all } else { some }
}

/// Windows' settings, in memory only while search is open.
#[derive(Default)]
pub struct Settings {
    /// Title, place, target and other words of each, as the helper wrote them.
    text: String,
    /// The same in lower case, for looking through. Lines start at the same places.
    low: Vec<u8>,
    lines: Vec<u32>,
}

impl Settings {
    pub fn load() -> Settings {
        Settings::read(std::fs::read_to_string(helper::cache().join("settings.tsv")).unwrap_or_default())
    }

    fn read(text: String) -> Settings {
        let low = text.bytes().map(|b| b.to_ascii_lowercase()).collect();
        let lines = std::iter::once(0)
            .chain(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1))
            .collect();
        Settings { text, low, lines }
    }

    /// Title, place and target of one setting.
    fn line(&self, n: usize) -> [&str; 3] {
        let mut p = self.text[self.lines[n] as usize..self.lines[n + 1] as usize].trim_end().split('\t');
        std::array::from_fn(|_| p.next().unwrap_or_default())
    }

    /// The settings that answer best, best first. `q` is in lower case.
    fn find(&self, q: &str) -> Vec<(u32, usize)> {
        // Two letters are in a thousand keywords; they can only be the start of a page's name.
        if q.len() < 3 {
            let starts = |n: usize| {
                self.low[self.lines[n] as usize..].starts_with(q.as_bytes()) && self.line(n)[1] == "Settings"
            };
            return (0..self.lines.len() - 1).filter(|n| starts(*n)).map(|n| (640, n)).take(16).collect();
        }
        let words = meant(q);
        // "taskbar settings" is the page called Taskbar.
        let core = words.join(" ");
        let Some(longest) = words.iter().max_by_key(|w| w.len()) else { return Vec::new() };
        let begins = |line: &[u8], w: &str| {
            let mut found = false;
            index::scan(line, w.as_bytes(), &mut |i| found |= i == 0 || !line[i - 1].is_ascii_alphanumeric());
            found
        };
        let (mut out, mut last) = (Vec::new(), usize::MAX);
        index::scan(&self.low, longest.as_bytes(), &mut |at| {
            let n = self.lines.partition_point(|l| *l as usize <= at) - 1;
            if n == last || n + 1 >= self.lines.len() {
                return;
            }
            last = n;
            let line = &self.low[self.lines[n] as usize..self.lines[n + 1] as usize - 1];
            let mut p = line.splitn(4, |b| *b == b'\t');
            let (title, place, target, more) = (
                p.next().unwrap_or_default(),
                p.next().unwrap_or_default(),
                p.next().unwrap_or_default(),
                p.next().unwrap_or_default(),
            );
            let page = place == b"settings";
            let name =
                std::str::from_utf8(title).map_or(0, |t| score(t, q).max(if page && t == core { 1000 } else { 0 }));
            let s = if name == 1000 {
                name
            } else if name > 400 {
                // Below an app that starts with the same letters.
                600 + (name - 400) / 10
            } else if words.iter().all(|w| begins(title, w)) {
                560
            } else if more.split(|b| *b == b';').any(|m| m == q.as_bytes()) {
                540
            } else if words.iter().all(|w| begins(title, w) || begins(more, w)) {
                // The more of the title was asked for, the better.
                420 + 60 * words.iter().filter(|w| begins(title, w)).count() as u32 / words.len() as u32
            } else {
                return;
            };
            // Whole pages first, and the Control Panel last.
            let place = if page {
                40
            } else if target.starts_with(b"::") {
                0
            } else {
                20
            };
            out.push((s + place - (title.len() / 8).min(15) as u32, n));
        });
        out.sort_unstable_by_key(|o| (std::cmp::Reverse(o.0), o.1));
        // More than anyone will look at.
        out.truncate(16);
        out
    }
}

/// How well `name` answers `query`, both lower case; 0 is no match. Above 400, some word of the name
/// starts with the query.
pub fn score(name: &str, query: &str) -> u32 {
    if name == query {
        return 1000;
    }
    if name.starts_with(query) {
        return 900 - (name.len().min(99)) as u32;
    }
    // Where the words of the name start. On the stack, as this runs hundreds of times for every letter typed.
    let (mut room, mut count, mut last) = ([0usize; 24], 0, ' ');
    for (i, c) in name.char_indices() {
        if c.is_alphanumeric() && !last.is_alphanumeric() && count < room.len() {
            room[count] = i;
            count += 1;
        }
        last = c;
    }
    let starts = &room[..count];
    if let Some(n) = starts.iter().position(|i| name[*i..].starts_with(query)) {
        return 700 - 10 * n.min(9) as u32;
    }
    // Every typed word starts some word: "vis code".
    let several = query.contains(' ');
    let begins = |p: &str| starts.iter().any(|i| name[*i..].starts_with(p));
    if several && query.split_whitespace().all(begins) {
        return 600;
    }
    // Initials: "vsc" for Visual Studio Code, and "vs code".
    let initials = |p: &str, from: usize| {
        p.chars()
            .zip(starts.get(from..).unwrap_or(&[]).iter().map(Some).chain(std::iter::repeat(None)))
            .all(|(c, i)| i.is_some_and(|i| name[*i..].starts_with(c)))
    };
    if several
        && query.split_whitespace().all(|p| begins(p) || (p.len() > 1 && (0..starts.len()).any(|n| initials(p, n))))
    {
        return 590;
    }
    // The same without the space: "vscode".
    if query.is_ascii()
        && query.len() > 4
        && (2..query.len() - 1)
            .any(|n| initials(&query[..n], 0) && starts.iter().skip(n).any(|i| name[*i..].starts_with(&query[n..])))
    {
        return 580;
    }
    if query.len() > 1 && initials(query, 0) {
        return 500;
    }
    if query.len() > 2 && name.contains(query) {
        return 300;
    }
    if query.len() > 3 && near(name, starts, query) {
        // "setings" is all of Settings, and only a part of "Reset settings".
        return if name.len().abs_diff(query.len()) < 2 { 480 } else { 200 };
    }
    0
}

/// One wrong, missing, extra or swapped letter against the start of a word.
fn near(name: &str, starts: &[usize], query: &str) -> bool {
    // The first letter has to be right, which rules out nearly everything at once.
    let first = query.chars().next().unwrap_or(' ');
    if !starts.iter().any(|i| name[*i..].starts_with(first)) {
        return false;
    }
    let q: Vec<char> = query.chars().collect();
    // Of a short word too little is left to go by the beginning alone: "todo" is not "Tool".
    let short = q.len() < 6;
    starts.iter().any(|i| {
        let word: Vec<char> = name[*i..].chars().take(q.len() + 1).collect();
        let same = q.iter().zip(&word).take_while(|(a, b)| a == b).count();
        // A digit is never typed for a letter.
        if same == 0 || q.get(same).is_some_and(char::is_ascii_digit) {
            return false;
        }
        let swapped =
            same + 1 < q.len() && same + 1 < word.len() && q[same] == word[same + 1] && q[same + 1] == word[same];
        if short && !swapped {
            let whole: Vec<char> = name[*i..].chars().take_while(|c| c.is_alphanumeric()).take(q.len() + 2).collect();
            let rest = |v: &[char], n: usize| v.get(n..).unwrap_or(&[]).to_vec();
            let (a, b) = (rest(&q, same + 1), rest(&whole, same + 1));
            return a == b || a == rest(&whole, same) || rest(&q, same) == b;
        }
        let tail = |a: usize, b: usize| {
            q.get(a..).unwrap_or(&[]).iter().zip(word.get(b..).unwrap_or(&[])).all(|(a, b)| a == b)
                && word.len() + a >= q.len() + b
        };
        tail(same + 1, same + 1) || tail(same + 1, same) || tail(same, same + 1) || swapped && tail(same + 2, same + 2)
    })
}

pub enum Face {
    App(usize),
    Glyph(String),
    /// Something small by its name in `art`.
    Picture(String),
}

pub enum Act {
    App(usize),
    Open(String),
    Web(String),
    Command(usize),
    /// A command that takes what was typed.
    Say(usize, String),
    /// A command for one game: both by their place in their list.
    Play(usize, usize),
    /// A shortcut, by its place in keys.lua.
    Key(usize),
    Volume(f64),
    /// A timer: in how many seconds, and what for.
    Timer(u64, String),
    /// One that runs already, to end it.
    NoTimer(u64, String),
    /// An app that runs, to be ended, by its place in the list. The word that was typed says how.
    Quit(usize, &'static str),
    Output(crate::audio::Output),
    Copy(String),
    /// A window that is open.
    Window(crate::tile::Key),
    /// Something that was copied before, by its number.
    Clip(u64),
}

pub struct Row {
    pub title: String,
    pub detail: String,
    pub section: &'static str,
    pub face: Face,
    pub act: Act,
}

/// A chord by the names on the keys: `Alt + Shift + Left`.
fn spelled(chord: &str) -> String {
    let word = |w: &str| {
        let w = match (w.trim(), keys::alt_is_super()) {
            ("super", true) => "alt",
            ("super", false) | ("alt", true) => "win",
            (w, _) => w,
        };
        let mut c = w.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect::<String>())
    };
    chord.split('+').map(word).collect::<Vec<_>>().join(" + ")
}

pub fn rows(typed: &str, catalog: &Catalog, commands: &[Command], shortcuts: &[Shortcut]) -> Vec<Row> {
    let q = typed.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let shortcut = |(i, s): (usize, &Shortcut)| Row {
        title: s.title.clone(),
        detail: spelled(&s.chord),
        section: "Shortcuts",
        face: Face::Glyph("keyboard".into()),
        act: Act::Key(i),
    };
    // "?" lists the shortcuts, narrowed by whatever follows.
    if let Some(q) = q.strip_prefix('?') {
        let hit =
            |s: &Shortcut| q.split_whitespace().all(|w| s.title.to_lowercase().contains(w) || s.chord.contains(w));
        // What several shortcuts do is one line.
        let mut rows: Vec<Row> = Vec::new();
        for r in shortcuts.iter().enumerate().filter(|(_, s)| hit(s)).map(shortcut) {
            match rows.iter_mut().find(|o| o.title == r.title) {
                Some(o) if o.detail.len() < 40 => o.detail = format!("{},  {}", o.detail, r.detail),
                Some(_) => {}
                None => rows.push(r),
            }
        }
        return rows;
    }
    let say = |typed: &str| -> Vec<Row> {
        commands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.takes)
            .map(|(i, c)| Row {
                title: format!("{}: {typed}", c.title),
                detail: String::new(),
                section: "Agents",
                face: Face::Glyph(c.icon.clone()),
                act: Act::Say(i, typed.into()),
            })
            .collect()
    };
    // ">" speaks to an agent and to nothing else.
    if typed.trim().starts_with('>') {
        let words = typed.trim()[1..].trim();
        return if words.is_empty() {
            commands
                .iter()
                .filter(|c| c.takes)
                .map(|c| Row {
                    title: c.title.clone(),
                    detail: "Type what it should do".into(),
                    section: "Agents",
                    face: Face::Glyph(c.icon.clone()),
                    act: Act::Say(usize::MAX, String::new()),
                })
                .collect()
        } else {
            say(words)
        };
    }
    let mut out = Vec::new();
    let level = q.trim_start_matches("set ").trim_start_matches("change ").trim_start_matches("the ");
    let level = level
        .strip_prefix("volume ")
        .or(level.strip_prefix("vol "))
        .map(|v| v.trim_start_matches("to ").trim_start_matches("at "))
        .and_then(|v| v.trim_end_matches('%').parse::<u32>().ok())
        .filter(|v| *v <= 100);
    if let Some(v) = level {
        out.push(Row {
            title: format!("Set volume to {v}%"),
            detail: String::new(),
            section: "Actions",
            face: Face::Glyph("volume-2".into()),
            act: Act::Volume(v as f64),
        });
    }
    if let Some(v) = crate::calc::solve(&q) {
        out.push(Row {
            title: v.clone(),
            detail: "Copy".into(),
            section: "Calculator",
            face: Face::Glyph("equal".into()),
            act: Act::Copy(v),
        });
    }
    if let Some((n, what)) = crate::when::timer(&q) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        out.push(Row {
            title: if what.starts_with("Timer") { what.clone() } else { format!("Remind me: {what}") },
            detail: format!("At {}", crate::timers::at(now + n)),
            section: "Actions",
            face: Face::Glyph("timer".into()),
            act: Act::Timer(n, what),
        });
    }
    let ends = |q: &str| {
        ["stop ", "cancel ", "delete ", "end ", "clear ", "remove "]
            .iter()
            .find_map(|v| q.strip_prefix(v))
            .map(|r| r.trim_start_matches("all ").trim_start_matches("the ").trim_start_matches("my ").to_string())
    };
    let (which, least) = match ends(&q) {
        Some(r) => (r, 1),
        None => (q.trim_start_matches("my ").to_string(), 4),
    };
    if which.len() >= least && ["timers", "reminders", "alarms"].iter().any(|w| w.starts_with(&which)) {
        out.extend(crate::timers::list().into_iter().map(|(due, what)| Row {
            title: format!("Stop: {what}"),
            detail: format!("Due at {}", crate::timers::at(due)),
            section: "Actions",
            face: Face::Glyph("timer-off".into()),
            act: Act::NoTimer(due, what),
        }));
    }
    if let Some(v) = crate::when::tell(&q) {
        out.push(Row {
            title: v.clone(),
            detail: "Copy".into(),
            section: "Calculator",
            face: Face::Glyph("clock".into()),
            act: Act::Copy(v),
        });
    }
    // Also by the program's own name, such as winword, and what is used often moves ahead of its equals.
    // The words from commands.lua are chosen by hand, so they go ahead of an app that is really called so.
    // The first of them is another name of the app; the beginning of the others counts from their half.
    let other = |a: &App, q: &str| {
        if q.len() < 2 {
            0
        } else if q.contains(' ') {
            // "windows terminal"
            let all = |c: &&Command| {
                c.app && c.title == a.name && c.words.split_whitespace().any(|x| x.replace('_', " ") == q)
            };
            commands.iter().find(all).map_or(0, |_| 1001)
        } else {
            commands
                .iter()
                .filter(|c| c.app && c.title == a.name)
                .flat_map(|c| c.words[c.title.len()..].split_whitespace().enumerate())
                .filter(|(n, w)| *n == 0 || q.len() > 2 && q.len() * 2 > w.len())
                .map(|(_, w)| score(w, q))
                .filter(|s| *s >= 720 || *s == 480)
                .max()
                .map_or(0, |s| s + 1)
        }
    };
    // "open steam", "start factorio"
    let bare = ["open ", "start ", "launch ", "run ", "play "]
        .iter()
        .find_map(|v| q.strip_prefix(v))
        .map(str::trim)
        .filter(|r| r.len() > 1);
    let rate = |a: &App| {
        score(&a.lower, &q)
            .max(bare.map_or(0, |b| Some(score(&a.lower, b)).filter(|s| *s >= 720).unwrap_or(0)))
            .max(other(a, &q))
            .max(bare.map_or(0, |b| other(a, b)))
            .max(if q.len() > 1 && a.stem == q {
                860
            } else if q.len() > 2 && a.stem.starts_with(&q) {
                560
            } else {
                0
            })
    };
    let rank = |s: u32, a: &App| {
        s as f64
            + if s >= 1000 {
                s as f64
            } else {
                (catalog.habit(&a.id) * 60.0).min(190.0) + if catalog.pins.contains(&a.id) { 40.0 } else { 0.0 }
            }
    };
    let mut apps: Vec<(u32, f64, usize)> = catalog
        .apps
        .iter()
        .enumerate()
        .map(|(i, a)| (rate(a), i, a))
        .filter(|a| a.0 > 0)
        .map(|(s, i, a)| (s, rank(s, a), i))
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    let words = meant(&q);
    let as_folder = Some(crate::index::ask(&q)).filter(|a| a.folder).map(|a| a.name);
    // Commands for games: by the game's name, or by what they do and the game's name.
    let mut play: Vec<(u32, usize, usize)> = Vec::new();
    for (i, c) in commands.iter().enumerate().filter(|(_, c)| c.games && q.len() > 2) {
        for (n, a) in catalog.apps.iter().enumerate().filter(|(_, a)| a.game()) {
            let title = format!("{} {}", c.title.to_lowercase(), a.lower);
            // What was typed is no game's name as long as it only begins that of the command.
            let s = if q.len() > c.title.len() { score(&title, &q) } else { 0 };
            let s = s.max(
                if words
                    .iter()
                    .all(|w| c.words.split_whitespace().chain(a.lower.split_whitespace()).any(|x| x.starts_with(w)))
                {
                    600
                } else {
                    0
                },
            );
            if s >= 600 {
                play.push((s, i, n));
            }
        }
    }
    play.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut found: Vec<(u32, usize)> = commands
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.games && !c.takes && !c.app)
        .map(|(i, c)| {
            let title = c.title.to_lowercase();
            // A bare number is the beginning of a sum.
            if c.sure && !q.contains(char::is_alphabetic) {
                return (0, i);
            }
            if c.whole {
                let q = bare.unwrap_or(&q);
                // "drive" is a word of a title, not the name of the place.
                let own = c
                    .words
                    .strip_prefix(&title)
                    .unwrap_or_default()
                    .split_whitespace()
                    .any(|w| w.replace('_', " ") == q);
                return (
                    if title == q || own {
                        SURE
                    } else if q.len() > 3 && title.starts_with(q) {
                        420
                    } else {
                        0
                    },
                    i,
                );
            }
            // "downloads folder"
            if c.detail == "Folders"
                && as_folder
                    .as_deref()
                    .is_some_and(|f| title.starts_with(f) || c.words.split_whitespace().any(|w| w == f))
            {
                return (1100, i);
            }
            // "shutdown" and "wifi" are written in several ways, and "lock pc" is just "lock".
            let close = |t: &str| t.replace([' ', '-'], "");
            let mine = [" my pc", " the pc", " pc", " computer"].iter().find_map(|w| q.strip_suffix(w)).unwrap_or(&q);
            let whole = q.len() > 2
                && (close(&title) == close(&q)
                    || close(&title) == close(mine)
                    || words.len() > 1 && meant(&title) == words);
            let s = if whole {
                1000
            } else {
                score(&title, &q).max(if q.len() > 6 && title.contains(' ') && score(&close(&title), &q) == 480 {
                    655
                } else {
                    0
                })
            };
            (
                if s == 1000 {
                    // Ahead of a page of Windows' settings that has the same name.
                    1100
                } else if title.starts_with(&q) {
                    // Equals stay in the order of the file, so that a harmless one can come first. A whole word goes
                    // ahead of a page of Windows' settings by just that name.
                    if title[q.len()..].starts_with([' ', ':']) { 1060 } else { 890 }
                } else if s < 720 && c.words.split_whitespace().any(|w| w == q) {
                    // Chosen by hand for just this word. What cannot be taken back is only offered, never first.
                    if c.sure {
                        401
                    } else if q.len() > 2 {
                        889
                    } else {
                        s.max(655)
                    }
                } else if s >= 655 {
                    s
                } else if words
                    .iter()
                    .all(|w| c.words.split_whitespace().chain(title.split_whitespace()).any(|x| x.starts_with(w)))
                {
                    // Chosen by hand, so surer than the words Windows lists.
                    655
                } else {
                    s
                },
                i,
            )
        })
        .filter(|c| c.0 > 0)
        .collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.0));
    // What cannot be taken back comes first only when half of its name was typed.
    while let Some(f) = found
        .first_mut()
        .filter(|(s, i)| *s > 401 && commands[*i].sure && *s < 1100 && q.len() * 2 + 1 < commands[*i].title.len())
    {
        f.0 = 401;
        found.sort_by_key(|c| std::cmp::Reverse(c.0));
    }
    let mut set = if q.len() > 1 { catalog.settings.find(&q) } else { Vec::new() };
    // A command of ours stands for the page of the same name.
    // Several that begin with what was typed belong together: all of them are of interest.
    let family = found.iter().take_while(|f| matches!(f.0, 890 | 1060)).count();
    // Only one that is shown, though.
    let ours: Vec<String> = found
        .iter()
        .take(family.clamp(3, 8))
        .map(|f| &commands[f.1])
        .filter(|c| c.detail == "Settings")
        .map(|c| c.title.to_lowercase())
        .collect();
    set.retain(|(_, n)| {
        let [title, place, _] = catalog.settings.line(*n);
        let title = title.to_lowercase();
        !ours.iter().any(|o| {
            *o == title
                || (place == "Settings"
                    && title
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == o.split(' ').next().unwrap_or_default()))
        })
    });
    // Someone who typed the whole name of an app wants the app.
    if apps.first().is_some_and(|a| a.0 >= 1000) {
        set.retain(|s| s.0 >= 600);
    }
    // Loose matches only fill in when nothing starts with what was typed.
    if apps.iter().any(|a| a.0 > 400) || found.iter().any(|c| c.0 > 400) || !set.is_empty() {
        apps.retain(|a| a.0 > 400);
        found.retain(|c| c.0 > 400);
    }
    let app_rows = apps.iter().take(if set.is_empty() && found.is_empty() { 6 } else { 4 }).map(|(_, _, i)| Row {
        title: catalog.apps[*i].name.clone(),
        detail: String::new(),
        section: "Applications",
        face: Face::App(*i),
        act: Act::App(*i),
    });
    // One that asks twice comes last, but it is always there when its name begins so.
    let named = |i: usize| q.len() > 2 && commands[i].sure && commands[i].title.to_lowercase().starts_with(&q);
    let mut command_rows: Vec<(u32, Row)> = found
        .iter()
        .enumerate()
        .filter(|(n, f)| *n < family.clamp(3, 8) || named(f.1))
        .take(8)
        .map(|(_, f)| f)
        .map(|(s, i)| {
            let c = &commands[*i];
            (
                *s,
                Row {
                    title: c.title.clone(),
                    detail: String::new(),
                    section: match c.detail.as_str() {
                        "Settings" => "Settings",
                        "Folders" => "Folders",
                        _ => "Actions",
                    },
                    face: Face::Glyph(c.icon.clone()),
                    act: Act::Command(*i),
                },
            )
        })
        .collect();
    let many = if q.split_whitespace().count() > 1 || apps.is_empty() { 5 } else { 2 };
    command_rows.extend(play.iter().take(many).map(|(s, i, n)| {
        let title = format!("{} {}", commands[*i].title, catalog.apps[*n].name);
        // Whoever types only the game's name most likely wants to play it here.
        (
            *s,
            Row {
                title,
                detail: String::new(),
                section: "Actions",
                face: Face::Glyph(commands[*i].icon.clone()),
                act: Act::Play(*i, *n),
            },
        )
    }));
    // What is an app already need not be an action too.
    command_rows.retain(|(_, r)| !apps.iter().take(4).any(|a| catalog.apps[a.2].name == r.title));
    let few = if apps.is_empty() { 6 } else { 4 };
    command_rows.extend(set.iter().take(few).map(|(s, n)| {
        let [title, place, target] = catalog.settings.line(*n);
        (
            *s,
            Row {
                title: title.into(),
                detail: if place == "Settings" { String::new() } else { place.into() },
                section: "Settings",
                face: Face::Glyph("settings".into()),
                act: Act::Open(target.into()),
            },
        )
    }));
    command_rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    command_rows.truncate(few.max(family.min(8)));
    // One heading each: actions stay together, below or above the settings.
    let top = command_rows.first().map_or("", |r| r.1.section);
    command_rows.sort_by_key(|r| r.1.section != top);
    // A shortcut also turns up by its name, so that it can be learned.
    let key_rows: Vec<Row> = shortcuts
        .iter()
        .enumerate()
        .filter(|(_, s)| q.len() > 2 && score(&s.title.to_lowercase(), &q) > 400)
        .map(shortcut)
        .take(2)
        .collect();
    let best = |l: Option<u32>| l.unwrap_or(0);
    if best(command_rows.iter().map(|c| c.0).max()) > best(apps.first().map(|a| a.1 as u32)) {
        out.extend(command_rows.into_iter().map(|r| r.1));
        out.extend(app_rows);
    } else {
        out.extend(app_rows);
        out.extend(command_rows.into_iter().map(|r| r.1));
    }
    // What sound can come out of: by its name, its kind, or because the output is to be another one.
    let (sound, meant_so) = output_rows(&q);
    let meant_so = meant_so.unwrap_or(!found.iter().any(|c| c.0 >= 655) && !set.iter().any(|s| s.0 >= 655));
    let at = if meant_so && !apps.iter().any(|a| a.0 > 700) { 0 } else { out.len() };
    out.splice(at..at, sound);
    out.extend(key_rows);
    let there = along(typed.trim());
    if !there.is_empty() {
        out.splice(0..0, there);
    } else if let Some(row) = direct(typed.trim(), !apps.iter().any(|a| a.0 > 800)) {
        // An address is meant as one; a program by that name may already be among the apps.
        if matches!(row.section, "Web" | "Files" | "Settings") {
            out.insert(0, row);
        } else {
            out.push(row);
        }
    }
    // A sentence is for an agent.
    if q.split_whitespace().count() > 2
        && level.is_none()
        && address(&q).is_none()
        && !out.iter().any(|r| r.section == "Calculator")
    {
        let clear = meant_so
            || apps.iter().any(|a| a.0 >= 600 || a.0 == 480)
            || out.iter().any(|r| r.section == "Actions")
            || found.iter().any(|f| f.0 >= 600)
            || set.iter().any(|s| s.0 >= 545);
        let rows = say(typed.trim());
        if clear || out.is_empty() {
            out.extend(rows)
        } else {
            out.splice(0..0, rows);
        }
    }
    if (out.is_empty() || out.iter().all(|r| r.section == "Agents")) && q.len() > 1 {
        out.push(Row {
            title: format!("Search the web for \u{201c}{}\u{201d}", typed.trim()),
            detail: String::new(),
            section: "Web",
            face: Face::Glyph("globe".into()),
            act: Act::Web(format!("https://www.google.com/search?q={}", escape(typed.trim()))),
        });
    }
    out
}

/// Adds the files that were found, below what is here already.
pub fn with_files(rows: &mut Vec<Row>, typed: &str, hits: Vec<(bool, String)>) {
    // The web comes after them, unless they only happen to contain the words.
    let sure = hits.first().is_some_and(|(folder, path)| asked_for(&crate::index::ask(typed).name, *folder, path));
    let web = rows.pop_if(|r| sure && matches!(r.act, Act::Web(_)) && r.title.starts_with("Search"));
    // So does an agent.
    let ask = if sure && matches!(rows.first(), Some(Row { act: Act::Say(..), .. })) {
        rows.iter().take_while(|r| matches!(r.act, Act::Say(..))).count()
    } else {
        0
    };
    let ask: Vec<Row> = rows.drain(..ask).collect();
    let a = crate::index::ask(typed);
    let typed = &a.name[..];
    // What the user has called exactly that comes before an app that only sounds like it somewhere in its name.
    let own = |p: &str| {
        let p = p.to_lowercase();
        p.contains(r":\users\") && !p.contains(r"\appdata\")
    };
    let q = typed.trim().to_lowercase();
    let loose = rows.first().is_some_and(|r| {
        matches!(r.act, Act::App(_) | Act::Open(_))
            && (1..500).contains(&score(&r.title.to_lowercase(), &q))
            && r.title.to_lowercase().chars().next() != q.chars().next()
    });
    let named = if loose && q.len() > 2 {
        hits.iter().take_while(|(_, p)| crate::index::called(p, &q) && own(p)).take(3).count()
    } else {
        0
    };
    let mut hits = hits;
    let front: Vec<Row> = hits.drain(..named).map(|(d, p)| file_row(d, p)).collect();
    rows.splice(0..0, front);
    let room = 9usize.saturating_sub(rows.len()).clamp(2, 6);
    let listed = |p: &str| rows.iter().any(|r| matches!(&r.act, Act::Open(o) if o.eq_ignore_ascii_case(p)));
    let more: Vec<Row> = hits.into_iter().filter(|(_, p)| !listed(p)).take(room).map(|(d, p)| file_row(d, p)).collect();
    rows.extend(more);
    rows.extend(ask);
    rows.extend(web);
}

/// Whether a file is what was asked for, and does not only happen to contain the words. "cargo toml" means Cargo.toml.
pub fn asked_for(typed: &str, folder: bool, path: &str) -> bool {
    let loose = |s: &str| s.to_lowercase().replace(['.', '_', '-'], " ");
    let mut parts = path.rsplit('\\');
    let (q, name) = (loose(typed.trim()), loose(parts.next().unwrap_or_default()));
    // Some of the words may name the folder it is in.
    let around = format!("{name} {}", loose(parts.next().unwrap_or_default()));
    let known = !matches!(file_row(folder, path.into()).face, Face::Glyph(g) if g == "file");
    name.contains(&q)
        || known && q.split_whitespace().all(|w| around.contains(w)) && q.split_whitespace().any(|w| name.contains(w))
}

/// Text as it is written in an address.
fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The web address that was typed, if it is one.
fn address(q: &str) -> Option<String> {
    if q.contains(char::is_whitespace) {
        return None;
    }
    if q.starts_with("https://") || q.starts_with("http://") {
        return Some(q.into());
    }
    let host = q.split(['/', '?', ':']).next()?;
    let numbers = host.split('.').count() == 4 && host.split('.').all(|n| n.parse::<u8>().is_ok());
    if host == "localhost" || numbers {
        return Some(format!("http://{q}"));
    }
    let (name, end) = host.rsplit_once('.')?;
    // Without those that are files as well, as "sh" and "so" are.
    let known = [
        "com", "org", "net", "io", "dev", "gg", "uk", "co", "app", "ai", "me", "tv", "edu", "gov", "de", "fr", "nl",
        "eu", "us", "ca", "info", "xyz", "be", "au", "nz", "jp", "ch", "at", "se", "no", "fi", "dk", "es", "it", "ie",
        "fm", "to", "gle", "tech", "online", "site", "store", "cloud", "page", "blog", "wiki", "news", "games", "live",
        "link", "social", "land", "lol",
    ];
    (!name.is_empty() && known.contains(&end) && host.chars().all(|c| c.is_alphanumeric() || c == '.' || c == '-'))
        .then(|| format!("https://{q}"))
}

/// What a path may go on with, while it is typed: "c:\users\me\desk". Behind a backslash that is all that is in the folder.
fn along(typed: &str) -> Vec<Row> {
    let Some(full) = spelled_out(typed) else { return Vec::new() };
    let Some((dir, part)) = full.rsplit_once('\\') else { return Vec::new() };
    let (dir, part) = (format!("{dir}\\"), part.to_lowercase());
    // As its name is written, however it was typed.
    let real = std::fs::canonicalize(&dir)
        .ok()
        .and_then(|p| Some(p.to_str()?.strip_prefix(r"\\?\")?.trim_end_matches('\\').to_string() + "\\"));
    let dir = real.filter(|r| r.eq_ignore_ascii_case(&dir)).unwrap_or(dir);
    // A folder on another PC may take a minute to answer.
    let Ok(list) = std::fs::read_dir(&dir) else { return Vec::new() };
    let hidden = |e: &std::fs::DirEntry| {
        std::os::windows::fs::MetadataExt::file_attributes(&match e.metadata() {
            Ok(m) => m,
            _ => return true,
        }) & 6
            != 0
    };
    let mut hits: Vec<(bool, bool, String, String)> = list
        .flatten()
        .take(5000)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let low = name.to_lowercase();
            let begins = low.starts_with(&part);
            if !(begins || part.len() > 1 && low.contains(&part)) || part.is_empty() && hidden(&e) {
                return None;
            }
            let folder = e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink() && e.path().is_dir());
            Some((!begins, !folder, low, name))
        })
        .collect();
    hits.sort();
    // One that is named in full comes first, then what else begins so.
    let mut rows: Vec<Row> =
        hits.into_iter().take(8).map(|(_, file, _, name)| file_row(!file, format!("{dir}{name}"))).collect();
    if part.is_empty() {
        rows.insert(0, file_row(true, if dir.len() > 3 { dir.trim_end_matches('\\').to_string() } else { dir }));
    }
    rows
}

/// Whether a path is being typed, so that nothing else is meant.
pub fn is_path(typed: &str) -> bool {
    spelled_out(typed.trim()).is_some()
}

/// A path on a drive of this PC, with what stands for a folder written out: %appdata%, ~, or slashes.
fn spelled_out(typed: &str) -> Option<String> {
    let bare = crate::index::without_line(typed);
    let full = match (bare.strip_prefix('%').and_then(|r| r.split_once('%')), bare.strip_prefix('~')) {
        (Some((name, rest)), _) => std::env::var(name).ok()? + rest,
        (_, Some(rest)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            std::env::var("USERPROFILE").ok()? + rest
        }
        _ => bare.into(),
    }
    .replace('/', "\\");
    let drive = full.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && full.get(1..2) == Some(":");
    let full = if full.len() == 2 { full + "\\" } else { full };
    (drive && full.get(1..3) == Some(":\\")).then_some(full)
}

/// What was typed as something to open as it stands: an address, a folder, or a program of Windows.
/// `programs` says whether it may be a program.
fn direct(typed: &str, programs: bool) -> Option<Row> {
    let q = typed;
    if let Some(a) = address(q) {
        return Some(Row {
            title: format!("Open {q}"),
            detail: String::new(),
            section: "Web",
            face: Face::Glyph("globe".into()),
            act: Act::Web(a),
        });
    }
    // What one would type into Windows' own Run. A folder on another PC is not looked for: that may take a minute.
    let low = q.to_lowercase();
    let page = low.starts_with("ms-settings:");
    if page || low.len() > 6 && low.starts_with("shell:") || q.len() > 3 && q.starts_with(r"\\") {
        return Some(Row {
            title: format!("Open {q}"),
            detail: String::new(),
            section: if page { "Settings" } else { "Files" },
            face: Face::Glyph(if page { "settings" } else { "folder" }.into()),
            act: Act::Open(q.into()),
        });
    }
    // %appdata%\something
    if let Some(full) = spelled_out(q) {
        // While it is still being typed, or when the end is wrong, the folder above it.
        let there = std::path::Path::new(&full).ancestors().find(|p| p.exists())?;
        let path = there.to_string_lossy();
        let path = if path.len() > 3 { path.trim_end_matches('\\').to_string() } else { path.into_owned() };
        return Some(file_row(there.is_dir(), path));
    }
    if !programs || q.len() < 3 || !q.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
        return None;
    }
    let dir = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32");
    let file = ["", ".exe", ".msc", ".cpl"]
        .iter()
        .map(|e| dir.join(format!("{q}{e}")))
        .find(|p| p.extension().is_some_and(|e| ["exe", "msc", "cpl"].iter().any(|k| e == *k)) && p.exists())?;
    Some(Row {
        title: format!("Run {}", file.file_name()?.to_string_lossy()),
        detail: String::new(),
        section: "Actions",
        face: Face::Glyph("terminal".into()),
        act: Act::Open(file.to_string_lossy().into_owned()),
    })
}

/// The outputs that answer to it, the one in use last, and whether they are what is meant. Nothing when only a name says so.
fn output_rows(q: &str) -> (Vec<Row>, Option<bool>) {
    let small = ["switch", "to", "use", "play", "through", "change", "on", "the", "my", "set"];
    let words: Vec<&str> = q.split_whitespace().filter(|w| !small.contains(w)).collect();
    if q.len() < 4 || words.is_empty() || words.iter().any(|w| w.len() < 3) {
        return (Vec::new(), Some(false));
    }
    let all = ["output", "outputs", "sound", "audio", "device"];
    let mut hits: Vec<crate::audio::Output> = crate::audio::known()
        .into_iter()
        .filter(|o| {
            let full = o.full.to_lowercase();
            let kind = if full.starts_with("head") { "headset headphones earphones" } else { "speakers" };
            words.iter().all(|w| {
                all.iter()
                    .copied()
                    .chain(kind.split(' '))
                    .chain(full.split(|c: char| !c.is_alphanumeric()))
                    .any(|x| x.starts_with(w) || w.len() > 6 && score(x, w) == 480)
            })
        })
        .collect();
    hits.sort_by_key(|o| o.active);
    // "stream" may begin a name, but it is not what is asked for.
    let kind = words.iter().any(|w| {
        ["output", "outputs", "headset", "headphone", "headphones", "earphones", "speaker", "speakers"]
            .iter()
            .any(|k| k == w || w.len() > 6 && score(k, w) == 480)
    });
    let name = words
        .iter()
        .any(|w| hits.iter().any(|o| o.full.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|x| x == *w)));
    let meant = if hits.is_empty() || !kind && !name {
        Some(false)
    } else if kind {
        Some(true)
    } else {
        None
    };
    let row = |o: crate::audio::Output| Row {
        title: o.name.clone(),
        detail: if o.active { "In use".into() } else { String::new() },
        section: "Sound output",
        face: Face::Glyph(if o.full.to_lowercase().starts_with("head") { "headphones" } else { "speaker" }.into()),
        act: Act::Output(o),
    };
    (hits.into_iter().take(5).map(row).collect(), meant)
}

/// Open windows whose title answers to what was typed. Each comes as itself, title, where it is and its app; the one
/// used last comes first.
pub fn window_rows(typed: &str, windows: &[(crate::tile::Key, String, String, Option<usize>)]) -> Vec<Row> {
    let q = typed.trim().to_lowercase();
    if q.chars().count() < 2 {
        return Vec::new();
    }
    let rate = |title: &str| {
        let t = title.to_lowercase();
        let all = || q.split_whitespace().all(|w| t.split(|c: char| !c.is_alphanumeric()).any(|x| x.starts_with(w)));
        if t.starts_with(&q) { 2 } else { all() as u32 }
    };
    let mut hits: Vec<_> = windows.iter().map(|w| (rate(&w.1), w)).filter(|h| h.0 > 0).collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter()
        .take(8)
        .map(|(_, (k, title, place, app))| Row {
            title: title.clone(),
            detail: place.clone(),
            section: "Windows",
            face: app.map_or(Face::Glyph("app-window".into()), Face::App),
            act: Act::Window(*k),
        })
        .collect()
}

/// Puts open windows among the other rows: first, unless what comes first begins with the very words typed.
/// `ahead` is for one who has just looked at all windows: then they come before anything else.
pub fn with_windows(rows: &mut Vec<Row>, windows: Vec<Row>, typed: &str, ahead: bool) {
    let q = typed.trim().to_lowercase();
    let sure = |r: &Row| {
        matches!(r.section, "Calculator" | "Web" | "Files") && !matches!(r.act, Act::Web(_))
            || matches!(r.act, Act::Volume(_) | Act::Output(_))
            || r.title.to_lowercase().starts_with(&q)
    };
    let at = match rows.first().filter(|r| sure(r) && !ahead) {
        Some(f) => rows.iter().take_while(|r| r.section == f.section).count(),
        None => 0,
    };
    rows.splice(at..at, windows);
}

/// What was copied, the latest first, narrowed by what is typed.
pub fn clip_rows(typed: &str) -> Vec<Row> {
    use crate::clips::What;
    let words: Vec<String> = typed.to_lowercase().split_whitespace().map(String::from).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let row = |c: crate::clips::Clip| {
        let m = ((now - c.at) / 60.0) as i64;
        let age = if m < 1 {
            "now".into()
        } else if m < 60 {
            format!("{m} min")
        } else {
            format!("{} h", m / 60)
        };
        let (title, detail, face, all) = match &c.what {
            What::Text(t) => {
                // The line with what was typed tells it from others.
                let hit = |l: &&str| {
                    let l = l.to_lowercase();
                    words.iter().any(|w| l.contains(w))
                };
                let line = t
                    .lines()
                    .map(str::trim)
                    .find(hit)
                    .or_else(|| t.lines().map(str::trim).find(|l| !l.is_empty()))
                    .unwrap_or_default()
                    .chars()
                    .take(160)
                    .collect::<String>()
                    .replace('\t', "  ");
                let lines = t.trim().lines().count();
                let glyph = if address(t.trim()).is_some() { "link" } else { "file-text" };
                (
                    line,
                    if lines > 1 { format!("{lines} lines, {age}") } else { age },
                    Face::Glyph(glyph.into()),
                    t.to_lowercase(),
                )
            }
            What::Picture(w, h) => (
                "Picture".to_string(),
                format!("{w} \u{d7} {h}, {age}"),
                Face::Picture(format!("clip:{}", c.id)),
                "picture image screenshot".into(),
            ),
            What::Files(f) => {
                let name = f.first().and_then(|f| f.rsplit('\\').next()).unwrap_or_default().to_string();
                (
                    if f.len() > 1 { format!("{name} and {} more", f.len() - 1) } else { name },
                    age,
                    Face::Glyph("copy".into()),
                    f.join(" ").to_lowercase(),
                )
            }
        };
        words.iter().all(|w| all.contains(w)).then_some(Row {
            title,
            detail,
            section: "Clipboard",
            face,
            act: Act::Clip(c.id),
        })
    };
    crate::clips::list().into_iter().filter_map(row).collect()
}

pub fn file_row(folder: bool, path: String) -> Row {
    let (parent, name) = path.rsplit_once('\\').unwrap_or(("", &path));
    // A drive has no name of its own.
    let (parent, name) = if name.is_empty() { ("Drive", path.trim_end_matches('\\')) } else { (parent, name) };
    let kind = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let glyph = match kind.as_str() {
        _ if folder => "folder",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" => "image",
        "mp4" | "mkv" | "mov" | "avi" | "webm" => "film",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "audio-lines",
        "zip" | "7z" | "rar" | "gz" | "tar" => "archive",
        "pdf" | "doc" | "docx" | "txt" | "md" => "file-text",
        "exe" | "msi" | "lnk" => "app-window",
        _ => "file",
    };
    Row {
        title: name.into(),
        detail: parent.into(),
        section: "Files",
        face: Face::Glyph(glyph.into()),
        act: Act::Open(path),
    }
}

enum Job {
    /// Search opened, or the index was made anew while it was open.
    Open,
    /// Turn, words, whether something else has answered, and when.
    Ask(u64, String, bool, Instant),
    Close,
    /// Look whether apps or the index need work.
    Look,
}

static INDEXING: AtomicBool = AtomicBool::new(false);
static LOOKING: AtomicBool = AtomicBool::new(false);

/// Looks for files on a thread of its own. Only the newest question is answered.
pub struct Files {
    tell: Option<Sender<Job>>,
    /// Whether this shell looks after the index and the app list.
    keeper: bool,
}

impl Files {
    pub fn new(keeper: bool) -> Files {
        Files { tell: None, keeper }
    }

    fn send(&mut self, mut job: Job) {
        // A thread that came to grief over a file is replaced by a new one.
        for _ in 0..2 {
            let keeper = self.keeper;
            let tx = self.tell.get_or_insert_with(|| {
                let (tx, rx) = channel::<Job>();
                let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || work(rx, keeper));
                tx
            });
            match tx.send(job) {
                Ok(()) => return,
                Err(back) => job = back.0,
            }
            self.tell = None;
        }
    }

    pub fn open(&mut self) {
        self.send(Job::Open);
    }

    /// Lets go of the index, and of the memory it takes.
    pub fn close(&mut self) {
        self.send(Job::Close);
    }

    pub fn look(&mut self) {
        self.send(Job::Look);
    }

    pub fn ask(&mut self, turn: u64, query: &str, answered: bool) {
        self.send(Job::Ask(turn, query.into(), answered, Instant::now()));
    }

    /// The helper has made the index anew.
    pub fn indexed(&mut self, showing: bool) {
        INDEXING.store(false, Relaxed);
        if showing {
            self.open();
        }
    }
}

/// The same list with what is called exactly that and lies among the things programs keep for themselves. The user's own that begin
/// so come first all the same: "assignment" is one's own "Assignment 2.docx", not a part of some program.
pub fn with_names(drives: &[index::Drive], query: &str, list: Vec<(bool, String)>) -> Option<Vec<(bool, String)>> {
    let q = query.trim();
    let named = |p: &str| p.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(q));
    if q.len() < 4 || q.contains(' ') || list.iter().any(|(_, p)| named(p)) {
        return None;
    }
    let low = q.to_lowercase();
    let begins = |p: &str| p.rsplit('\\').next().is_some_and(|n| n.to_lowercase().starts_with(&low));
    let at = list.iter().rposition(|(_, p)| begins(p)).map_or(0, |i| i + 1);
    let mut more = index::by_name(drives, q);
    more.retain(|(_, p)| list.is_empty() || named(p));
    more.truncate(2);
    if more.is_empty() {
        return None;
    }
    let mut out: Vec<_> = list.into_iter().filter(|l| !more.contains(l)).collect();
    let at = at.min(out.len());
    out.splice(at..at, more);
    Some(out)
}

fn work(rx: Receiver<Job>, keeper: bool) {
    let mut drives = Vec::new();
    let mut open = false;
    while let Ok(first) = rx.recv() {
        let (mut ask, mut curious) = (None, false);
        for job in std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            match job {
                Job::Open => {
                    drives = index::open_all();
                    (open, curious) = (true, true);
                }
                Job::Ask(turn, query, answered, asked) => ask = Some((turn, query, answered, asked)),
                Job::Close => {
                    drives = Vec::new();
                    (open, ask) = (false, None);
                }
                Job::Look => curious = true,
            }
        }
        if let Some((turn, query, answered, asked)) = ask {
            if drives.is_empty() {
                drives = index::open_all();
            }
            let list = index::find(&mut drives, &query, 8, answered);
            // What programs keep for themselves is looked through only when there is time: "hosts" is in there.
            post(Note::Files(turn, list.clone(), asked));
            if let Some(more) = with_names(&drives, &query, list) {
                post(Note::Files(turn, more, asked));
            }
            if !open {
                drives = Vec::new();
            }
        }
        // On the side, so that no question waits for it.
        if curious && keeper && !LOOKING.swap(true, Relaxed) {
            let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(|| {
                if crate::apps::changed() {
                    post(Note::Apps);
                }
                if index::stale() && !INDEXING.swap(true, Relaxed) {
                    helper::index();
                }
                LOOKING.store(false, Relaxed);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_belong_to_the_app_that_started_them() {
        let app = |name: &str, program: &str| App {
            lower: name.to_lowercase(),
            name: name.into(),
            id: program.into(),
            program: program.to_lowercase(),
            stem: String::new(),
        };
        let c = Catalog {
            apps: vec![
                app("Steam", r"C:\Steam\steam.exe"),
                app("Satisfactory", r"C:\Steam\steamapps\common\Satisfactory\FactoryGameSteam.exe"),
                app("VALORANT", r"C:\Riot Games\Riot Client\RiotClientServices.exe"),
                app("Blender 4.2", r"C:\Blender\blender-launcher.exe"),
            ],
            usage: HashMap::new(),
            settings: Settings::default(),
            pins: Vec::new(),
        };
        let of = |exe: &str| c.of(exe, None).map(|n| c.apps[n].name.as_str());
        assert_eq!(of(r"C:\Steam\bin\cef\cef.win64\steamwebhelper.exe"), Some("Steam"));
        assert_eq!(
            of(r"C:\Steam\steamapps\common\Satisfactory\Engine\Binaries\Win64\FactoryGameSteam-Win64-Shipping.exe"),
            Some("Satisfactory")
        );
        assert_eq!(
            of(r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"),
            Some("VALORANT")
        );
        assert_eq!(of(r"C:\Blender\blender.exe"), Some("Blender 4.2"));
        assert_eq!(of(r"C:\Tools\gamesaveutil.exe"), None);
        assert_eq!(of(r"C:\Steam\steamapps\common\Another\another.exe"), None);
    }

    #[test]
    fn open_windows_are_found_by_their_title() {
        let w = |k, t: &str| (k, t.to_string(), "Workspace 3".to_string(), None);
        let open = [w(1, "Notes - Epsilon"), w(2, "Epsilon with a long title"), w(3, "Gamma")];
        let ids = |q: &str| {
            window_rows(q, &open).iter().map(|r| if let Act::Window(k) = r.act { k } else { 0 }).collect::<Vec<_>>()
        };
        assert_eq!((ids("epsilon"), ids("long eps"), ids("e"), ids("amma")), (vec![2, 1], vec![2], vec![], vec![]));
        let row = |title: &str, section| Row {
            title: title.into(),
            detail: String::new(),
            section,
            face: Face::Glyph(String::new()),
            act: Act::Open(String::new()),
        };
        // An app by the name typed stays first; a file that merely contains the word does not.
        let mut rows = vec![row("Gamma Tool", "Applications"), row("Gamma settings", "Settings")];
        with_windows(&mut rows, window_rows("gamma", &open), "gamma", false);
        assert_eq!(rows.iter().map(|r| r.section).collect::<Vec<_>>(), ["Applications", "Windows", "Settings"]);
        let mut rows = vec![row("Turn up", "Actions")];
        with_windows(&mut rows, window_rows("gamma", &open), "gamma", false);
        assert_eq!(rows[0].section, "Windows");
    }

    #[test]
    fn a_space_stands_for_a_dot() {
        assert!(
            asked_for("cargo toml", false, "C:\\a\\Cargo.toml") && asked_for("Cargo.toml", false, "C:\\a\\Cargo.toml")
        );
        assert!(!asked_for("best pizza", false, "C:\\a\\the best of pizza.qqq"));
    }

    #[test]
    fn folders_open_however_they_are_written() {
        let path = |q: &str| direct(q, false).map(|r| if let Act::Open(p) = r.act { p } else { String::new() });
        assert_eq!(path("c:/Windows/System32").as_deref(), Some("c:\\Windows\\System32"));
        assert_eq!(path("\"C:\\Windows\\\"").as_deref(), Some("C:\\Windows"));
        // One that is not there leads to the folder above it, and never to the web.
        assert_eq!(path("C:/Windows/nothing of the kind/at all").as_deref(), Some("C:\\Windows"));
        assert!(path("~/").is_some());
    }

    #[test]
    fn windows_find_their_app() {
        let app = |name: &str, id: &str, program: &str| App {
            name: name.into(),
            lower: name.to_lowercase(),
            id: id.into(),
            program: program.into(),
            stem: String::new(),
        };
        let c = Catalog {
            apps: vec![
                app("File Explorer", "Microsoft.Windows.Explorer", ""),
                app("Chrome", "Chrome", r"c:\apps\chrome.exe"),
                app("Mail", "Chrome.Mail", r"c:\apps\chrome.exe"),
                app("Discord", "com.squirrel.Discord", r"c:\d\update.exe"),
            ],
            ..Default::default()
        };
        assert_eq!(c.of(r"C:\Windows\explorer.exe", None), Some(0));
        assert_eq!(c.of(r"C:\Apps\Chrome.exe", Some("Chrome")), Some(1));
        // A web app shares the browser's program but names itself.
        assert_eq!(c.of(r"C:\Apps\Chrome.exe", Some("chrome.mail")), Some(2));
        assert_eq!(c.of(r"C:\d\app-1.0.9\Discord.exe", None), Some(3));
        assert_eq!(c.of(r"C:\other\thing.exe", Some("x")), None);
        let c = Catalog {
            apps: vec![
                app("My script", "a", r"c:\w\powershell.exe"),
                app("Windows PowerShell", "b", r"c:\w\powershell.exe"),
            ],
            ..Default::default()
        };
        assert_eq!(c.of(r"C:\w\PowerShell.exe", None), Some(1));
    }

    #[test]
    fn better_matches_score_higher() {
        let s = |q: &str| score("visual studio code", q);
        assert!(s("visual studio code") > s("vis"));
        assert!(s("vis") > s("code"));
        assert!(s("code") > s("vis code"));
        assert!(s("vis code") > s("vsc"));
        assert!(s("vsc") > s("tudio"));
        assert!(s("vs code") > s("tudio"));
        assert!(s("vscode") > s("vsc"));
        assert!(s("tudio") > s("vusual"));
        assert!(s("vusual") > 0);
        assert_eq!(s("zebra"), 0);
    }

    #[test]
    fn one_slip_is_forgiven_two_are_not() {
        for q in ["factroio", "facorio", "faactorio", "fectorio"] {
            assert!(score("factorio", q) > 0, "{q}");
        }
        assert_eq!(score("factorio", "fectorei"), 0);
        assert_eq!(score("7-zip file manager", "factorio"), 0);
    }

    fn found(q: &str) -> Vec<String> {
        let app = |name: &str, program: &str| App {
            name: name.into(),
            lower: name.to_lowercase(),
            id: name.into(),
            program: program.into(),
            stem: String::new(),
        };
        let mut c = Catalog {
            apps: vec![
                app("Steam", r"c:\steam\steam.exe"),
                app("Steps Recorder", ""),
                app("Word", r"c:\office\winword.exe"),
                app("Wordpad", ""),
                app("Paint", ""),
            ],
            ..Default::default()
        };
        name_stems(&mut c.apps);
        c.usage.insert("Wordpad".into(), (3.0, today()));
        c.settings = Settings::read("Display\tSettings\tsettings:SettingsPageDisplay\tmonitor;screen;resolution;brightness\nText size\tSettings\tsettings:Text\tmake text bigger;font size\nAdd a printer\tControl Panel\t::{1}\t\nChange screen resolution\tDisplay\tsettings:SettingsPageDisplay|Resolution\tscreen size\n".into());
        rows(q, &c, &[], &[]).into_iter().map(|r| r.title).collect()
    }

    #[test]
    fn settings_answer_to_other_words() {
        assert_eq!(found("display")[0], "Display");
        assert_eq!(found("make text bigger")[0], "Text size");
        assert_eq!(found("how to change the resolution")[0], "Change screen resolution");
        assert_eq!(found("printer")[0], "Add a printer");
        assert!(found("brightness").contains(&"Display".to_string()));
    }

    #[test]
    fn apps_answer_to_their_program_and_to_habit() {
        assert_eq!(found("winword")[0], "Word");
        // Both start with what was typed, and one of them is used.
        assert_eq!(found("wor")[0], "Wordpad");
        assert_eq!(found("word")[0], "Word");
        assert_eq!(found("ste")[0], "Steam");
    }

    #[test]
    fn what_nothing_here_answers_goes_to_the_web() {
        assert_eq!(found("best pizza near me"), ["Search the web for \u{201c}best pizza near me\u{201d}"]);
        assert_eq!(found("github.com/rust-lang")[0], "Open github.com/rust-lang");
        assert_eq!(address("notes.txt"), None);
        assert_eq!(address("https://a.b/c?d"), Some("https://a.b/c?d".into()));
        assert!(!found("steam").iter().any(|t| t.starts_with("Search the web")));
    }

    #[test]
    fn names_outside_ascii_do_not_break_word_starts() {
        assert!(score("ångström éditeur", "édi") > 400);
        assert_eq!(score("日本語", "zz"), 0);
    }
}
