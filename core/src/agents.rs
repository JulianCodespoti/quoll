//! The coding agents (omp) at work: what each is called, what it is doing, and in which tab of Tern.
//!
//! omp writes every conversation to a file, and the end of that file says how things stand: a reply that
//! ended, a tool that runs, a question nobody has answered. Windows tells when a file changes. Tern knows
//! which tab holds which conversation; it is asked when one turns, not all the time.

use crate::folder::{Bell, Watch};
use crate::hub::{Note, Value, post};
use crate::{hands, json, sources, wnd};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Works,
    /// It waits for an answer.
    Asks,
    Done,
    /// The user stopped it.
    Stopped,
    Failed,
}

/// How a conversation stands, by the end of its file.
#[derive(Clone, PartialEq, Debug)]
struct End {
    state: State,
    question: String,
    /// When that began, in seconds since 1970.
    at: f64,
}

struct Talk {
    title: String,
    folder: String,
    end: End,
    /// It turned, and the user has not looked yet.
    new: bool,
    /// The list has been open since it finished.
    seen: bool,
    /// It is only thought to wait, because nothing moves in its tab.
    hushed: bool,
    /// Its last reply broke off with an error. Mostly it tries again by itself, so for a while it counts as being at work.
    trying: bool,
    /// It was in a tab of Tern. When that is closed, nobody works there any more, whatever the file says.
    tab: bool,
    written: SystemTime,
}

#[derive(Clone, PartialEq, Debug)]
struct Pane {
    id: f64,
    file: String,
    /// Its tab is the one its window shows.
    shown: bool,
    busy: bool,
    /// Seconds since anything appeared in it.
    quiet: f64,
}

/// A conversation outside Tern is listed for this long after its last word.
const RECENT: Duration = Duration::from_secs(600);
/// One that is at work may wait for a long build without a word.
const PATIENT: Duration = Duration::from_secs(2700);
/// How long one that broke off with an error may take to try again.
const TRIES: Duration = Duration::from_secs(120);

static BELL: OnceLock<Bell> = OnceLock::new();

/// Has everything looked at again, for a panel that opens.
/// The list has just been opened.
static LOOKED: AtomicBool = AtomicBool::new(false);

pub fn look() {
    LOOKED.store(true, Relaxed);
    if let Some(b) = BELL.get() {
        b.ring();
    }
}

/// Shows an agent's tab. The window itself is brought forward by the window manager.
pub fn show(pane: f64) {
    hands::give("agent", move || {
        if window().is_none() {
            // Its programs live on without one.
            let _ = tern(&["reopen"]);
        }
        let _ = tern(&["focus", &format!("{pane}")]);
        look();
    });
}

fn window() -> Option<crate::tile::Key> {
    wnd::all().into_iter().find(|k| {
        wnd::path(wnd::pid(*k)).is_some_and(|p| p.to_lowercase().ends_with("\\tern.exe")) && wnd::sort(*k).is_some()
    })
}

/// The agents that take what they are asked on their command line, in the order in which they are looked for.
const KNOWN: [&str; 3] = ["omp", "claude", "codex"];

/// Whether a program of this name is on the path.
fn installed(name: &str) -> bool {
    let path = crate::helper::environment()
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("path"))
        .map(|e| e.1)
        .unwrap_or_default();
    std::env::split_paths(&path).any(|d| ["exe", "cmd", "bat"].iter().any(|e| d.join(format!("{name}.{e}")).is_file()))
}

