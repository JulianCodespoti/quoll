//! Thousands of random actions on the desktop in use, by real keys and a real mouse, with windows of several programs.
//! It keeps an account of its own of what should be true, from the rules in AGENTS.md alone, and after every few actions
//! compares it with what Windows says: which windows are seen, on which monitor, what lies on top, and which window
//! gets a key that is pressed. Any touch of the real keyboard or mouse ends it.

use crate::moves::{chord, click, key, screens, sign, watch_for_the_user};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

type Key = isize;

// ---- the programs ----

const OPEN: u32 = WM_USER + 1;
const CLOSE: u32 = WM_USER + 2;
const ACTIVATE: u32 = WM_USER + 3;
const SMALL: u32 = WM_USER + 4;
const HIDE: u32 = WM_USER + 5;
const SHOW: u32 = WM_USER + 6;
const FILM: u32 = WM_USER + 7;
const NO_FILM: u32 = WM_USER + 8;
const RESTORE: u32 = WM_USER + 9;
const KEYS: PCWSTR = w!("Tileshell.Soak.Keys");
const LEAST: PCWSTR = w!("Tileshell.Soak.Least");
/// The style a window had before it filled the screen.
const STYLE: PCWSTR = w!("SoakStyle");
/// Every program gets it by itself when it is started by hand; here an empty input does it.
fn come(h: HWND) {
    let nudge = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: KEYEVENTF_KEYUP, ..Default::default() },
        },
    };
    unsafe {
        SendInput(&[nudge], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(h);
    }
}

fn prop(h: HWND, name: PCWSTR) -> isize {
    unsafe { GetPropW(h, name) }.0 as isize
}

unsafe extern "system" fn procedure(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let it = HWND(wp.0 as *mut _);
        // Some do it without coming forward.
        let quiet = if lp.0 == 1 { SWP_NOACTIVATE } else { SET_WINDOW_POS_FLAGS(0) };
        match m {
            // The kind: a tile, one that floats, one that opens without coming forward, a dialog of another, and one that locks it.
            OPEN => {
                let (kind, n) = (wp.0 & 15, wp.0 >> 4);
                let (x, least) = ((lp.0 & 0xffff_ffff) as i32, 0);
                let owner = if kind == 3 || kind == 4 { Some(HWND((lp.0) as *mut _)) } else { None };
                let mut at = RECT { left: x, top: 260, right: x + 760, bottom: 780 };
                if let Some(o) = owner {
                    let _ = GetWindowRect(o, &mut at);
                    at = RECT {
                        left: (at.left + at.right) / 2 - 200,
                        top: (at.top + at.bottom) / 2 - 120,
                        right: (at.left + at.right) / 2 + 200,
                        bottom: (at.top + at.bottom) / 2 + 120,
                    };
                }
                let style =
                    if kind == 1 || kind >= 3 { WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX } else { WS_OVERLAPPEDWINDOW };
                // Some programs draw their title themselves.
                let style = if n % 4 == 3 && kind == 0 {
                    WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX
                } else {
                    style
                };
                let title = HSTRING::from(format!("soaker{n:03}"));
                let h = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("TileshellSoakWindow"),
                    &title,
                    style,
                    at.left,
                    at.top,
                    at.right - at.left,
                    at.bottom - at.top,
                    owner,
                    None,
                    None,
                    None,
                )
                .unwrap_or_default();
                let _ = SetPropW(h, LEAST, Some(HANDLE(least as *mut _)));
                if let Some(o) = owner.filter(|_| kind == 4) {
                    // It has to be dealt with before its window can be used again.
                    let _ = EnableWindow(o, false);
                }
                if kind == 2 {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                } else {
                    let _ = ShowWindow(h, SW_SHOW);
                    come(h);
                }
                return LRESULT(h.0 as isize);
            }
            CLOSE => return SendMessageW(it, WM_CLOSE, None, None),
            // A window's own button to close it, which is anywhere on it here.
            WM_RBUTTONUP => return SendMessageW(h, WM_CLOSE, None, None),
            WM_CLOSE => {
                if let Ok(o) = GetWindow(h, GW_OWNER) {
                    let _ = EnableWindow(o, true);
                }
                let _ = DestroyWindow(h);
            }
            ACTIVATE => come(it),
            SMALL => drop(ShowWindow(it, SW_MINIMIZE)),
            HIDE => drop(ShowWindow(it, SW_HIDE)),
            SHOW => {
                let _ = ShowWindow(it, SW_SHOW);
                come(it);
            }
            RESTORE => {
                let _ = ShowWindow(it, SW_RESTORE);
                come(it);
            }
            FILM => {
                let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(it, MONITOR_DEFAULTTONEAREST), &mut i);
                let r = i.rcMonitor;
                let _ = SetPropW(it, STYLE, Some(HANDLE(GetWindowLongPtrW(it, GWL_STYLE) as *mut _)));
                SetWindowLongPtrW(it, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
                let _ = SetWindowPos(
                    it,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_NOZORDER | quiet,
                );
            }
            NO_FILM => {
                let mut r = RECT::default();
                let _ = GetWindowRect(it, &mut r);
                SetWindowLongPtrW(
                    it,
                    GWL_STYLE,
                    if prop(it, STYLE) != 0 { prop(it, STYLE) } else { (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize },
                );
                let _ = SetWindowPos(
                    it,
                    None,
                    r.left + 300,
                    r.top + 200,
                    900,
                    600,
                    SWP_FRAMECHANGED | SWP_NOZORDER | quiet,
                );
            }
            WM_KEYDOWN if wp.0 == VK_F24.0 as usize => {
                let _ = SetPropW(h, KEYS, Some(HANDLE((prop(h, KEYS) + 1) as *mut _)));
            }
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let hue = (h.0 as usize >> 3) as u32 % 7;
                let b = CreateSolidBrush(COLORREF(0x2a1e18 + hue * 0x0a0c06));
                FillRect(dc, &p.rcPaint, b);
                let _ = DeleteObject(b.into());
                let _ = EndPaint(h, &p);
            }
            _ => return DefWindowProcW(h, m, wp, lp),
        }
        LRESULT(0)
    }
}

/// One of the programs. It does as it is told until its master is gone.
pub fn host(n: &str) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("TileshellSoakWindow"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
        let name = HSTRING::from(format!("TileshellSoakHost{n}"));
        let _ = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TileshellSoakWindow"),
            &name,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        );
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

struct Hosts(Vec<(Child, HWND)>);

impl Hosts {
    fn start(root: &Path) -> Hosts {
        // Under different names, for the shell tells programs apart by them.
        let dir = root.join(".runtime/soak");
        let _ = std::fs::create_dir_all(&dir);
        let one = |n: usize| {
            let exe = dir.join(format!("soaker{n}.exe"));
            let _ = std::fs::copy(std::env::current_exe().unwrap(), &exe);
            // They end with the test (`Hosts::drop`).
            #[allow(clippy::zombie_processes)]
            let c = Command::new(&exe).args(["soak-host", &n.to_string()]).spawn().unwrap();
            let name = HSTRING::from(format!("TileshellSoakHost{n}"));
            let began = Instant::now();
            loop {
                if let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("TileshellSoakWindow"), &name) } {
                    return (c, h);
                }
                assert!(began.elapsed() < Duration::from_secs(8), "a program did not start");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        Hosts((0..3).map(one).collect())
    }
    fn tell(&self, n: usize, m: u32, wp: usize, lp: isize) -> isize {
        let mut out = 0;
        unsafe { SendMessageTimeoutW(self.0[n].1, m, WPARAM(wp), LPARAM(lp), SMTO_ABORTIFHUNG, 4000, Some(&mut out)) };
        out as isize
    }
}

