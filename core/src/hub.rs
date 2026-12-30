//! Live data. A source starts when a view first reads it and stops when no view does; sources that
//! nobody shows cost nothing.

use crate::sources;
use mlua::Table;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_BUS: u32 = WM_APP + 1;

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Nil,
    Bool(bool),
    Num(f64),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Num(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.into())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}

pub type Values = Vec<(&'static str, Value)>;

/// What other threads tell the shell.
pub enum Note {
    /// New values for the source with this key.
    Values(String, Values),
    Files(u64, Vec<(bool, String)>, Instant),
    /// Config files changed.
    Edited(Vec<String>),
    /// Apps were installed or removed.
    Apps,
    /// All notifications there are, the newest first.
    Notices(Vec<crate::notices::Notice>),
    /// The name an app gives this window, and its program where that was not known at first.
    Named(isize, String, String),
    /// Something was copied.
    Copied,
    /// A program was ended, and its icon in the tray with it.
    Ended,
    /// Words of the shell for a moment.
    Hint(crate::notices::Notice),
    /// How small a window may become.
    Least(isize, (i32, i32), Option<crate::gfx::Rect>),
    /// The file index is newer.
    Indexed,
    /// The app list and its icons are ready.
    Prepared,
    /// The wallpapers have changed, and their glass is ready.
    Walls,
    /// An icon that was missing is ready.
    Icons,
    /// A picture was decoded: key, side, pixels.
    Picture(String, i32, Vec<u32>),
}

static NOTES: Mutex<Vec<Note>> = Mutex::new(Vec::new());
static HOST: OnceLock<isize> = OnceLock::new();

pub fn attach(host: HWND) {
    let _ = HOST.set(host.0 as isize);
}

/// Hands a note to the main thread and wakes it.
pub fn post(n: Note) {
    let mut notes = NOTES.lock().unwrap();
    notes.push(n);
    if notes.len() == 1 {
        if let Some(h) = HOST.get() {
            let _ = unsafe { PostMessageW(Some(HWND(*h as *mut _)), WM_BUS, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub fn notes() -> Vec<Note> {
    std::mem::take(&mut NOTES.lock().unwrap())
}

/// How a source gets its values.
pub enum Feed {
    /// Read on the main thread; returns when to read again. For calls that take microseconds.
    Poll(Box<dyn FnMut() -> (Values, Duration)>),
    /// Run on a thread of its own, `every` so often.
    Work { every: Duration, job: std::sync::Arc<dyn Fn() -> Values + Send + Sync>, busy: bool },
    /// Started once; reports changes by itself.
    Event { start: fn(), started: bool },
}

struct Entry {
    key: String,
    feed: Feed,
    values: HashMap<&'static str, Value>,
    /// Past percentages, newest last.
    history: Vec<f64>,
    active: bool,
    due: Option<Instant>,
    /// When the reading under way began, and when the shell itself last wrote here. A reading that began
    /// before the shell's own change does not know of it.
    begun: Option<Instant>,
    written: Option<Instant>,
}

#[derive(Default)]
struct Hub {
    entries: Vec<Entry>,
    recording: BTreeSet<usize>,
    /// Sources the shell has written to since anyone asked.
    assumed: BTreeSet<usize>,
}

thread_local! {
    static HUB: RefCell<Hub> = RefCell::default();
}

const HISTORY: usize = 48;
/// While set, every source but the clock has nothing to say, as in the first moment and on a PC without the device.
static SILENT: AtomicBool = AtomicBool::new(false);
/// How long a changed volume counts as recent.
const RECENT: Duration = Duration::from_millis(1400);

pub fn open(kind: &str, args: Option<Table>) -> Result<usize, String> {
    let (key, feed) = sources::make(kind, args)?;
    HUB.with_borrow_mut(|h| {
        if let Some(i) = h.entries.iter().position(|e| e.key == key) {
            return Ok(i);
        }
        h.entries.push(Entry {
            key,
            feed,
            values: HashMap::new(),
            history: Vec::new(),
            active: false,
            due: None,
            begun: None,
            written: None,
        });
        Ok(h.entries.len() - 1)
    })
}

impl Entry {
    fn store(&mut self, values: Values) -> bool {
        let mut changed = false;
        for (k, v) in values {
            if k == "percent" && self.key != "disk" {
                // Rates have no meaning until their second reading.
                if let Value::Num(n) = v.clone() {
                    if n == 0.0 && self.history.is_empty() {
                        self.values.insert(k, v);
                        changed = true;
                        continue;
                    }
                    self.history.push(n);
                    if self.history.len() > HISTORY {
                        self.history.remove(0);
                    }
                }
            }
            if self.values.get(k) != Some(&v) {
                let known = self.values.insert(k, v).is_some();
                changed = true;
                // For a moment after a change, widgets may show the new level.
                if known && self.key == "audio" && matches!(k, "volume" | "muted") {
                    self.values.insert("recent", true.into());
                    self.due = Some(Instant::now() + RECENT);
                }
            }
        }
        changed
    }

    fn run(&mut self) -> bool {
        let now = Instant::now();
        match &mut self.feed {
            Feed::Poll(read) => {
                let (values, next) = read();
                self.due = Some(now + next);
                self.store(values)
            }
            Feed::Work { every, job, busy } => {
                self.due = Some(now + *every);
                if !*busy {
                    *busy = true;
                    self.begun = Some(now);
                    let (key, job) = (self.key.clone(), job.clone());
                    std::thread::spawn(move || post(Note::Values(key, job())));
                }
                false
            }
            Feed::Event { start, started } => {
                self.due = None;
                if !*started {
                    *started = true;
                    let start = *start;
                    std::thread::spawn(start);
                }
                matches!(self.values.insert("recent", false.into()), Some(Value::Bool(true)))
            }
        }
    }
}

pub fn silence() {
    SILENT.store(true, Ordering::Relaxed);
}

/// Reads one field. The first read of an idle source starts it.
pub fn read(id: usize, key: &str) -> Value {
    HUB.with_borrow_mut(|h| {
        h.recording.insert(id);
        let e = &mut h.entries[id];
        if SILENT.load(Ordering::Relaxed) && !e.key.starts_with("clock ") {
            return if key == "history" { Value::List(vec![Value::Num(0.0); HISTORY]) } else { Value::Nil };
        }
        if !e.active {
            e.active = true;
            e.run();
        }
        if key == "history" {
            // A full window, so graphs do not stretch while they fill.
            let (pad, first) = (HISTORY - e.history.len(), e.history.first().copied().unwrap_or(0.0));
            return Value::List(
                std::iter::repeat_n(first, pad).chain(e.history.iter().copied()).map(Value::Num).collect(),
            );
        }
        e.values.get(key).cloned().unwrap_or(Value::Nil)
    })
}

pub fn record() {
    HUB.with_borrow_mut(|h| h.recording.clear());
}

pub fn recorded() -> BTreeSet<usize> {
    HUB.with_borrow_mut(|h| std::mem::take(&mut h.recording))
}

/// Stops every source outside `used`.
pub fn keep(used: &BTreeSet<usize>) {
    HUB.with_borrow_mut(|h| {
        for (i, e) in h.entries.iter_mut().enumerate() {
            if e.active && !used.contains(&i) && !matches!(e.feed, Feed::Event { .. }) {
                e.active = false;
                e.due = None;
                e.history.clear();
            }
        }
    });
}

/// Runs what is due; returns the sources that changed.
pub fn tick() -> BTreeSet<usize> {
    // Work that falls due within a moment runs now, so that wake-ups are shared.
    let soon = Instant::now() + Duration::from_millis(60);
    HUB.with_borrow_mut(|h| {
        let mut changed = BTreeSet::new();
        for (i, e) in h.entries.iter_mut().enumerate() {
            if e.active && e.due.is_some_and(|d| d <= soon) && e.run() {
                changed.insert(i);
            }
        }
        changed
    })
}

pub fn deliver(key: &str, values: Values) -> Option<usize> {
    HUB.with_borrow_mut(|h| {
        let i = h.entries.iter().position(|e| e.key == key)?;
        let e = &mut h.entries[i];
        if let Feed::Work { busy, .. } = &mut e.feed {
            *busy = false;
            if e.written.is_some_and(|w| e.begun.is_none_or(|b| b < w)) {
                e.due = Some(Instant::now() + Duration::from_millis(300));
                return None;
            }
        }
        e.store(values).then_some(i)
    })
}

/// Writes values the shell knows will be true in a moment, because it is just seeing to that.
pub fn assume(key: &str, values: Values) {
    HUB.with_borrow_mut(|h| {
        if let Some(i) = h.entries.iter().position(|e| e.key == key) {
            h.entries[i].written = Some(Instant::now());
            if h.entries[i].store(values) {
                h.assumed.insert(i);
            }
        }
    });
}

/// Changes one value in place, for lists.
pub fn alter(key: &str, field: &'static str, f: impl FnOnce(&mut Value)) {
    if let Some(mut v) = peek(key, field) {
        f(&mut v);
        assume(key, vec![(field, v)]);
    }
}

/// What a source last said, without starting it.
pub fn peek(key: &str, field: &str) -> Option<Value> {
    HUB.with_borrow(|h| h.entries.iter().find(|e| e.key == key)?.values.get(field).cloned())
}

pub fn assumed() -> BTreeSet<usize> {
    HUB.with_borrow_mut(|h| std::mem::take(&mut h.assumed))
}

/// Until the next source is due.
pub fn wait() -> Option<Duration> {
    HUB.with_borrow(|h| h.entries.iter().filter(|e| e.active).filter_map(|e| e.due).min())
        .map(|d| d.saturating_duration_since(Instant::now()))
}