/// Starts a conversation with a coding agent: `program`, or the first that is installed. When the first word is the name of a folder in
/// `base`, it is about that one. It opens in a tab of Tern where there is one, else in the terminal Windows uses.
pub fn ask(words: String, base: String, program: String) {
    unsafe {
        // The window that opens may come to the front.
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
    }
    hands::give("ask", move || {
        let own = words
            .split_whitespace()
            .next()
            .map(|w| Path::new(&base).join(w.trim_matches([',', ':'])))
            .filter(|p| p.is_dir());
        let folder = own.unwrap_or_else(|| {
            if Path::new(&base).is_dir() {
                PathBuf::from(&base)
            } else {
                PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
            }
        });
        let folder = folder.to_string_lossy().replace('/', "\\");
        if pretend().is_some() {
            return;
        }
        let Some(program) = Some(program)
            .filter(|p| !p.is_empty())
            .or_else(|| KNOWN.iter().find(|p| installed(p)).map(|p| p.to_string()))
        else {
            return crate::notices::say(
                "No coding agent was found",
                &format!("Install one of {}, or name yours in commands.lua.", KNOWN.join(", ")),
            );
        };
        let tern_exe = std::env::var_os("LOCALAPPDATA")
            .map(|l| PathBuf::from(l).join("Programs/Tern/tern.exe"))
            .filter(|p| p.exists());
        // With a window of Tern, a tab in it. Its programs live on without one, and a tab would then open unseen.
        if let Some(k) = window()
            .filter(|_| tern(&["new", "tab", "--cwd", &folder, "--keep-open", "--", &program, &words]).is_some())
        {
            if wnd::minimised(k) {
                wnd::restore(k);
            }
            return wnd::focus(k);
        }
        let started = match tern_exe {
            Some(exe) => Command::new(exe)
                .args(["-e", &program, &words])
                .current_dir(&folder)
                .envs(crate::helper::environment())
                .spawn(),
            // What was typed goes along as a variable, so that nothing in it is taken for a command.
            None => Command::new("powershell.exe")
                .args(["-NoLogo", "-NoExit", "-Command", "& $env:TILESHELL_AGENT $env:TILESHELL_ASKED"])
                .current_dir(&folder)
                .envs(crate::helper::environment())
                .env("TILESHELL_AGENT", &program)
                .env("TILESHELL_ASKED", &words)
                .creation_flags(CREATE_NEW_CONSOLE.0)
                .spawn(),
        };
        if let Err(e) = started {
            crate::notices::say("The agent did not start", &e.to_string());
        }
    });
}

/// Another folder, with a `tern.json` in it, takes the place of the real ones in tests and previews.
fn pretend() -> Option<PathBuf> {
    std::env::var_os("TILESHELL_AGENTS").map(PathBuf::from)
}

fn root() -> PathBuf {
    pretend().unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".omp/agent/sessions")
    })
}

fn tern(args: &[&str]) -> Option<String> {
    let exe = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs/Tern/tern.exe");
    if pretend().is_some() || !exe.exists() {
        return None;
    }
    let mut c = Command::new(exe);
    c.args(args).creation_flags(CREATE_NO_WINDOW.0);
    sources::output(c, Duration::from_secs(5)).ok().filter(|o| o.1 == 0).map(|o| o.0)
}

fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    match v {
        Value::Map(m) => m.iter().find(|e| e.0 == key).map_or(&Value::Nil, |e| &e.1),
        _ => &Value::Nil,
    }
}
fn words<'a>(v: &'a Value, key: &str) -> &'a str {
    match get(v, key) {
        Value::Text(t) => t,
        _ => "",
    }
}
fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    match get(v, key) {
        Value::List(l) => l,
        _ => &[],
    }
}
fn number(v: &Value, key: &str) -> f64 {
    match get(v, key) {
        Value::Num(n) => *n,
        _ => 0.0,
    }
}
fn yes(v: &Value, key: &str) -> bool {
    *get(v, key) == Value::Bool(true)
}

fn panes() -> Vec<Pane> {
    let text = match pretend() {
        Some(p) => std::fs::read_to_string(p.join("tern.json")).ok(),
        None => tern(&["inspect", "--json"]),
    };
    text.and_then(|t| json::parse(&t)).map_or(Vec::new(), |v| read_panes(&v))
}

fn read_panes(v: &Value) -> Vec<Pane> {
    let mut shown = Vec::new();
    for s in list(v, "sessions").iter().filter(|s| yes(s, "shown")) {
        for t in list(s, "tabs").iter().filter(|t| yes(t, "shown")) {
            shown.extend(list(t, "blocks").iter().map(|b| number(b, "id")));
        }
    }
    let one = |p: &Value| {
        let id = number(p, "pane");
        Pane {
            id,
            file: words(p, "omp_session_file").into(),
            shown: shown.contains(&id),
            busy: yes(p, "working"),
            quiet: number(p, "quiet_ms") / 1000.0,
        }
    };
    list(v, "panes").iter().map(one).filter(|p| !p.file.is_empty()).collect()
}