impl Drop for Hosts {
    fn drop(&mut self) {
        for (c, _) in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

// ---- what should be ----

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum At {
    /// A monitor and one of its workspaces.
    Ws(usize, i32),
    Special(usize),
}

#[derive(Clone, Debug)]
struct Win {
    host: usize,
    title: String,
    at: At,
    float: bool,
    floated: bool,
    pinned: bool,
    small: bool,
    film: bool,
    /// The highest was used last; zero has not been used where it is.
    used: u64,
    owner: Key,
    /// It locks its owner.
    modal: bool,
}

#[derive(Clone)]
struct Should {
    active: Vec<i32>,
    former: Vec<i32>,
    special: Vec<Option<usize>>,
    here: usize,
    wins: BTreeMap<Key, Win>,
    /// Dialogs whose window is minimised. Windows takes them away and brings them back with it.
    parked: Vec<(Key, Win)>,
    clock: u64,
    /// Where somebody else's windows are. They make a workspace one that is in use.
    theirs: Vec<i32>,
}

impl Should {
    fn front(&self, m: usize) -> At {
        self.special[m].map_or(At::Ws(m, self.active[m]), At::Special)
    }
    fn seen(&self, at: At) -> Option<usize> {
        (0..self.active.len()).find(|m| self.front(*m) == at || At::Ws(*m, self.active[*m]) == at)
    }
    /// Who has the keyboard.
    fn focus(&self) -> Option<Key> {
        let front = self.front(self.here);
        self.wins
            .iter()
            .filter(|(_, w)| w.at == front && !w.small && w.used > 0)
            .max_by_key(|(_, w)| w.used)
            .map(|(k, _)| *k)
    }
    /// What follows from the rest.
    fn settle(&mut self) {
        let small: Vec<Key> = self
            .wins
            .iter()
            .filter(|(_, w)| self.wins.get(&w.owner).is_some_and(|o| o.small))
            .map(|(k, _)| *k)
            .collect();
        self.parked.extend(small.into_iter().map(|k| (k, self.wins.remove(&k).unwrap())));
        for (k, w) in std::mem::take(&mut self.parked) {
            match self.wins.get(&w.owner) {
                Some(o) if o.small => self.parked.push((k, w)),
                Some(o) => drop(self.wins.insert(k, Win { at: o.at, used: 1, pinned: false, ..w })),
                None => {}
            }
        }
        // A dialog is where its window is.
        let homes: Vec<(Key, At)> =
            self.wins.iter().filter_map(|(k, w)| Some((*k, self.wins.get(&w.owner)?.at))).collect();
        homes.into_iter().for_each(|(k, at)| self.wins.get_mut(&k).unwrap().at = at);
        for m in 0..self.special.len() {
            self.special[m] =
                self.special[m].filter(|s| self.wins.values().any(|w| w.at == At::Special(*s) && !w.small));
        }
        let active = self.active.clone();
        for w in self.wins.values_mut().filter(|w| w.pinned) {
            if let At::Ws(m, n) = w.at
                && n != active[m]
            {
                (w.at, w.used) = (At::Ws(m, active[m]), 0);
            }
        }
        // The dialog of one that is popped out goes along, and is no more in use there than that is.
        let popped: Vec<(Key, At)> = self
            .wins
            .iter()
            .filter_map(|(k, w)| Some((*k, self.wins.get(&w.owner)?.at)).filter(|(_, at)| *at != w.at))
            .collect();
        for (k, at) in popped {
            let w = self.wins.get_mut(&k).unwrap();
            (w.at, w.used) = (at, 0);
        }
        self.turn();
    }
    /// Whoever is in use was used last, also when it only took over from one that went.
    fn turn(&mut self) {
        if let Some(k) = self.focus().filter(|k| self.wins.values().any(|w| w.used > self.wins[k].used)) {
            self.uses(k);
        }
        // A dialog that locks its window answers for it.
        if let Some(k) = self.focus().and_then(|k| self.lock(k)) {
            self.uses(k);
        }
    }
    fn lock(&self, k: Key) -> Option<Key> {
        self.wins.iter().find(|(_, w)| w.owner == k && w.modal).map(|(k, _)| *k)
    }
    fn uses(&mut self, k: Key) {
        // Once a dialog closes, its window follows.
        let owner = self.wins[&k].owner;
        if self.wins.get(&owner).is_some_and(|o| !o.small) {
            self.uses(owner);
        }
        self.clock += 1;
        self.wins.get_mut(&k).unwrap().used = self.clock;
    }
    fn show(&mut self, at: At) {
        match at {
            At::Ws(m, n) => {
                if self.active[m] != n {
                    self.former[m] = self.active[m];
                }
                (self.active[m], self.special[m], self.here) = (n, None, m);
            }
            At::Special(s) => {
                self.special.iter_mut().for_each(|x| *x = x.filter(|o| *o != s));
                self.special[self.here] = Some(s);
            }
        }
        self.settle();
    }
    /// The user or a program went to a window.
    fn goes(&mut self, k: Key) {
        let at = self.wins[&k].at;
        match self.seen(at) {
            Some(m) if self.front(m) == at => self.here = m,
            _ => self.show(at),
        }
        self.uses(k);
    }
    fn occupied(&self, m: usize) -> Vec<i32> {
        (1..=10)
            .filter(|n| {
                *n == self.active[m]
                    || self.theirs.contains(&number(At::Ws(m, *n)))
                    || self.wins.values().any(|w| w.at == At::Ws(m, *n))
            })
            .collect()
    }
}

// ---- what is ----

fn hwnd(k: Key) -> HWND {
    HWND(k as *mut _)
}

fn cloaked(k: Key) -> bool {
    let mut v = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd(k), DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4) };
    v != 0
}

fn bounds(k: Key) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { DwmGetWindowAttribute(hwnd(k), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16) };
    r
}

fn overlap(a: &RECT, b: &RECT) -> bool {
    a.right.min(b.right) - a.left.max(b.left) > 3 && a.bottom.min(b.bottom) - a.top.max(b.top) > 3
}

fn middle(r: &RECT) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn root_at(x: i32, y: i32) -> Key {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }.0 as Key
}

fn order() -> Vec<Key> {
    unsafe extern "system" fn add(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            (*(out.0 as *mut Vec<Key>)).push(h.0 as Key);
            true.into()
        }
    }
    let mut v: Vec<Key> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&mut v as *mut _ as isize)) };
    v
}

/// One window as the shell sees it.
#[derive(Debug, Clone)]
struct Told {
    place: i32,
    used: u64,
    words: String,
    at: RECT,
}

struct Shell {
    host: HWND,
    file: std::path::PathBuf,
}

impl Shell {
    fn tell(&self, text: &str) {
        let d = COPYDATASTRUCT { dwData: 0, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
        unsafe {
            SendMessageTimeoutW(
                self.host,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(&d as *const _ as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            )
        };
    }
    fn text(&self) -> Option<String> {
        let _ = std::fs::remove_file(&self.file);
        self.tell(&format!("state {}", self.file.display()));
        let began = Instant::now();
        loop {
            match std::fs::read_to_string(&self.file) {
                Ok(t) if t.ends_with('\n') => return Some(t),
                _ if began.elapsed() > Duration::from_secs(3) => return None,
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }
    /// The monitor in use, the workspaces and special ones in view, the window in use, and every window.
    fn state(&self) -> Option<(usize, Vec<i32>, Vec<Option<usize>>, Key, BTreeMap<Key, Told>, Vec<i32>)> {
        let text = self.text()?;
        let (mut here, mut active, mut special, mut focus, mut wins, mut former) =
            (0, Vec::new(), Vec::new(), 0, BTreeMap::new(), Vec::new());
        let word = |l: &str, w: &str| l.split(w).nth(1).and_then(|v| v.split(' ').next()?.parse::<i32>().ok());
        for l in text.lines() {
            let mut p = l.split(' ');
            match p.next() {
                Some("monitor") => {
                    if l.ends_with(" here") {
                        here = active.len();
                    }
                    active.push(word(l, " workspace ")?);
                    former.push(word(l, " former ").unwrap_or(1));
                    special.push(if l.contains("scratch") {
                        Some(0)
                    } else if l.contains("console") {
                        Some(1)
                    } else {
                        None
                    });
                }
                Some("window") => {
                    let k: Key = p.next()?.parse().ok()?;
                    let place = l.split(" place ").nth(1)?.split(' ').next()?.parse().ok()?;
                    let (words, at) = l.rsplit_once(" at ")?;
                    let n: Vec<i32> = at.split(' ').filter_map(|v| v.parse().ok()).collect();
                    let words = words.split(" place ").nth(1)?.to_string();
                    if words.contains(" focused") {
                        focus = k;
                    }
                    wins.insert(
                        k,
                        Told {
                            place,
                            used: word(l, " used ").unwrap_or(0) as u64,
                            words,
                            at: RECT { left: n[0], top: n[1], right: n[0] + n[2], bottom: n[1] + n[3] },
                        },
                    );
                }
                _ => {}
            }
        }
        Some((here, active, special, focus, wins, former))
    }
}

fn number(at: At) -> i32 {
    match at {
        At::Ws(m, n) => m as i32 * 100 + n,
        At::Special(s) => 900_000 + s as i32,
    }
}

// ---- the test ----

struct Dice(Cell<u64>);

impl Dice {
    fn roll(&self, n: usize) -> usize {
        let mut x = self.0.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0.set(x);
        (x >> 11) as usize % n.max(1)
    }
}

/// Where the pointer has been.
static WAY: std::sync::Mutex<std::collections::VecDeque<(Instant, i32, i32)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

struct Test {
    hosts: Hosts,
    shell: Shell,
    areas: Vec<RECT>,
    s: Should,
    dice: Dice,
    count: usize,
    log: Vec<String>,
    past: std::collections::VecDeque<String>,
    /// Where the pointer has to stay, for nobody moves it and no shortcut takes it along.
    rests: Option<(i32, i32)>,
    /// What went wrong on the way.
    slips: Vec<String>,
    /// Where windows floated on their monitor when they last went into the layout. They have to come back there.
    floats: BTreeMap<Key, RECT>,
}

const ALT: VIRTUAL_KEY = VK_MENU;
const WIN: VIRTUAL_KEY = VK_LWIN;

impl Test {
    fn press(&self, mods: &[VIRTUAL_KEY], k: VIRTUAL_KEY) {
        chord(mods, k);
    }

    fn digit(n: i32) -> VIRTUAL_KEY {
        VIRTUAL_KEY(b'0' as u16 + n as u16)
    }

    fn letter(c: char) -> VIRTUAL_KEY {
        VIRTUAL_KEY(c as u16)
    }

    fn told(&mut self, what: String) {
        self.count += 1;
        self.log.push(what);
        self.s.turn();
    }

    fn point(&self, x: i32, y: i32) {
        // In steps, as a hand moves it; Windows gives the keyboard to what the pointer moves over.
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        if (p.x, p.y) == (x, y) {
            // A hand never moves it by nothing.
            p.x += 4;
            let _ = unsafe { SetCursorPos(p.x, p.y) };
            click(MOUSEEVENTF_MOVE);
            std::thread::sleep(Duration::from_millis(20));
        }
        // The way there leads over other windows, and who gets the keyboard on it is a matter of time. So it is short.
        if (p.x - x).abs() + (p.y - y).abs() > 40 {
            (p.x, p.y) = (x - 12, y);
        }
        for i in 1..=4 {
            let _ = unsafe { SetCursorPos(p.x + (x - p.x) * i / 4, p.y + (y - p.y) * i / 4) };
            std::thread::sleep(Duration::from_millis(3));
        }
        click(MOUSEEVENTF_MOVE);
        std::thread::sleep(Duration::from_millis(12));
    }

    /// A point where a window can really be seen.
    fn spot(&self, k: Key) -> Option<(i32, i32)> {
        // While pictures of the windows move, the eye does not see where the real ones are. Where they lie over each other
        // that makes a difference.
        if self.s.wins.values().any(|w| w.float && !w.small && self.s.seen(w.at).is_some()) {
            std::thread::sleep(Duration::from_millis(520));
        }
        let r = bounds(k);
        for (a, b) in [(50, 50), (25, 30), (75, 70), (75, 30), (25, 70), (50, 85), (10, 50), (90, 50)] {
            let (x, y) = (r.left + (r.right - r.left) * a / 100, r.top + (r.bottom - r.top) * b / 100);
            if root_at(x, y) == k {
                return Some((x, y));
            }
        }
        None
    }

    fn open(&mut self, kind: usize) {
        let host = self.dice.roll(3);
        let title = self.s.clock as usize % 1000;
        let here = self.areas[self.s.here];
        let focus = self.s.focus();
        let owner = focus.filter(|k| self.s.wins[k].host == host && !self.s.wins[k].film && self.s.wins[k].owner == 0);
        let kind = if kind >= 3 && owner.is_none() { 1 } else { kind };
        let lp = if kind >= 3 { owner.unwrap() } else { (here.left + 200 + self.dice.roll(900) as i32) as isize };
        let k = self.hosts.tell(host, OPEN, title << 4 | kind, lp & if kind >= 3 { !0 } else { 0xffff_ffff });
        let at = self.s.front(self.s.here);
        self.s.clock += 1;
        self.s.wins.insert(
            k,
            Win {
                host,
                title: format!("soaker{title:03}"),
                at,
                float: matches!(kind, 1 | 3 | 4),
                floated: false,
                pinned: false,
                small: false,
                film: false,
                used: self.s.clock,
                owner: if kind >= 3 { owner.unwrap() } else { 0 },
                modal: kind == 4,
            },
        );
        if kind == 2 && focus.is_some() {
            // It did not come forward, so whatever was used before comes before it.
            self.s.wins.get_mut(&k).unwrap().used = 1;
        }
        self.told(format!(
            "a program opens {} {k}",
            ["a window", "a floating window", "a window behind", "a dialog", "a dialog that locks its window"][kind]
        ));
    }

    fn remove(&mut self, k: Key) {
        let own: Vec<Key> = self.s.wins.iter().filter(|(_, w)| w.owner == k).map(|(k, _)| *k).collect();
        own.iter().chain([&k]).for_each(|k| drop(self.s.wins.remove(k)));
        self.s.settle();
    }

    /// Does one thing. True when it has to be looked at before the next: its outcome is up to the layout, or it reaches the
    /// shell by another way than the keys.
    fn act(&mut self) -> bool {
        let at = pointer();
        let first = self.log.is_empty();
        let done = self.one();
        // What programs do and what closes a window leaves the pointer alone.
        let calm = |l: &String| {
            ["a program ", "close ", "minimise "].iter().any(|w| l.starts_with(w))
                || ["closes", "comes forward", "minimises itself", "restores itself"].iter().any(|w| l.ends_with(w))
        };
        self.rests = (first && self.log.len() == 1 && self.log.iter().all(calm)).then_some(at);
        done
    }

    fn one(&mut self) -> bool {
        let focus = self.s.focus();
        let n = 1 + self.dice.roll(4) as i32;
        let here = self.s.here;
        let tile = focus.filter(|k| !self.s.wins[k].film);
        let keep = tile.filter(|k| !self.s.wins[k].pinned && self.s.wins[k].owner == 0);
        // `OFTEN=95` makes one kind of action every third, to try what is new.
        let often = std::env::var("OFTEN").ok().and_then(|o| o.parse().ok()).filter(|_| self.dice.roll(3) == 0);
        let what = often.unwrap_or_else(|| self.dice.roll(100));
        match what {
            _ if self.s.wins.len() < 2 || self.s.wins.len() < 9 && what < 9 => {
                let kind = [0, 0, 0, 0, 1, 1, 2, 3, 4][self.dice.roll(9)];
                self.open(kind);
                return true;
            }
            9..=24 => {
                self.press(&[ALT], Self::digit(n));
                if self.s.front(here) != At::Ws(here, n) {
                    self.s.show(At::Ws(here, n));
                }
                self.told(format!("workspace {n}"));
            }
            25..=30 => {
                let used = self.s.occupied(here);
                let i = used.iter().position(|s| *s == self.s.active[here]).unwrap();
                let (to, k, mods, name): (i32, _, &[VIRTUAL_KEY], _) = match self.dice.roll(3) {
                    0 => (used[(i + 1) % used.len()], VK_TAB, &[ALT], "next workspace"),
                    1 => (used[(i + used.len() - 1) % used.len()], VK_TAB, &[ALT, VK_SHIFT], "previous workspace"),
                    _ => (self.s.former[here], VK_TAB, &[ALT, VK_CONTROL], "former workspace"),
                };
                self.press(mods, k);
                self.s.show(At::Ws(here, to));
                self.told(format!("{name} ({to})"));
            }
            31..=37 => {
                let Some(k) = keep else { return false };
                let follow = self.dice.roll(2) == 0;
                self.press(if follow { &[ALT, VK_SHIFT] } else { &[ALT, WIN, VK_SHIFT] }, Self::digit(n));
                if self.s.wins[&k].at != At::Ws(here, n) {
                    let w = self.s.wins.get_mut(&k).unwrap();
                    w.at = At::Ws(here, n);
                    let own: Vec<Key> = self.s.wins.iter().filter(|(_, w)| w.owner == k).map(|(k, _)| *k).collect();
                    own.into_iter().for_each(|k| self.s.uses(k));
                    self.s.settle();
                    self.s.uses(k);
                    if follow {
                        self.s.show(At::Ws(here, n));
                    }
                }
                self.told(format!("{} {k} to workspace {n}", if follow { "take" } else { "send" }));
            }
            38..=42 => {
                self.press(&[WIN, VK_CONTROL], VK_TAB);
                self.s.here = (here + 1) % self.areas.len();
                self.told("next monitor".into());
            }
            43..=47 => {
                let s = self.dice.roll(2);
                self.press(&[ALT], if s == 0 { Self::letter('S') } else { VK_OEM_3 });
                if self.s.special[here] == Some(s) {
                    self.s.special[here] = None;
                } else if self.s.wins.values().any(|w| w.at == At::Special(s) && !w.small) {
                    self.s.show(At::Special(s));
                }
                self.told(["scratchpad", "console"][s].into());
            }
            48..=50 => {
                let Some(k) = keep else { return false };
                let s = self.dice.roll(2);
                if s == 0 {
                    self.press(&[ALT, WIN], Self::letter('S'));
                } else {
                    self.press(&[ALT, VK_SHIFT], VK_OEM_3);
                }
                self.s.wins.get_mut(&k).unwrap().at = At::Special(s);
                self.s.settle();
                self.told(format!("put {k} into the {}", ["scratchpad", "console"][s]));
            }
            51..=54 => {
                let Some(k) = keep else { return false };
                let first = self.log.is_empty();
                let place = |t: &Test| {
                    let r = bounds(k);
                    let (x, y) = middle(&r);
                    let a = t.areas.iter().find(|a| inside(a, x, y))?;
                    // One that fills the screen for now says nothing about it.
                    (r.right - r.left < (a.right - a.left) * 8 / 10).then_some(RECT {
                        left: r.left - a.left,
                        top: r.top - a.top,
                        right: r.right - a.left,
                        bottom: r.bottom - a.top,
                    })
                };
                if first && self.s.wins[&k].float {
                    match place(self) {
                        Some(r) => drop(self.floats.insert(k, r)),
                        None => drop(self.floats.remove(&k)),
                    }
                }
                self.press(&[ALT], Self::letter('T'));
                let w = self.s.wins.get_mut(&k).unwrap();
                w.float = !w.float;
                let floats = w.float;
                self.told(format!("float or tile {k}"));
                if first && floats && self.floats.contains_key(&k) {
                    std::thread::sleep(Duration::from_millis(700));
                    let was = self.floats[&k];
                    if let Some(r) = place(self).filter(|r| {
                        [r.left - was.left, r.top - was.top, r.right - was.right, r.bottom - was.bottom]
                            .iter()
                            .any(|d| d.abs() > 2)
                    }) {
                        self.slips.push(format!("{k} floated at {was:?} and now at {r:?}"));
                    }
                    return true;
                }
                // More of them in one burst, and nobody saw where it was.
                if !first {
                    self.floats.remove(&k);
                }
            }
            55..=57 => {
                let Some(k) = tile else { return false };
                let (c, mods): (_, &[VIRTUAL_KEY]) =
                    if self.dice.roll(2) == 0 { ('F', &[ALT]) } else { ('F', &[ALT, WIN]) };
                self.press(mods, Self::letter(c));
                self.told(format!("{} {k}", if mods.len() == 1 { "full screen" } else { "fill the workspace" }));
            }
            58..=59 => {
                let Some(k) = tile.filter(|k| self.s.wins[k].owner == 0 && matches!(self.s.wins[k].at, At::Ws(..)))
                else {
                    return false;
                };
                self.press(&[ALT], Self::letter('O'));
                let w = self.s.wins.get_mut(&k).unwrap();
                // Popped back in, it floats if it did before.
                w.pinned = !w.pinned;
                (w.float, w.floated) = if w.pinned { (true, w.float) } else { (w.floated, false) };
                self.told(format!("pop {k} out or in"));
            }
            60..=63 => {
                let Some(k) = focus.filter(|k| !self.s.wins[k].pinned && self.s.wins[k].owner == 0) else {
                    return false;
                };
                self.press(&[ALT], Self::letter('M'));
                self.s.wins.get_mut(&k).unwrap().small = true;
                self.s.settle();
                self.told(format!("minimise {k}"));
                return self.s.wins.values().any(|w| w.owner == k);
            }
            64..=68 => {
                let Some(k) = focus else { return false };
                // It may be on its way to another place, and whatever lies there by now would be closed instead.
                if !self.log.is_empty() {
                    std::thread::sleep(Duration::from_millis(520));
                }
                if let Some((x, y)) = self.spot(k).filter(|_| self.dice.roll(3) == 0 && self.s.lock(k).is_none()) {
                    self.point(x, y);
                    self.s.goes(k);
                    click(MOUSEEVENTF_RIGHTDOWN);
                    std::thread::sleep(Duration::from_millis(20));
                    click(MOUSEEVENTF_RIGHTUP);
                    self.remove(k);
                    self.told(format!("click on the button of {k} to close it"));
                    return true;
                }
                self.press(&[ALT], Self::letter(if self.dice.roll(2) == 0 { 'W' } else { 'Q' }));
                self.remove(k);
                self.told(format!("close {k}"));
                return true;
            }
            69..=75 => {
                // Something of the shell's opens and closes again.
                let (name, mods, k): (_, &[VIRTUAL_KEY], _) = [
                    ("search", &[ALT] as &[VIRTUAL_KEY], VK_SPACE),
                    ("clipboard", &[WIN], Self::letter('V')),
                    ("emoji", &[WIN], VK_OEM_PERIOD),
                    ("overview", &[ALT], Self::letter('E')),
                    ("control centre", &[ALT], VK_ESCAPE),
                    ("sound", &[ALT, VK_CONTROL], Self::letter('A')),
                    ("notifications", &[WIN], Self::letter('N')),
                ][self.dice.roll(7)];
                self.press(mods, k);
                std::thread::sleep(Duration::from_millis([0, 15, 60, 250][self.dice.roll(4)]));
                if name == "search" && self.dice.roll(2) == 0 {
                    for c in ['Z', 'Q'] {
                        self.press(&[], Self::letter(c));
                    }
                }
                // The hand moves the mouse meanwhile, and rests again. It means nothing for the windows below.
                let front = unsafe { GetForegroundWindow() };
                let shows = || class(front).starts_with("Tileshell") && !self.s.wins.contains_key(&(front.0 as Key));
                if self.dice.roll(4) == 0 && shows() {
                    let (x, y) = pointer();
                    self.point(x + 9, y + 3);
                    std::thread::sleep(Duration::from_millis(60));
                }
                // Another one on top of it, now and then.
                if self.dice.roll(4) == 0 {
                    self.press(&[ALT], VK_SPACE);
                    std::thread::sleep(Duration::from_millis(40));
                    if name == "search" {
                        self.told("search, twice".into());
                        return false;
                    }
                }
                // A program comes forward meanwhile. That does not end what the user is typing.
                let others: Vec<Key> = self
                    .s
                    .wins
                    .iter()
                    .filter(|(_, w)| !w.small && self.s.seen(w.at).is_some())
                    .map(|(k, _)| *k)
                    .collect();
                let mut p = POINT::default();
                let _ = unsafe { GetCursorPos(&mut p) };
                let k = others
                    .get(self.dice.roll(others.len()))
                    .copied()
                    .filter(|k| root_at(p.x, p.y) != *k && self.dice.roll(3) == 0);
                if k.is_some() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                // The overview does not open over a film.
                let open = name != "overview"
                    || class(unsafe { GetForegroundWindow() }).starts_with("Tileshell")
                        && !self.s.wins.contains_key(&(unsafe { GetForegroundWindow() }.0 as Key));
                if let Some(k) = k.filter(|_| open) {
                    self.hosts.tell(self.s.wins[&k].host, ACTIVATE, k as usize, 0);
                    std::thread::sleep(Duration::from_millis(150));
                    let front = unsafe { GetForegroundWindow() };
                    if !class(front).starts_with("Tileshell") || class(front) == "TileshellSoakWindow" {
                        self.slips
                            .push(format!("keyboard: with {:?} while {name} is open and {k} comes forward", front.0));
                    }
                    self.press(&[], VK_ESCAPE);
                    self.told(format!("{name}, {k} comes forward, and back"));
                    return false;
                }
                // The user clicks elsewhere, which ends it.
                let k = others
                    .get(self.dice.roll(others.len()))
                    .copied()
                    .filter(|_| name != "overview" && self.dice.roll(3) == 0);
                if k.is_some() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if let Some((k, (x, y))) = k.and_then(|k| Some((k, self.spot(k)?))) {
                    self.point(x, y);
                    click(MOUSEEVENTF_LEFTDOWN);
                    std::thread::sleep(Duration::from_millis(15));
                    click(MOUSEEVENTF_LEFTUP);
                    self.s.goes(k);
                    self.told(format!("{name}, and click on {k}"));
                    return true;
                }
                self.press(&[], VK_ESCAPE);
                self.told(format!("{name} and back"));
            }
            76..=78 => {
                // A window is found by its name, also when it is minimised or elsewhere.
                let all: Vec<Key> = self.s.wins.iter().filter(|(_, w)| w.owner == 0).map(|(k, _)| *k).collect();
                if all.is_empty() {
                    return false;
                }
                let k = all[self.dice.roll(all.len())];
                if self.s.wins.iter().any(|(o, w)| *o != k && w.title == self.s.wins[&k].title) {
                    return false;
                }
                self.press(&[ALT], VK_SPACE);
                std::thread::sleep(Duration::from_millis(60));
                for c in self.s.wins[&k].title.clone().chars() {
                    self.press(&[], Self::letter(c.to_ascii_uppercase()));
                }
                std::thread::sleep(Duration::from_millis(30));
                self.press(&[], VK_RETURN);
                self.back(k);
                self.told(format!("search for {k}"));
                return true;
            }
            79..=84 => {
                let seen: Vec<Key> = self
                    .s
                    .wins
                    .iter()
                    .filter(|(_, w)| !w.small && self.s.seen(w.at).is_some())
                    .map(|(k, _)| *k)
                    .collect();
                if seen.is_empty() || !self.log.is_empty() {
                    return false;
                }
                let k = seen[self.dice.roll(seen.len())];
                let Some((x, y)) = self.spot(k) else { return false };
                self.point(x, y);
                let clicks = self.dice.roll(2) == 0;
                if clicks {
                    click(MOUSEEVENTF_LEFTDOWN);
                    std::thread::sleep(Duration::from_millis(20));
                    click(MOUSEEVENTF_LEFTUP);
                }
                // What lies below the scratchpad is in use only when it is clicked.
                let at = self.s.wins[&k].at;
                if clicks || self.s.seen(at).is_some_and(|m| self.s.front(m) == at) {
                    self.s.goes(k);
                } else {
                    // But the monitor the hand comes to is.
                    self.s.here = self.s.seen(at).unwrap();
                }
                self.told(format!("{} {k}", if clicks { "click on" } else { "point at" }));
                return true;
            }
            85..=86 => {
                // The bare desktop of a monitor that has nothing to show.
                let m = self.dice.roll(self.areas.len());
                let front = self.s.front(m);
                if !self.log.is_empty()
                    || self.s.wins.values().any(|w| w.at == front && !w.small)
                    || self.s.special[m].is_some()
                {
                    return false;
                }
                let (x, y) = middle(&self.areas[m]);
                if !matches!(class(hwnd(root_at(x, y + 200))).as_str(), "Progman" | "WorkerW") {
                    return false;
                }
                self.point(x, y + 200);
                click(MOUSEEVENTF_LEFTDOWN);
                std::thread::sleep(Duration::from_millis(20));
                click(MOUSEEVENTF_LEFTUP);
                self.s.here = m;
                self.told(format!("click on the desktop of monitor {}", m + 1));
                return true;
            }
            87..=89 if self.log.is_empty() && self.dice.roll(3) == 0 => {
                // The gap between two windows is dragged with the bare mouse. Both change, and nobody loses anything by it.
                let on = |r: &RECT| self.areas.iter().position(|a| inside(a, middle(r).0, middle(r).1)) == Some(here);
                let all: Vec<RECT> = self
                    .s
                    .wins
                    .iter()
                    .filter(|(_, w)| !w.small && self.s.seen(w.at).is_some())
                    .map(|(k, _)| bounds(*k))
                    .filter(on)
                    .collect();
                let gaps =
                    all.iter().flat_map(|r| [(r.right + 8, middle(r).1, true), (middle(r).0, r.bottom + 8, false)]);
                let gaps: Vec<(i32, i32, bool)> =
                    gaps.filter(|(x, y, _)| class(hwnd(root_at(*x, *y))).starts_with("TileshellSeam")).collect();
                if gaps.is_empty() {
                    return false;
                }
                let (x, y, across) = gaps[self.dice.roll(gaps.len())];
                let far = (40 + self.dice.roll(300) as i32) * if self.dice.roll(2) == 0 { 1 } else { -1 };
                // Straight into the gap: on the way there the hand would come to one of the windows.
                let _ = unsafe { SetCursorPos(x, y) };
                click(MOUSEEVENTF_MOVE);
                std::thread::sleep(Duration::from_millis(30));
                click(MOUSEEVENTF_LEFTDOWN);
                for i in 1..=12 {
                    let _ = unsafe {
                        SetCursorPos(
                            x + if across { far * i / 12 } else { 0 },
                            y + if across { 0 } else { far * i / 12 },
                        )
                    };
                    click(MOUSEEVENTF_MOVE);
                    std::thread::sleep(Duration::from_millis(8));
                }
                click(MOUSEEVENTF_LEFTUP);
                self.told(format!("drag the gap at {x} {y} by {far}"));
                return true;
            }
            87..=89 => {
                // A window goes over to where the hand lets go of it.
                let seen: Vec<Key> = self
                    .s
                    .wins
                    .iter()
                    .filter(|(_, w)| {
                        !w.small
                            && !w.pinned
                            && !w.film
                            && (w.owner == 0 || w.float)
                            && matches!(w.at, At::Ws(..))
                            && self.s.seen(w.at).is_some()
                    })
                    .map(|(k, _)| *k)
                    .collect();
                if seen.is_empty() || !self.log.is_empty() || self.s.special.iter().any(Option::is_some) {
                    return false;
                }
                let k = seen[self.dice.roll(seen.len())];
                // One that fills the screen cannot be taken hold of.
                if self.shell.state().is_none_or(|s| s.4.get(&k).is_none_or(|t| t.words.contains(" Screen"))) {
                    return false;
                }
                let Some((x, y)) = self.spot(k) else { return false };
                let m = self.dice.roll(self.areas.len());
                let a = self.areas[m];
                let (tx, ty) = (a.left + 300 + self.dice.roll(1900) as i32, a.top + 250 + self.dice.roll(900) as i32);
                // By its title as well, with the bare mouse, where Windows itself moves it.
                let r = bounds(k);
                let title = ((r.left + r.right) / 2, r.top + 14);
                let caption =
                    WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd(k), GWL_STYLE) } as u32).contains(WS_CAPTION);
                let bare =
                    caption && self.s.lock(k).is_none() && root_at(title.0, title.1) == k && self.dice.roll(2) == 0;
                let (x, y) = if bare { title } else { (x, y) };
                self.point(x, y);
                if !bare {
                    key(ALT, false);
                }
                std::thread::sleep(Duration::from_millis(30));
                click(MOUSEEVENTF_LEFTDOWN);
                // Quickly, or as slowly as a hand that takes its time.
                let (n, pause) =
                    if self.dice.roll(3) == 0 { (((tx - x).abs().max((ty - y).abs()) / 5).max(1), 1) } else { (12, 8) };
                // Another workspace on the way there, and the window comes along.
                let to = 1 + self.dice.roll(4) as i32;
                let goes = !bare
                    && self.dice.roll(3) == 0
                    && self.s.wins[&k].owner == 0
                    && matches!(self.s.wins[&k].at, At::Ws(..));
                let on = goes.then_some(to);
                for i in 1..=n {
                    if let Some(s) = on.filter(|_| i == n / 2) {
                        self.press(&[], Self::digit(s));
                    }
                    let _ = unsafe { SetCursorPos(x + (tx - x) * i / n, y + (ty - y) * i / n) };
                    click(MOUSEEVENTF_MOVE);
                    std::thread::sleep(Duration::from_millis(pause));
                }
                click(MOUSEEVENTF_LEFTUP);
                if !bare {
                    key(ALT, true);
                }
                self.s.goes(k);
                if let Some(s) = on {
                    let at = At::Ws(self.s.here, s);
                    if self.s.front(self.s.here) != at {
                        self.s.wins.get_mut(&k).unwrap().at = at;
                        self.s.show(at);
                        self.s.uses(k);
                    }
                }
                self.told(format!(
                    "drag {k}{}{} to monitor {}",
                    if bare { " by its title" } else { "" },
                    on.map_or(String::new(), |s| format!(" over workspace {s}")),
                    m + 1
                ));
                // A floating window belongs to where most of it lies, which only the outcome says.
                if self.s.wins.contains_key(&self.s.wins[&k].owner) {
                    // A dialog stays with its window, wherever it lies.
                    return true;
                }
                self.s.wins.get_mut(&k).unwrap().at =
                    if self.s.wins[&k].float { self.wait_for_place(k) } else { self.s.front(m) };
                let at = self.s.wins[&k].at;
                self.s.here = self.s.seen(at).unwrap_or(m);
                self.s.settle();
                return true;
            }
            90..=92 => {
                // The outcome is up to the layout. The window in use stays the same, or it is one beside it.
                if !self.log.is_empty() {
                    return false;
                }
                let side = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN][self.dice.roll(4)];
                // Before it, for a window that fills the screen gets its own size back when another is used.
                let from = focus.map_or(middle(&self.areas[self.s.here]), |k| middle(&bounds(k)));
                self.press(&[ALT], side);
                self.told(format!("focus towards {side:?}"));
                self.adopt_focus(side, focus, from);
                return true;
            }
            94 => {
                // Several tiles share a place behind tabs. Whom a window joins is up to the layout; who has the keyboard is not.
                let Some(k) = keep.filter(|k| {
                    !self.s.wins[k].float && matches!(self.s.wins[k].at, At::Ws(..)) && self.log.is_empty()
                }) else {
                    return false;
                };
                std::thread::sleep(Duration::from_millis(40));
                let mut other = true;
                let what = match self.dice.roll(8) {
                    0..=2 => {
                        self.press(&[ALT, WIN], [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN][self.dice.roll(4)]);
                        other = false;
                        "joins a group"
                    }
                    3 => {
                        self.press(&[ALT, WIN], VK_TAB);
                        "gives way to the next of its group"
                    }
                    4 => {
                        self.press(&[ALT, WIN, VK_SHIFT], VK_TAB);
                        "gives way to the one before it in its group"
                    }
                    5 => {
                        self.press(&[ALT, WIN], Self::digit(1 + self.dice.roll(3) as i32));
                        "gives way to one of its group by number"
                    }
                    6 => {
                        // The tabs lie right above it.
                        std::thread::sleep(Duration::from_millis(520));
                        let r = bounds(k);
                        let (x, y) =
                            (r.left + 20 + self.dice.roll((r.right - r.left - 40).max(1) as usize) as i32, r.top - 14);
                        // Not the bar, which lies there when it has none.
                        let strip = bounds(root_at(x, y));
                        if class(hwnd(root_at(x, y))) != "Tileshell"
                            || (strip.left - r.left).abs() + (strip.right - r.right).abs() > 4
                        {
                            return false;
                        }
                        let _ = unsafe { SetCursorPos(x, y) };
                        click(MOUSEEVENTF_MOVE);
                        std::thread::sleep(Duration::from_millis(30));
                        click(MOUSEEVENTF_LEFTDOWN);
                        std::thread::sleep(Duration::from_millis(20));
                        click(MOUSEEVENTF_LEFTUP);
                        "has its tabs clicked"
                    }
                    _ => {
                        let alone = self.dice.roll(2) == 0;
                        self.press(if alone { &[ALT, WIN] } else { &[ALT] }, Self::letter('G'));
                        other = false;
                        if alone { "leaves its group" } else { "starts or ends a group" }
                    }
                };
                self.told(format!("{k} {what}"));
                if other {
                    std::thread::sleep(Duration::from_millis(60));
                    if let Some((.., now, told, _)) = self.shell.state() {
                        let place = |k: &Key| told.get(k).map(|t| (t.place, t.at.left, t.at.top));
                        if now != k && self.s.wins.contains_key(&now) && place(&now) == place(&k) {
                            self.s.uses(now);
                        }
                    }
                }
                return true;
            }
            93 => {
                let Some(k) = tile else { return false };
                match self.dice.roll(3) {
                    0 => self.press(&[ALT], Self::letter('J')),
                    1 => self.press(&[ALT, VK_CONTROL], VK_OEM_PLUS),
                    _ => self.press(&[ALT, VK_CONTROL], VK_OEM_MINUS),
                }
                self.told(format!("turn or size {k}"));
            }
            100 => {
                // Only by `OFTEN=100`: a monitor is switched off for real and comes back. Everything has to lie right meanwhile,
                // and be as before afterwards.
                if !self.log.is_empty() || self.areas.len() < 2 {
                    return false;
                }
                let lay = pointer();
                let said = Command::new("tileshell.exe")
                    .arg("screens")
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                let names: Vec<&str> = said.lines().filter_map(|l| l.split("  ").next()).collect();
                let Some(one) = names.get(self.dice.roll(names.len().max(1))) else { return false };
                let screens = |what: &[&str]| drop(Command::new("tileshell.exe").arg("screens").args(what).output());
                screens(&["only", one]);
                std::thread::sleep(Duration::from_millis(3500));
                if let Some(s) = self.shell.state() {
                    for (k, t) in s.4.iter().filter(|(k, t)| {
                        self.s.wins.contains_key(k)
                            && !t.words.contains(" hidden")
                            && !t.words.contains(" small")
                            && !t.words.contains(" Own")
                    }) {
                        let b = bounds(*k);
                        let far = (b.left - t.at.left)
                            .abs()
                            .max((b.top - t.at.top).abs())
                            .max((b.right - t.at.right).abs())
                            .max((b.bottom - t.at.bottom).abs());
                        if far > 2 && !cloaked(*k) {
                            self.slips.push(format!(
                                "with one monitor: {k} is {far} px from where the shell has it: {b:?}, {:?}{}",
                                t.at, t.words
                            ));
                        }
                    }
                }
                screens(&["all"]);
                std::thread::sleep(Duration::from_millis(4500));
                let _ = unsafe { SetCursorPos(lay.0, lay.1) };
                self.told(format!("only {one} stays, and the other comes back"));
                return true;
            }
            95 if self.log.is_empty() && self.dice.roll(2) == 0 => {
                // A game is ready while the user is elsewhere, and covers its monitor. Then the user comes to it.
                let all: Vec<Key> = self
                    .s
                    .wins
                    .iter()
                    .filter(|(k, w)| {
                        Some(**k) != focus
                            && !w.film
                            && !w.float
                            && !w.small
                            && w.owner == 0
                            && matches!(w.at, At::Ws(..))
                            && self.s.seen(w.at).is_some()
                    })
                    .map(|(k, _)| *k)
                    .collect();
                let busy = self.s.special.iter().any(Option::is_some)
                    || self.s.wins.values().any(|w| w.film && self.s.seen(w.at).is_some());
                if all.is_empty() || busy {
                    return false;
                }
                let k = all[self.dice.roll(all.len())];
                if self.s.wins.values().any(|w| w.owner == k) {
                    return false;
                }
                // Not while windows still glide: the hand could only come to rest where the window is not yet known to be.
                std::thread::sleep(Duration::from_millis(600));
                self.hosts.tell(self.s.wins[&k].host, FILM, k as usize, 1);
                std::thread::sleep(Duration::from_millis(150));
                let Some((x, y)) = self.spot(k) else {
                    self.hosts.tell(self.s.wins[&k].host, NO_FILM, k as usize, 1);
                    return false;
                };
                self.point(x, y);
                self.s.goes(k);
                self.s.wins.get_mut(&k).unwrap().film = true;
                self.told(format!("{k} covers its monitor by itself, and the hand comes to it"));
                return true;
            }
            95 => {
                // Covers its monitor by itself, as a film does, or stops doing so.
                let Some(k) = focus.filter(|k| {
                    let w = &self.s.wins[k];
                    w.film || !w.float && w.owner == 0 && matches!(w.at, At::Ws(..))
                }) else {
                    return false;
                };
                if !self.log.is_empty() {
                    return false;
                }
                let film = !self.s.wins[&k].film;
                self.hosts.tell(self.s.wins[&k].host, if film { FILM } else { NO_FILM }, k as usize, 0);
                self.s.wins.get_mut(&k).unwrap().film = film;
                self.told(format!("{k} {} its monitor by itself", if film { "covers" } else { "no longer covers" }));
                return true;
            }
            _ => {
                // Programs do as they like.
                let all: Vec<Key> = self.s.wins.iter().filter(|(_, w)| w.owner == 0).map(|(k, _)| *k).collect();
                if all.is_empty() {
                    return false;
                }
                let k = all[self.dice.roll(all.len())];
                let w = self.s.wins[&k].clone();
                let (what, m) = match self.dice.roll(6) {
                    0 | 1 => ("closes", CLOSE),
                    2 if !w.small && self.s.lock(k).is_none() => ("comes forward", ACTIVATE),
                    3 if !w.small && !w.pinned => ("minimises itself", SMALL),
                    4 if !w.small
                        && !w.pinned
                        && !w.film
                        && !self.s.wins.values().any(|o| o.owner == k)
                        && !(w.float && matches!(w.at, At::Special(_))) =>
                    {
                        ("goes to the tray and comes back", HIDE)
                    }
                    5 if w.small => ("restores itself", RESTORE),
                    _ => return false,
                };
                std::thread::sleep(Duration::from_millis(90));
                self.hosts.tell(w.host, m, k as usize, 0);
                match m {
                    CLOSE => self.remove(k),
                    ACTIVATE => self.s.goes(k),
                    SMALL => {
                        self.s.wins.get_mut(&k).unwrap().small = true;
                        self.s.settle();
                    }
                    RESTORE => self.back(k),
                    _ => {
                        let gone = self.s.wins.remove(&k).unwrap();
                        self.s.settle();
                        std::thread::sleep(Duration::from_millis(250));
                        self.hosts.tell(w.host, SHOW, k as usize, 0);
                        // What floats comes back where it was, and the user goes to it.
                        let at = match gone.at {
                            At::Ws(m, _) if gone.float => self.s.front(m),
                            _ => self.s.front(self.s.here),
                        };
                        self.s.here = self.s.seen(at).unwrap_or(self.s.here);
                        self.s.wins.insert(k, Win { at, pinned: false, ..gone });
                        self.s.uses(k);
                    }
                }
                self.told(format!("{k} {what}"));
                return true;
            }
        }
        false
    }