/// `2026-12-24T10:32:54.231Z` as seconds since 1970.
fn seconds(stamp: &str) -> Option<f64> {
    let n = |a: usize, b: usize| stamp.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Days since 1970, counting years from March so that a leap day comes last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some((days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?) as f64)
}

/// The lines of a conversation from the last one back, until one of them says how it stands.
#[derive(Default)]
struct Stand {
    answered: Vec<String>,
}

impl Stand {
    /// Of a line that is `cut` only the beginning is there: it holds a large picture or listing.
    fn line(&mut self, line: &[u8], cut: bool) -> Option<End> {
        if !line.starts_with(b"{\"type\":\"message\"") {
            return None;
        }
        if cut {
            // No reply is that long, so what counts is who said it.
            return said(line).map(|at| End { state: State::Works, question: String::new(), at });
        }
        let v = std::str::from_utf8(line).ok().and_then(json::parse)?;
        let m = get(&v, "message");
        let at = seconds(words(&v, "timestamp")).unwrap_or(0.0);
        let end = |state, question: &str| Some(End { state, question: question.into(), at });
        match words(m, "role") {
            "user" => end(State::Works, ""),
            "toolResult" => {
                self.answered.push(words(m, "toolCallId").into());
                None
            }
            "assistant" => match words(m, "stopReason") {
                "toolUse" => {
                    let asked = list(m, "content").iter().find(|c| {
                        words(c, "type") == "toolCall"
                            && words(c, "name") == "ask"
                            && !self.answered.iter().any(|a| a == words(c, "id"))
                    });
                    match asked {
                        Some(c) => end(
                            State::Asks,
                            list(get(c, "arguments"), "questions").first().map_or("", |q| words(q, "question")),
                        ),
                        None => end(State::Works, ""),
                    }
                }
                "aborted" => end(State::Stopped, ""),
                "error" => end(State::Failed, ""),
                _ => end(State::Done, ""),
            },
            _ => None,
        }
    }
}

/// When the user said this, if it is the user's line.
fn said(line: &[u8]) -> Option<f64> {
    let own = b"\"message\":{\"role\":\"user\"";
    if !line.starts_with(b"{\"type\":\"message\"") || !line.windows(own.len()).take(600).any(|w| w == own) {
        return None;
    }
    let head = String::from_utf8_lossy(&line[..line.len().min(600)]).into_owned();
    seconds(head.split_once("\"timestamp\":\"")?.1)
}

/// Goes through the lines of a file from its end, a piece at a time: conversations grow to hundreds of megabytes, and single
/// lines to many. `each` gets a line and whether only its beginning is there, and ends it with an answer.
fn back<T>(
    f: &mut (impl Read + Seek),
    len: u64,
    most: u64,
    mut each: impl FnMut(&[u8], bool) -> Option<T>,
) -> Option<T> {
    const PIECE: u64 = 64 << 10;
    const LONG: usize = 1 << 20;
    let (mut end, mut rest, mut cut) = (len, Vec::new(), false);
    while end > 0 && len - end < most {
        let from = end.saturating_sub(PIECE);
        let mut b = vec![0; (end - from) as usize];
        f.seek(SeekFrom::Start(from)).ok()?;
        f.read_exact(&mut b).ok()?;
        end = from;
        while let Some(n) = b.iter().rposition(|c| *c == b'\n') {
            let mut line = b.split_off(n + 1);
            b.pop();
            line.append(&mut rest);
            let answer = each(&line, cut);
            if answer.is_some() {
                return answer;
            }
            cut = false;
        }
        b.append(&mut rest);
        if b.len() > LONG {
            b.truncate(LONG);
            b.shrink_to_fit();
            cut = true;
        }
        rest = b;
    }
    if end == 0 { each(&rest, cut) } else { None }
}