    /// A window is wanted: a minimised one comes to where the user is, any other is gone to.
    fn back(&mut self, k: Key) {
        if self.s.wins[&k].small {
            // What covers a monitor comes back on that one.
            let m = match self.s.wins[&k].at {
                At::Ws(m, _) if self.s.wins[&k].film => m,
                _ => self.s.here,
            };
            let at = self.s.front(m);
            let w = self.s.wins.get_mut(&k).unwrap();
            (w.small, w.at) = (false, at);
            self.s.settle();
        }
        self.s.goes(k);
    }

    fn wait_for_place(&self, k: Key) -> At {
        std::thread::sleep(Duration::from_millis(120));
        let r = bounds(k);
        let (x, y) = middle(&r);
        let m = self.areas.iter().position(|a| inside(a, x, y)).unwrap_or(self.s.here);
        self.s.front(m)
    }

    fn adopt_focus(&mut self, side: VIRTUAL_KEY, was: Option<Key>, from: (i32, i32)) {
        std::thread::sleep(Duration::from_millis(60));
        let Some((here, _, _, now, ..)) = self.shell.state() else { return };
        let to = |a: (i32, i32), b: (i32, i32)| match side {
            VK_LEFT => b.0 < a.0,
            VK_RIGHT => b.0 > a.0,
            VK_UP => b.1 < a.1,
            _ => b.1 > a.1,
        };
        if here != self.s.here && to(middle(&self.areas[self.s.here]), middle(&self.areas[here])) {
            self.s.here = here;
            // One that is popped out there may be the nearest.
            if self.s.wins.get(&now).is_some_and(|w| w.pinned && w.at == self.s.front(here)) {
                self.s.uses(now);
            }
        } else if self.s.wins.get(&now).is_some_and(|w| w.at == self.s.front(self.s.here))
            && Some(now) != was
            && to(
                from,
                middle(&bounds(
                    self.s
                        .wins
                        .get(&now)
                        .map(|w| w.owner)
                        .filter(|o| self.s.wins.contains_key(o) && self.s.lock(*o) == Some(now))
                        .unwrap_or(now),
                )),
            )
        {
            // An open dialog answers for its window, wherever it lies itself.
            self.s.uses(now);
        }
    }

    /// A window in front that is neither ours nor the shell's: somebody else's program has started in the middle of this.
    fn foreign(&self) -> Option<String> {
        let front = unsafe { GetForegroundWindow() };
        let name = class(front);
        let known = name.is_empty() || name.starts_with("Tileshell") || name == "Progman" || name == "WorkerW";
        (!known).then(|| format!("{:?} ({name})", front.0))
    }

    /// Everything that is not as it should be.
    fn wrong(&self) -> Vec<String> {
        let mut out = Vec::new();
        let s = &self.s;
        if let Some(p) = self.rests.filter(|p| *p != pointer()) {
            out.push(format!("pointer: it was at {p:?} and is at {:?}, and nobody has moved it", pointer()));
        }
        let Some((here, active, special, focused, told, _)) = self.shell.state() else {
            return vec!["the shell does not answer".into()];
        };
        if active != s.active || special != s.special {
            out.push(format!("in view: workspaces {active:?} {special:?}, should be {:?} {:?}", s.active, s.special));
        }
        if here != s.here {
            out.push(format!("in use: monitor {}, should be {}", here + 1, s.here + 1));
        }
        for (k, w) in &s.wins {
            let Some(t) = told.get(k) else {
                out.push(format!("place: the shell does not know {k}"));
                continue;
            };
            if t.place != number(w.at) || t.words.contains(" small") != w.small || t.words.contains(" float") != w.float
            {
                out.push(format!(
                    "place: {k} is \"{}\", should be on {:?}{}{}",
                    t.words,
                    w.at,
                    if w.small { " small" } else { "" },
                    if w.float { " float" } else { "" }
                ));
            }
            let mut shown = s.seen(w.at).is_some() && !w.small;
            // Behind the tab of another one, which then has to be seen.
            let before = t.words.split(" behind ").nth(1).and_then(|o| o.split(' ').next()?.parse::<Key>().ok());
            shown &= before.is_none_or(|o| told.get(&o).is_none_or(|v| v.place != t.place) || cloaked(o));
            let real = unsafe { IsWindowVisible(hwnd(*k)).as_bool() && !IsIconic(hwnd(*k)).as_bool() } && !cloaked(*k);
            if real != shown {
                out.push(format!(
                    "seen: {k} is {}, should be {} on {:?}; the shell says {}",
                    if real { "seen" } else { "hidden" },
                    if shown { "seen" } else { "hidden" },
                    w.at,
                    t.words
                ));
            }
            if shown && real {
                let (b, m) = (bounds(*k), s.seen(w.at).unwrap());
                let (x, y) = middle(&b);
                if !inside(&self.areas[m], x, y) && !s.wins.contains_key(&w.owner) {
                    out.push(format!("where: {k} lies at {x} {y}, which is not monitor {}", m + 1));
                }
                let far = (b.left - t.at.left)
                    .abs()
                    .max((b.top - t.at.top).abs())
                    .max((b.right - t.at.right).abs())
                    .max((b.bottom - t.at.bottom).abs());
                if far > 2 {
                    out.push(format!("where: {k} is {far} px from where the shell has it: {b:?}, {:?}", t.at));
                }
            }
        }
        for k in told.keys().filter(|k| !s.wins.contains_key(k) && class(hwnd(**k)) == "TileshellSoakWindow") {
            out.push(format!("place: the shell still has {k}, which is gone"));
        }
        // Tiles share the room; nothing lies over a neighbour.
        let level = |k: &Key| {
            let (w, t) = (&s.wins[k], &told.get(k).map(|t| t.words.clone()).unwrap_or_default());
            let fills = |o: &Key| told.get(o).is_some_and(|t| t.words.contains(" Screen") || t.words.contains(" Own"));
            let same = |f: &dyn Fn(&Key, &Win) -> bool| {
                s.wins.iter().any(|(o, v)| o != k && v.at == w.at && !v.small && v.used > w.used && f(o, v))
            };
            let own = if fills(k) {
                if same(&|o, v| !v.float && !fills(o)) { 0 } else { 3 }
            } else if w.float {
                if same(&|o, _| fills(o)) { 2 } else { 4 }
            } else if t.contains(" Work") {
                1
            } else {
                0
            };
            if w.pinned {
                20
            } else if w.float && !fills(k) && s.focus() == Some(*k) {
                21
            } else if matches!(w.at, At::Special(_)) {
                10 + own
            } else {
                own
            }
        };
        // A dialog lies above its window, and both where the higher one belongs.
        let level = |k: &Key| {
            s.wins
                .get(&s.wins[k].owner)
                .filter(|o| o.at == s.wins[k].at && !o.small)
                .map_or(0, |_| level(&s.wins[k].owner))
                .max(level(k))
        };
        let seen: Vec<Key> = order()
            .into_iter()
            .filter(|k| s.wins.get(k).is_some_and(|w| !w.small && s.seen(w.at).is_some()) && !cloaked(*k))
            .collect();
        for (i, a) in seen.iter().enumerate() {
            for b in &seen[i + 1..] {
                let (ra, rb) = (bounds(*a), bounds(*b));
                if !overlap(&ra, &rb) || s.wins[a].owner == *b {
                    continue;
                }
                if level(a) < level(b) {
                    out.push(format!(
                        "on top: {a} ({}) lies over {b} ({}), which belongs above it",
                        told.get(a).map_or("", |t| &t.words),
                        told.get(b).map_or("", |t| &t.words)
                    ));
                } else if level(a) == 0
                    && level(b) == 0
                    && s.wins[a].at == s.wins[b].at
                    && !s.wins[a].film
                    && !s.wins[b].film
                {
                    out.push(format!(
                        "where: the tiles {a} {ra:?} and {b} {rb:?} cross; the shell has them at {:?} and {:?}",
                        told.get(a).map(|t| t.at),
                        told.get(b).map(|t| t.at)
                    ));
                }
            }
        }
        // The keyboard: what Windows says, what the shell says, and who gets a key.
        let front = unsafe { GetForegroundWindow() }.0 as Key;
        let want = s.focus();
        let name = |k: Key| if s.wins.contains_key(&k) { k.to_string() } else { format!("{k} ({})", class(hwnd(k))) };
        match want {
            Some(k) if front != k => out.push(format!("keyboard: with {}, should be with {k}", name(front))),
            Some(k) if cloaked(k) => out.push(format!("keyboard: {k} has it and cannot be seen")),
            None if s.wins.contains_key(&front) || class(hwnd(front)).starts_with("Tileshell") => {
                out.push(format!("keyboard: with {}, should be with nothing", name(front)))
            }
            _ => {}
        }
        if want.unwrap_or(0) != front && want.unwrap_or(0) != focused {
            let used = |k: Key| (s.wins.get(&k).map(|w| (w.used, w.at)), told.get(&k).map(|t| (t.used, t.place)));
            out.push(format!("keyboard: used here and there: {:?}, {:?}", used(want.unwrap_or(0)), used(focused)));
        }
        if focused != want.unwrap_or(0) {
            out.push(format!("keyboard: the shell means {focused}, should be {}", want.unwrap_or(0)));
        }
        // Where a slip in this has no effect yet, it would have one later.
        let mut turns: Vec<(At, u64, u64, Key)> = s
            .wins
            .iter()
            .filter(|(_, w)| !w.small && w.used > 1)
            .filter_map(|(k, w)| {
                told.get(k).filter(|t| t.used > 0 && !t.words.contains(" passing")).map(|t| (w.at, w.used, t.used, *k))
            })
            .collect();
        turns.sort_by_key(|t| (number(t.0), t.1));
        for p in turns.windows(2).filter(|p| p[0].0 == p[1].0 && p[0].2 > p[1].2) {
            out.push(format!("turn: {} was used after {}, the shell has it the other way round", p[1].3, p[0].3));
        }
        if out.is_empty() {
            let count = |k: &Key| prop(hwnd(*k), KEYS);
            let before: Vec<isize> = s.wins.keys().map(count).collect();
            key(VK_F24, false);
            key(VK_F24, true);
            let began = Instant::now();
            loop {
                let got: Vec<Key> =
                    s.wins.keys().zip(&before).filter(|(k, b)| count(k) != **b).map(|(k, _)| *k).collect();
                if want.is_some() && got == want.into_iter().collect::<Vec<_>>()
                    || want.is_none() && began.elapsed() > Duration::from_millis(25) && got.is_empty()
                {
                    break;
                }
                if began.elapsed() > Duration::from_millis(200) || got.iter().any(|g| Some(*g) != want) {
                    out.push(format!("keyboard: a key went to {got:?}, should go to {want:?}"));
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        out
    }

    /// After a mistake: goes on from how things are, so that one is counted once.
    fn resync(&mut self) {
        let Some((here, active, special, focused, told, former)) = self.shell.state() else { return };
        (self.s.here, self.s.active, self.s.special, self.s.former) = (here, active, special, former);
        let front = unsafe { GetForegroundWindow() }.0 as Key;
        let n = self.areas.len() as i32;
        self.s.wins.retain(|k, _| told.contains_key(k) && unsafe { IsWindow(Some(hwnd(*k))) }.as_bool());
        // One that was to be closed and was not.
        for k in
            order().into_iter().filter(|k| told.contains_key(k) && !self.s.wins.contains_key(k)).collect::<Vec<_>>()
        {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd(k), Some(&mut pid)) };
            let Some(host) = self.hosts.0.iter().position(|h| h.0.id() == pid) else { continue };
            let mut b = [0u16; 64];
            let n = unsafe { GetWindowTextW(hwnd(k), &mut b) };
            let owner = unsafe { GetWindow(hwnd(k), GW_OWNER) }.map_or(0, |o| o.0 as Key);
            self.s.wins.insert(
                k,
                Win {
                    host,
                    title: String::from_utf16_lossy(&b[..n as usize]),
                    at: At::Ws(0, 1),
                    float: false,
                    floated: false,
                    pinned: false,
                    small: false,
                    film: false,
                    used: 0,
                    owner,
                    modal: !unsafe { IsWindowEnabled(hwnd(owner)) }.as_bool() && owner != 0,
                },
            );
        }
        for (k, w) in self.s.wins.iter_mut() {
            let t = &told[k];
            w.at = if t.place >= 900_000 {
                At::Special((t.place - 900_000) as usize)
            } else {
                At::Ws((t.place / 100).min(n - 1) as usize, t.place % 100)
            };
            (w.small, w.float) = (t.words.contains(" small"), t.words.contains(" float"));
            (w.pinned, w.used) =
                (t.words.contains(" pinned"), if t.words.contains(" passing") { 0 } else { t.used + 1 });
            w.film = t.words.contains(" Own");
        }
        self.s.clock = self.s.wins.values().map(|w| w.used).max().unwrap_or(0) + 1;
        if let Some(k) = [front, focused].into_iter().find(|k| self.s.wins.contains_key(k)) {
            self.s.goes(k);
        }
    }

    /// Ends every window, and starts from two empty monitors.
    fn clear(&mut self) {
        self.press(&[], VK_ESCAPE);
        for (k, w) in std::mem::take(&mut self.s.wins) {
            self.hosts.tell(w.host, CLOSE, k as usize, 0);
        }
        for k in order().into_iter().filter(|k| class(hwnd(*k)) == "TileshellSoakWindow") {
            let _ = unsafe { PostMessageW(Some(hwnd(k)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        std::thread::sleep(Duration::from_millis(400));
        for (m, a) in self.areas.clone().iter().enumerate().rev() {
            let (x, y) = middle(a);
            self.point(x, y + 200);
            click(MOUSEEVENTF_LEFTDOWN);
            click(MOUSEEVENTF_LEFTUP);
            std::thread::sleep(Duration::from_millis(150));
            self.press(&[ALT], Self::digit(1));
            std::thread::sleep(Duration::from_millis(500));
            self.s.here = m;
        }
        self.s.special.iter_mut().for_each(|s| *s = None);
        self.s.active.iter_mut().for_each(|a| *a = 1);
        if let Some((_, active, ..)) = self.shell.state() {
            self.s.active = active;
        }
        self.s.former = self.s.active.clone();
        // Which was the former one is only known after it has been changed.
        for m in (0..self.areas.len()).rev() {
            self.s.here = m;
            self.press(&[ALT], Self::digit(2));
            self.s.show(At::Ws(m, 2));
            self.press(&[ALT], Self::digit(1));
            self.s.show(At::Ws(m, 1));
            if m > 0 {
                self.press(&[WIN, VK_CONTROL], VK_TAB);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        std::thread::sleep(Duration::from_millis(600));
        self.resync();
    }
}

/// `actions` of them, by the dice of `seed`. Returns how many bursts ended with something wrong.
pub fn run(root: &Path, actions: usize, seed: u64) -> usize {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let host = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("TileshellHost"), w!("live")) }
        .expect("the shell is not running");
    watch_for_the_user();
    std::thread::spawn(|| {
        loop {
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            let mut way = WAY.lock().unwrap();
            if way.back().is_none_or(|b| (b.1, b.2) != (p.x, p.y)) {
                way.push_back((Instant::now(), p.x, p.y));
                if way.len() > 40 {
                    way.pop_front();
                }
            }
            drop(way);
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let mut areas: Vec<(String, RECT)> = screens().into_iter().map(|s| (s.name, s.area)).collect();
    areas.sort_by(|a, b| a.0.cmp(&b.0));
    let n = areas.len();
    let shell = Shell { host, file: root.join(".runtime/soak/state.txt") };
    shell.tell("trace");
    let mut t = Test {
        hosts: Hosts::start(root),
        shell,
        areas: areas.into_iter().map(|a| a.1).collect(),
        s: Should {
            active: vec![1; n],
            former: vec![1; n],
            special: vec![None; n],
            here: 0,
            wins: BTreeMap::new(),
            parked: Vec::new(),
            clock: 1,
            theirs: Vec::new(),
        },
        dice: Dice(Cell::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)),
        count: 0,
        past: Default::default(),
        rests: None,
        slips: Vec::new(),
        floats: BTreeMap::new(),
        log: Vec::new(),
    };
    t.clear();
    t.log.clear();
    t.s.theirs = t.shell.state().map_or(Vec::new(), |s| {
        s.4.into_iter().filter(|(k, _)| class(hwnd(*k)) != "TileshellSoakWindow").map(|(_, w)| w.place).collect()
    });
    let (mut bursts, mut bad, began) = (0, 0, Instant::now());
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut round = 0;
    while t.count < actions {
        // A few at a time, some of them as fast as fingers can.
        let many = [1, 1, 2, 3, 5, 8][t.dice.roll(6)];
        let pause = [0, 0, 20, 70, 200][t.dice.roll(5)];
        for _ in 0..many * 3 {
            if t.act() || t.log.len() >= many {
                break;
            }
            std::thread::sleep(Duration::from_millis(pause));
        }
        if t.log.is_empty() {
            continue;
        }
        bursts += 1;
        // It has to come right, and to stay so.
        let start = Instant::now();
        let mut right = 0;
        let mut last = Vec::new();
        while start.elapsed() < Duration::from_millis(2500) && right < 2 {
            let now = t.wrong();
            right = if now.is_empty() { right + 1 } else { 0 };
            if right == 0 {
                last = now;
            }
            std::thread::sleep(Duration::from_millis(if right == 1 { 45 } else { 12 }));
        }
        let foreign = t.foreign().filter(|_| right < 2);
        if let Some(foreign) = foreign {
            println!("not counted: {foreign} came to the front by itself");
            t.resync();
            t.clear();
            t.slips.clear();
        } else if right < 2 || !t.slips.is_empty() {
            last.append(&mut t.slips);
            bad += 1;
            for l in &last {
                *kinds.entry(l.split(':').next().unwrap().into()).or_default() += 1;
            }
            println!(
                "WRONG {bad} after {} actions, pauses of {pause} ms:\n  did: {}\n  is:  {}",
                t.count,
                t.log.join("; "),
                last.join("\n       ")
            );
            println!("       before: {}", t.past.iter().cloned().collect::<Vec<_>>().join(" | "));
            println!(
                "       pointer: {}",
                WAY.lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .take(14)
                    .map(|(t, x, y)| format!("-{:.0} ms {x} {y}", t.elapsed().as_secs_f64() * 1000.0))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            // The way it went, as the shell tells it.
            for l in t.shell.text().unwrap_or_default().lines().filter(|l| l.starts_with("trace")) {
                println!("       {l}");
            }
            t.resync();
            // What cannot be told apart from here on starts anew.
            std::thread::sleep(Duration::from_millis(200));
            if !t.wrong().is_empty() {
                t.clear();
            }
        }
        t.past.push_back(t.log.join("; "));
        if t.past.len() > 12 {
            t.past.pop_front();
        }
        t.log.clear();
        if t.count / 1000 > round {
            round = t.count / 1000;
            println!("{} actions, {bursts} bursts, {bad} wrong, {:.0} s", t.count, began.elapsed().as_secs_f32());
        }
    }
    println!(
        "{} actions in {bursts} bursts, {bad} wrong {kinds:?}, seed {seed}, {:.0} s",
        t.count,
        began.elapsed().as_secs_f32()
    );
    t.clear();
    drop(t);
    sign();
    bad
}