/// The title and folder a conversation starts with, and how it stands. `None` while it is empty.
fn read(path: &Path) -> Option<Talk> {
    let mut f = std::fs::File::open(path).ok()?;
    let about = f.metadata().ok()?;
    let len = about.len();
    let mut head = vec![0; len.min(8192) as usize];
    f.read_exact(&mut head).ok()?;
    let (mut title, mut folder) = (String::new(), String::new());
    for v in head.split(|b| *b == b'\n').take(3).filter_map(|l| json::parse(std::str::from_utf8(l).ok()?)) {
        match words(&v, "type") {
            "title" => title = words(&v, "title").trim().into(),
            "session" => {
                folder = words(&v, "cwd").trim_end_matches('\\').rsplit('\\').next().unwrap_or_default().into();
                if title.is_empty() {
                    title = words(&v, "title").trim().into();
                }
            }
            _ => {}
        }
    }
    const FAR: u64 = 24 << 20;
    let mut stand = Stand::default();
    let mut end = back(&mut f, len, FAR, |l, cut| stand.line(l, cut))?;
    if end.state == State::Works {
        end.at = back(&mut f, len, FAR, |l, _| said(l)).unwrap_or(0.0);
    }
    let written = about.modified().unwrap_or(UNIX_EPOCH);
    let trying = end.state == State::Failed && written.elapsed().unwrap_or_default() < TRIES;
    if trying {
        end.state = State::Works;
    }
    Some(Talk { title, folder, end, new: false, seen: false, hushed: false, trying, tab: false, written })
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Reads one conversation again. True when it now stands differently.
fn update(all: &mut BTreeMap<String, Talk>, path: &Path, first: bool) -> bool {
    let Some(mut t) = read(path) else { return false };
    let at = key(path);
    let was = all.get(&at);
    let turned = was.is_none_or(|w| w.end != t.end || w.title != t.title);
    t.tab = was.is_some_and(|w| w.tab);
    t.seen = was.is_some_and(|w| w.end == t.end && w.seen);
    t.new = match was {
        Some(w) if w.end == t.end => w.new,
        _ => !first && matches!(t.end.state, State::Asks | State::Done | State::Failed),
    };
    all.insert(at, t);
    turned
}

fn at_tern() -> bool {
    wnd::path(wnd::pid(wnd::front())).is_some_and(|p| p.to_lowercase().ends_with("\\tern.exe"))
}

fn values(all: &BTreeMap<String, Talk>, panes: &[Pane]) -> Vec<(&'static str, Value)> {
    let mut rows: Vec<(&Talk, Option<&Pane>)> =
        all.iter().map(|(k, t)| (t, panes.iter().find(|p| key(Path::new(&p.file)) == *k))).collect();
    let rank = |t: &Talk| match t.end.state {
        State::Asks => 0,
        _ if t.new => 1,
        State::Works => 2,
        _ => 3,
    };
    rows.sort_by(|a, b| rank(a.0).cmp(&rank(b.0)).then(b.0.end.at.total_cmp(&a.0.end.at)));
    let count = |f: &dyn Fn(&Talk) -> bool| Value::Num(rows.iter().filter(|r| f(r.0)).count() as f64);
    let one = |(t, p): &(&Talk, Option<&Pane>)| {
        let state = match t.end.state {
            State::Works => "working",
            State::Asks => "asks",
            State::Done => "done",
            State::Stopped => "stopped",
            State::Failed => "failed",
        };
        Value::Map(vec![
            ("title".into(), t.title.clone().into()),
            ("folder".into(), t.folder.clone().into()),
            ("state".into(), state.into()),
            ("question".into(), t.end.question.clone().into()),
            ("since".into(), t.end.at.into()),
            ("new".into(), t.new.into()),
            ("pane".into(), p.map_or(Value::Nil, |p| p.id.into())),
        ])
    };
    vec![
        ("working", count(&|t| t.end.state == State::Works)),
        ("asking", count(&|t| t.end.state == State::Asks)),
        ("finished", count(&|t| t.new && !t.seen && t.end.state == State::Done)),
        ("failed", count(&|t| t.new && !t.seen && t.end.state == State::Failed)),
        ("new", rows.iter().any(|r| r.0.new).into()),
        ("list", Value::List(rows.iter().map(one).collect())),
    ]
}

/// What omp-pulse does on its own, every few minutes at times. Nobody waits for it.
const JOBS: &str = ".pulse-jobs";

/// Conversations written to a moment ago.
fn recent(root: &Path) -> Vec<PathBuf> {
    let folders = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()) && d.file_name() != JOBS);
    let files = folders.flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten());
    files
        .filter(|f| {
            f.path().extension().is_some_and(|e| e == "jsonl")
                && f.metadata().and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().unwrap_or_default() < RECENT)
        })
        .map(|f| f.path())
        .collect()
}

pub fn start() {
    let root = root();
    let bell = BELL.get_or_init(Bell::new);
    let Some(mut watch) = Watch::new(&root, true, Some(bell)) else { return };
    let mut open = panes();
    let mut all = BTreeMap::new();
    for f in open.iter().map(|p| PathBuf::from(&p.file)).chain(recent(&root)) {
        update(&mut all, &f, true);
    }
    let mut said = Vec::new();
    // While an agent works in silence it is checked on, less and less often.
    let mut patience = Duration::from_secs(60);
    let mut looked = Instant::now();
    loop {
        if LOOKED.swap(false, Relaxed) {
            // The bar has said it. The list still marks them, until it is opened the next time.
            for t in all.values_mut().filter(|t| t.new && matches!(t.end.state, State::Done | State::Failed)) {
                (t.new, t.seen) = (!t.seen, true);
            }
        }
        let given_up: Vec<String> = all
            .iter()
            .filter(|(_, t)| t.trying && t.written.elapsed().unwrap_or_default() >= TRIES)
            .map(|(k, _)| k.clone())
            .collect();
        for k in given_up {
            update(&mut all, Path::new(&k), false);
        }
        for (k, t) in all.iter_mut() {
            let Some(p) = open.iter().find(|p| key(Path::new(&p.file)) == *k) else { continue };
            t.tab = true;
            // A tool that shows no sign of life waits for permission, which the file does not say.
            if t.end.state == State::Works && !t.trying && !p.busy && p.quiet > 20.0 {
                (t.end.state, t.new, t.hushed) = (State::Asks, true, true);
            } else if t.hushed && p.busy {
                (t.end.state, t.new, t.hushed) = (State::Works, false, false);
            }
            if t.new && p.shown && at_tern() {
                t.new = false;
            }
        }
        all.retain(|k, t| {
            open.iter().any(|p| key(Path::new(&p.file)) == *k)
                || t.written.elapsed().unwrap_or_default()
                    < match t.end.state {
                        State::Works if t.tab => Duration::ZERO,
                        State::Works => PATIENT,
                        _ => RECENT,
                    }
        });
        let now = values(&all, &open);
        if now != said {
            said = now.clone();
            post(Note::Values("agents".into(), now));
        }
        let new = all.values().any(|t| t.new && !t.seen);
        let time = match () {
            _ if new => Some(Duration::from_secs(2)),
            _ if all.values().any(|t| t.trying) => Some(Duration::from_secs(20)),
            _ if all.values().any(|t| t.end.state == State::Works) => Some(patience),
            // One outside Tern leaves the list in time.
            _ if all.len() > open.len() => Some(RECENT),
            _ => None,
        };
        match watch.wait(time) {
            Some(names) => {
                patience = Duration::from_secs(60);
                let mut turned = names.is_empty();
                if !turned {
                    // The files of helpers an agent sends out lie one folder deeper.
                    for n in watch
                        .gather(names, Duration::from_millis(300))
                        .iter()
                        .filter(|n| n.ends_with(".jsonl") && n.matches('\\').count() == 1 && !n.starts_with(JOBS))
                    {
                        turned |= update(&mut all, &root.join(n), false);
                    }
                }
                if turned {
                    (open, looked) = (panes(), Instant::now());
                    // Conversations that were opened again without a word.
                    for p in &open {
                        if !all.contains_key(&key(Path::new(&p.file))) {
                            update(&mut all, Path::new(&p.file), true);
                        }
                    }
                }
            }
            None if new => {
                if looked.elapsed() > Duration::from_secs(4) && at_tern() {
                    (open, looked) = (panes(), Instant::now());
                }
            }
            None => {
                (open, looked) = (panes(), Instant::now());
                patience = (patience * 2).min(RECENT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(role: &str, more: &str) -> String {
        format!(
            "{{\"type\":\"message\",\"id\":\"a\",\"timestamp\":\"2026-12-24T10:32:54.231Z\",\"message\":{{\"role\":\"{role}\"{more}}}}}\n"
        )
    }

    #[test]
    fn time_stamps() {
        assert_eq!(seconds("1970-01-01T00:00:00.000Z"), Some(0.0));
        assert_eq!(seconds("2000-02-29T12:00:00Z"), Some(951_825_600.0));
        assert_eq!(seconds("2026-12-24T10:32:54.231Z"), Some(1_798_108_374.0));
        assert_eq!(seconds("soon"), None);
    }

    #[test]
    fn the_end_of_a_file_says_how_things_stand() {
        let state = |s: String| {
            let mut stand = Stand::default();
            back(&mut std::io::Cursor::new(s.as_bytes()), s.len() as u64, u64::MAX, |l, cut| stand.line(l, cut))
                .map(|e| (e.state, e.question))
        };
        let ask = line(
            "assistant",
            r#","stopReason":"toolUse","content":[{"type":"toolCall","id":"q","name":"ask","arguments":{"questions":[{"question":"Which one?"}]}}]"#,
        );
        let bash = line(
            "assistant",
            r#","stopReason":"toolUse","content":[{"type":"toolCall","id":"b","name":"bash","arguments":{}}]"#,
        );
        let user = line("user", r#","content":"stop"#.trim_end_matches('"'))
            .replace("\"content\":\"stop", "\"content\":\"stop\"");
        assert_eq!(state(line("assistant", r#","stopReason":"stop""#)), Some((State::Done, String::new())));
        assert_eq!(state(line("assistant", r#","stopReason":"aborted""#)), Some((State::Stopped, String::new())));
        assert_eq!(state(line("assistant", r#","stopReason":"error""#)), Some((State::Failed, String::new())));
        assert_eq!(state(bash.clone()), Some((State::Works, String::new())));
        assert_eq!(state(ask.clone()), Some((State::Asks, "Which one?".into())));
        assert_eq!(state(ask + &line("toolResult", r#","toolCallId":"q""#)), Some((State::Works, String::new())));
        assert_eq!(state(bash + &user), Some((State::Works, String::new())));
        assert_eq!(state("{\"type\":\"custom\"}\n".into()), None);
        // The last line is still being written.
        assert_eq!(
            state(line("assistant", r#","stopReason":"stop""#) + "{\"type\":\"message\",\"id\":\"b\",\"mess"),
            Some((State::Done, String::new()))
        );
        let far = user + &line("assistant", "");
        let when = |s: &str| back(&mut std::io::Cursor::new(s.as_bytes()), s.len() as u64, u64::MAX, |l, _| said(l));
        assert_eq!(when(&far), Some(1_798_108_374.0));
        // With a picture of three megabytes in it, behind a listing that is longer than a piece.
        let picture = line("user", &format!(r#","content":"{}""#, "x".repeat(3 << 20)));
        let listing = line("toolResult", &format!(r#","toolCallId":"b","content":"{}""#, "y".repeat(200_000)));
        assert_eq!(when(&(picture.clone() + &listing)), Some(1_798_108_374.0));
        assert_eq!(state(picture + &listing), Some((State::Works, String::new())));
    }

    #[test]
    fn lines_come_whole_from_the_back() {
        let text: String = (0..9000).map(|i| format!("line {i} {}\n", "z".repeat(i % 97))).collect();
        let mut got = Vec::new();
        back(&mut std::io::Cursor::new(text.as_bytes()), text.len() as u64, u64::MAX, |l, cut| {
            assert!(!cut);
            got.push(String::from_utf8(l.to_vec()).unwrap());
            None::<()>
        });
        got.reverse();
        assert_eq!(got.join("\n") + if got.last().is_some_and(|l| l.is_empty()) { "" } else { "\n" }, text);
    }

    #[test]
    fn a_tab_is_shown_only_when_its_session_is() {
        let v = json::parse(r#"{"sessions":[{"shown":false,"tabs":[{"shown":true,"blocks":[{"id":1}]}]},{"shown":true,"tabs":[{"shown":true,"blocks":[{"id":425201762309}]},{"shown":false,"blocks":[{"id":3}]}]}],
            "panes":[{"pane":1,"omp_session_file":"C:\\a.jsonl","working":true,"quiet_ms":1500},{"pane":425201762309,"omp_session_file":"C:\\b.jsonl"},{"pane":3,"omp_session_file":null}]}"#).unwrap();
        let p = read_panes(&v);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].shown, p[0].busy, p[0].quiet), (false, true, 1.5));
        assert!(p[1].shown);
        assert_eq!(format!("{}", p[1].id), "425201762309");
    }
}
