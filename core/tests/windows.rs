//! Runs the window manager with real windows on a desktop nobody sees, and checks where they end up.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PWSTR, w};

type Job = Box<dyn FnOnce() + Send>;

/// One test at a time: what they tell the shell goes through the environment of this process.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A thread that lives on the hidden desktop and owns the test's windows.
struct Hidden {
    name: String,
    dir: PathBuf,
    thread: u32,
    /// The shell under test. Commands name it, or they would reach the one the user runs.
    shell: std::cell::Cell<u32>,
    jobs: Sender<Job>,
}

unsafe extern "system" fn procedure(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

impl Hidden {
    fn new() -> Hidden {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let name = format!(
            "tileshell-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(&name);
        std::fs::create_dir_all(dir.join("widgets")).unwrap();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell");
        for f in ["assets/Inter.ttc", "assets/icons.tsv", "keys.lua", "banner.lua", "commands.lua"] {
            std::fs::copy(source.join(f), dir.join(f)).unwrap();
        }
        // Without the apps of this PC, whose icons would come in later and push the others aside.
        let dock = std::fs::read_to_string(source.join("dock.lua")).unwrap();
        std::fs::write(dir.join("dock.lua"), dock.replace("pinned = {", "pinned = {} or {")).unwrap();
        let theme = std::fs::read_to_string(source.join("theme.lua")).unwrap();
        std::fs::write(dir.join("theme.lua"), theme.replace("motion = 1", "motion = 0")).unwrap();
        std::fs::write(dir.join("layout.lua"), "return {}").unwrap();
        // Nothing here may change a setting of the whole session.
        std::fs::write(
            dir.join("windows.lua"),
            "return { follow_mouse = false, rules = { { title = 'float me', float = true } } }",
        )
        .unwrap();
        let (tx, rx) = channel::<Job>();
        let (ready, started) = channel();
        let own = name.clone();
        std::thread::spawn(move || unsafe {
            let d =
                CreateDesktopW(&HSTRING::from(own), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(d).unwrap();
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                lpszClassName: w!("TileshellTest"),
                ..Default::default()
            });
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            ready.send(GetCurrentThreadId()).unwrap();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                while let Ok(job) = rx.try_recv() {
                    job();
                }
                DispatchMessageW(&m);
            }
        });
        Hidden { name, dir, thread: started.recv().unwrap(), shell: Default::default(), jobs: tx }
    }

    /// Runs something on the hidden desktop's thread.
    fn there<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = channel();
        self.jobs.send(Box::new(move || tx.send(f()).unwrap())).unwrap_or_else(|_| panic!("the thread is gone"));
        unsafe { PostThreadMessageW(self.thread, WM_NULL, WPARAM(0), LPARAM(0)) }.unwrap();
        rx.recv_timeout(Duration::from_secs(8)).expect("the hidden desktop answers")
    }

    fn open(&self, title: &'static str) -> isize {
        self.there(move || unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("TileshellTest"),
                &HSTRING::from(title),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                200,
                200,
                500,
                400,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            h.0 as isize
        })
    }

    fn start(&self, args: &str) -> PROCESS_INFORMATION {
        self.run(&format!("\"{}\" {args} --config \"{}\"", env!("CARGO_BIN_EXE_tileshell"), self.dir.display()))
    }

    /// Starts any program on the hidden desktop.
    fn run(&self, line: &str) -> PROCESS_INFORMATION {
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut desktop: Vec<u16> = self.name.encode_utf16().chain([0]).collect();
        let s = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                None,
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                None,
                &s,
                &mut p,
            )
        }
        .unwrap();
        p
    }

    fn live(&self) -> PROCESS_INFORMATION {
        let p = self.start("live");
        self.shell.set(p.dwProcessId);
        p
    }

    fn tell(&self, command: &str) {
        let p = self.start(&format!("send {command} --pid {}", self.shell.get()));
        unsafe { WaitForSingleObject(p.hProcess, 10_000) };
    }

    fn state(&self) -> Vec<Seen> {
        let file = self.dir.join("state.txt");
        let _ = std::fs::remove_file(&file);
        self.tell(&format!("state {}", file.display()));
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Ok(t) = std::fs::read_to_string(&file) {
                return t.lines().filter_map(Seen::read).collect();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut code = 0;
        let p = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.shell.get()) };
        let _ = p.map(|p| unsafe { GetExitCodeProcess(p, &mut code) });
        panic!(
            "the shell did not answer; exit code {code:#x}, log: {}",
            std::fs::read_to_string(self.dir.join("cache/log.txt")).unwrap_or_default()
        );
    }

    /// The dock's icon for this program: monitor corner aside, where it is on the screen.
    fn dock(&self) -> (i32, i32) {
        let start = Instant::now();
        loop {
            let file = self.dir.join("dock.txt");
            let _ = std::fs::remove_file(&file);
            self.tell(&format!("state {}", file.display()));
            std::thread::sleep(Duration::from_millis(60));
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let line = text.lines().find(|l| {
                l.starts_with("dock ") && l.to_lowercase().contains("windows-") && !l.ends_with(" windows 0")
            });
            if let Some(l) = line {
                let n: Vec<i32> = l.split(' ').skip(2).take(2).map(|v| v.parse().unwrap()).collect();
                return (n[0], n[1]);
            }
            assert!(start.elapsed() < Duration::from_secs(5), "the dock did not come out: {text}");
        }
    }

    fn shell_windows(&self) -> Vec<HWND> {
        let pid = self.shell.get();
        let list = self.there(move || {
            let (mut out, mut last) = (Vec::new(), HWND::default());
            while let Ok(h) = unsafe { FindWindowExW(None, Some(last), w!("Tileshell"), None) } {
                let mut own = 0;
                unsafe { GetWindowThreadProcessId(h, Some(&mut own)) };
                if own == pid && unsafe { IsWindowVisible(h) }.as_bool() {
                    out.push(h.0 as isize);
                }
                last = h;
            }
            out
        });
        list.into_iter().map(|h| HWND(h as *mut _)).collect()
    }

    /// Clicks a point of the shell's own window there.
    fn press(&self, (x, y): (i32, i32), up: u32) {
        std::thread::sleep(Duration::from_millis(100));
        // What covers the whole monitor is the stage, not the dock.
        let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let hit = self.shell_windows().into_iter().find(|h| {
            let (_, r) = real(h.0 as isize);
            r[3] > 100 && r[2] < screen && x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
        });
        let h = hit.expect("a dock under the icon");
        let (_, r) = real(h.0 as isize);
        let at = LPARAM((((y - r[1]) << 16) | ((x - r[0]) & 0xffff)) as isize);
        unsafe {
            PostMessageW(Some(h), WM_MOUSEMOVE, WPARAM(0), at).unwrap();
            if up == WM_LBUTTONUP {
                PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), at).unwrap();
            }
            PostMessageW(Some(h), up, WPARAM(0), at).unwrap();
        }
    }

    /// Sends a command and waits until the windows are as expected.
    fn after(&self, command: &str, what: &str, want: impl Fn(&[Seen]) -> bool) -> Vec<Seen> {
        if !command.is_empty() {
            self.tell(&format!("wm {command}"));
        }
        let start = Instant::now();
        loop {
            let s = self.state();
            if want(&s) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(6), "after \"{command}\", expected {what}; got {s:#?}");
        }
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = unsafe { OpenProcess(PROCESS_TERMINATE, false, self.shell.get()).and_then(|p| TerminateProcess(p, 9)) };
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Clone)]
struct Seen {
    key: isize,
    place: i32,
    flags: String,
    at: [i32; 4],
}

impl Seen {
    fn read(line: &str) -> Option<Seen> {
        let rest = line.strip_prefix("window ")?;
        let (head, at) = rest.split_once(" at ")?;
        let mut words = head.split(' ');
        let key = words.next()?.parse().ok()?;
        let place = head.split(" place ").nth(1)?.split(' ').next()?.parse().ok()?;
        let n: Vec<i32> = at.split(' ').map(|v| v.parse().unwrap()).collect();
        Some(Seen { key, place, flags: head.into(), at: [n[0], n[1], n[2], n[3]] })
    }
    fn is(&self, flag: &str) -> bool {
        self.flags.split(' ').any(|f| f == flag)
    }
}

fn of(s: &[Seen], key: isize) -> &Seen {
    s.iter().find(|w| w.key == key).unwrap_or_else(|| panic!("window {key} is not managed: {s:#?}"))
}

/// What the window itself says, without the invisible edge.
fn real(key: isize) -> (bool, [i32; 4]) {
    let h = HWND(key as *mut _);
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        (IsWindowVisible(h).as_bool(), [r.left, r.top, r.right - r.left, r.bottom - r.top])
    }
}

fn apart(a: &Seen, b: &Seen) -> bool {
    a.at[0] + a.at[2] <= b.at[0]
        || b.at[0] + b.at[2] <= a.at[0]
        || a.at[1] + a.at[3] <= b.at[1]
        || b.at[1] + b.at[3] <= a.at[1]
}

#[test]
fn switching_out_of_a_full_screen_window_keeps_its_size() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    unsafe { std::env::set_var("TILESHELL_CACHE", d.dir.join("cache")) };
    let editor = d.open("editor");
    let game = d.there(|| unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TileshellTest"),
            w!("full screen"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN),
            GetSystemMetrics(SM_CYSCREEN),
            None,
            None,
            None,
            None,
        )
        .unwrap()
        .0 as isize
    });
    let bounds = real(game);
    d.live();
    std::thread::sleep(Duration::from_millis(600));
    d.after("", "two windows", |s| s.len() == 2 && of(s, game).is("Own"));
    for k in [editor, game] {
        d.after(&format!("window {k} focus"), "focus in order", |s| of(s, k).is("focused"));
    }
    for command in ["switch next", "switch previous"] {
        d.after(command, "editor in front", |s| of(s, editor).is("focused") && of(s, game).is("Own"));
        assert_eq!(real(game), bounds);
        d.after("switch next", "full screen again", |s| of(s, game).is("focused"));
        assert_eq!(real(game), bounds);
    }
}

#[test]
fn switching_back_and_forth_reveals_the_window_without_moving_the_tiles() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    // The child on this desktop must not read the user's saved session.
    unsafe { std::env::set_var("TILESHELL_CACHE", d.dir.join("cache")) };
    let (a, b, f) = (d.open("editor"), d.open("browser"), d.open("float me"));
    d.live();
    std::thread::sleep(Duration::from_millis(600));
    d.after("", "two tiles and a float", |s| s.len() == 3 && of(s, f).is("float") && apart(of(s, a), of(s, b)));
    for k in [b, a, f] {
        d.after(&format!("window {k} focus"), "focus in order", |s| of(s, k).is("focused"));
    }
    let before = d.state();
    for (command, target) in [("switch next", a), ("switch next", f), ("switch previous", b)] {
        let s = d.after(command, "the recent window", |s| of(s, target).is("focused"));
        for k in [a, b, f] {
            assert_eq!(of(&s, k).at, of(&before, k).at);
        }
    }
    d.after("move 2", "browser on its own workspace", |s| of(s, b).place % 100 == 2 && of(s, a).is("hidden"));
    d.after("switch next", "float back on the first workspace", |s| {
        of(s, f).is("focused") && !of(s, a).is("hidden") && of(s, b).is("hidden")
    });
    d.after("switch next", "browser back on the second workspace", |s| {
        of(s, b).is("focused") && !of(s, b).is("hidden") && of(s, f).is("hidden")
    });
}

#[test]
fn windows_tile_move_between_workspaces_and_survive_a_crash() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    // Safe, for one test runs at a time (`TURN`).
    unsafe { std::env::set_var("TILESHELL_CACHE", d.dir.join("cache")) };
    let (a, b) = (d.open("one"), d.open("two"));
    let shell = d.live();
    std::thread::sleep(Duration::from_millis(600));

    // Windows that were there are tiled at once, side by side, and really moved.
    let s = d.after("", "two tiles", |s| s.len() == 2 && apart(&s[0], &s[1]));
    assert_eq!(of(&s, a).at[1], of(&s, b).at[1]);
    let (_, r) = real(a);
    let want = of(&s, a).at;
    assert!((r[0] - want[0]).abs() <= 8 && (r[2] - want[2]).abs() <= 16, "{r:?} is not {want:?}");

    // A new one takes half of the last one's place. A dialog-like one floats.
    let c = d.open("three");
    let s = d.after("", "three tiles", |s| {
        s.len() == 3 && s.iter().enumerate().all(|(i, x)| s[..i].iter().all(|y| apart(x, y)))
    });
    assert!(!of(&s, c).is("float"));
    let f = d.open("please float me");
    let s = d.after("", "a floating window", |s| s.iter().any(|w| w.key == f));
    assert!(of(&s, f).is("float"));

    // Focus by direction, then swap.
    d.after(&format!("window {c} focus"), "c in focus", |s| of(s, c).is("focused"));
    let before = d.state();
    let from = of(&before, c).clone();
    // The window across the middle of the screen from it.
    let other = before.iter().find(|w| !w.is("float") && w.at[0] != from.at[0]).unwrap().clone();
    let (to, back) = if other.at[0] < from.at[0] { ("left", "right") } else { ("right", "left") };
    let s = d.after(&format!("focus {to}"), "a window on that side in focus", |s| {
        s.iter().any(|w| w.is("focused") && w.at[0] == other.at[0])
    });
    let left = s.iter().find(|w| w.is("focused")).unwrap().clone();
    let s = d.after(&format!("swap {back}"), "it on the other side", |s| of(s, left.key).at[0] == from.at[0]);
    assert!(of(&s, left.key).is("focused"));

    // Sending a window away hides it; following it there hides the rest.
    let gone = left.key;
    d.after("move 3 silent", "the window hidden", |s| of(s, gone).is("hidden") && of(s, gone).place % 100 == 3);
    assert!(!real(gone).0, "still on screen");
    let s = d.after("workspace 3", "only that window", |s| {
        !of(s, gone).is("hidden") && s.iter().filter(|w| !w.is("hidden")).count() == 1
    });
    assert!(real(gone).0);
    let alone = of(&s, gone).at;
    d.after("workspace former", "the others back", |s| of(s, gone).is("hidden") && !of(s, f).is("hidden"));
    d.after("workspace 3", "workspace 3", |s| of(s, gone).is("focused"));

    // Full screen covers the monitor; a second time brings the tile back.
    let s = d.after("full", "full screen", |s| of(s, gone).is("Screen"));
    assert!(of(&s, gone).at[2] > alone[2] && of(&s, gone).at[1] < alone[1]);
    let s = d.after("full", "a tile again", |s| of(s, gone).is("No"));
    assert_eq!(of(&s, gone).at, alone);

    // The maximise button fills the workspace instead of doing its own thing.
    d.there(move || unsafe { ShowWindow(HWND(gone as *mut _), SW_MAXIMIZE).as_bool() });

    // Two windows, a group, tabs.
    let e = d.open("five");
    // One that opens behind leaves it as it is.
    d.after("", "it below the maximised one", |s| s.iter().any(|w| w.key == e) && of(s, gone).is("Work"));
    let s = d.after("maximise", "two tiles", |s| apart(of(s, e), of(s, gone)));
    d.after(&format!("window {e} focus"), "e in focus", |s| of(s, e).is("focused"));
    let toward = if of(&s, gone).at[0] < of(&s, e).at[0] { "left" } else { "right" };
    d.after(&format!("group {toward}"), "one behind the other", |s| {
        of(s, gone).is("hidden") && of(s, e).at[2] > unsafe { GetSystemMetrics(SM_CXSCREEN) } - 60
    });
    d.after("group next", "the other one", |s| of(s, e).is("hidden") && !of(s, gone).is("hidden"));
    d.after("group", "both side by side", |s| {
        !of(s, e).is("hidden") && !of(s, gone).is("hidden") && apart(of(s, e), of(s, gone))
    });

    // Sizes change by the step asked for.
    let (w0, w1) = {
        let s = d.state();
        (of(&s, e).at[2], of(&s, gone).at[2])
    };
    let s = d.after("resize 100 0", "a moved split", |s| of(s, e).at[2] != w0);
    assert_eq!(((of(&s, e).at[2] - w0).abs(), (of(&s, gone).at[2] - w1).abs()), (100, 100));

    // The scratchpad comes and goes over the workspace.
    d.after("move scratch", "a hidden window", |s| s.iter().any(|w| w.place >= 900_000 && w.is("hidden")));
    d.after("special scratch", "the scratchpad", |s| s.iter().any(|w| w.place >= 900_000 && !w.is("hidden")));
    d.after("special scratch", "it gone again", |s| s.iter().any(|w| w.place >= 900_000 && w.is("hidden")));

    // Minimising and closing give the room to the others.
    d.after("workspace 1", "workspace 1", |s| !of(s, f).is("hidden"));
    let tiles: Vec<isize> = d.state().iter().filter(|w| !w.is("hidden") && !w.is("float")).map(|w| w.key).collect();
    assert_eq!(tiles.len(), 2);
    let (x, y) = (tiles[0], tiles[1]);
    let half = of(&d.state(), y).at[2];
    d.there(move || unsafe { ShowWindow(HWND(x as *mut _), SW_MINIMIZE).as_bool() });
    d.after("", "one wide tile", |s| of(s, x).is("small") && of(s, y).at[2] > half);
    d.after(&format!("window {x} focus"), "it back", |s| !of(s, x).is("small") && of(s, y).at[2] == half);
    d.there(move || unsafe { DestroyWindow(HWND(x as *mut _)).is_ok() });
    d.after("", "the last tile alone", |s| !s.iter().any(|w| w.key == x) && of(s, y).at[2] > half);

    // On a workspace without windows the dock is out. A click on a running app goes to its window, and the
    // right button opens its menu.
    d.after("workspace 7", "an empty workspace", |s| s.iter().all(|w| w.is("hidden")));
    let icon = d.dock();
    d.press(icon, WM_RBUTTONUP);
    let wide = |h: &HWND| real(h.0 as isize).1[2];
    let start = Instant::now();
    while !d.shell_windows().iter().any(|h| wide(h) == 270 + 112) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no menu opened: {:?}",
            d.shell_windows().iter().map(wide).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The menu's shadow covers part of the dock; a click there closes the menu.
    d.press(icon, WM_LBUTTONUP);
    while d.shell_windows().iter().any(|h| wide(h) == 270 + 112) {
        assert!(start.elapsed() < Duration::from_secs(9), "the menu stays open");
        std::thread::sleep(Duration::from_millis(20));
    }
    d.press(d.dock(), WM_LBUTTONUP);
    d.after("", "a window of the app in focus", |s| s.iter().any(|w| w.is("focused") && !w.is("hidden")));
    d.after("workspace 1", "workspace 1", |s| !of(s, y).is("hidden"));

    // Tiling can be turned off for a workspace, and unknown commands do no harm.
    d.after("layout", "windows left where they are", |s| !of(s, y).is("hidden"));
    d.after("layout", "a tile", |s| of(s, y).at[2] > half);
    d.after("nonsense", "nothing changed", |s| of(s, y).at[2] > half);

    // The shell dies without warning: what it hid can be brought back.
    let hidden: Vec<isize> = d.state().iter().filter(|w| w.is("hidden")).map(|w| w.key).collect();
    assert!(!hidden.is_empty());
    unsafe {
        TerminateProcess(shell.hProcess, 9).unwrap();
        WaitForSingleObject(shell.hProcess, 5000);
    }
    assert!(hidden.iter().any(|k| !real(*k).0));

    // A new one finds every window on the workspace it was on.
    let places: Vec<(isize, i32)> = { hidden.iter().map(|k| (*k, 0)).collect() };
    let shell = d.live();
    std::thread::sleep(Duration::from_millis(600));
    let s = d.after("", "the same windows", |s| places.iter().all(|(k, _)| s.iter().any(|w| w.key == *k)));
    assert!(of(&s, gone).place % 100 == 3 || of(&s, gone).place >= 900_000);
    assert!(hidden.iter().all(|k| of(&s, *k).is("hidden")));

    // Leaving properly shows everything.
    d.tell("quit");
    assert_eq!(unsafe { WaitForSingleObject(shell.hProcess, 8000) }, WAIT_OBJECT_0);
    std::thread::sleep(Duration::from_millis(200));
    for k in &hidden {
        assert!(real(*k).0, "{k} was left hidden");
    }
    let _ = Command::new("cmd").arg("/c").arg("exit").status();
}

/// What was open before a restart goes back to its workspace, place and split, whichever window comes first.
#[test]
fn windows_come_back_after_a_restart() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    let cache = d.dir.join("cache");
    // Safe, for one test runs at a time (`TURN`).
    unsafe { std::env::set_var("TILESHELL_CACHE", &cache) };
    std::fs::create_dir_all(&cache).unwrap();
    let me = std::env::current_exe().unwrap();
    let screen = d.there(|| unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) });
    let name = r"\\.\NONE";
    // Three tiles on workspace 2: a third of the width, then two above each other; and one that floats on 3.
    let (w, h) = screen;
    let third = w / 3;
    let line = |title: &str, slot: i32, float: i32, at: [i32; 4]| {
        format!(
            "window\t\t{}\t{title}\t\t{name}\t{slot}\t{float}\t0\t{} {} {} {}\n",
            me.display(),
            at[0],
            at[1],
            at[2],
            at[3]
        )
    };
    let session = String::from("an earlier logon\n")
        + &line("alpha", 2, 0, [14, 56, third - 20, h - 70])
        + &line("beta", 2, 0, [third + 6, 56, w - third - 20, h / 2 - 66])
        + &line("gamma", 2, 0, [third + 6, h / 2 + 6, w - third - 20, h / 2 - 20])
        + &line("delta", 3, 1, [300, 200, 640, 480]);
    std::fs::write(cache.join("session.tsv"), session).unwrap();
    // Safe, for one test runs at a time (`TURN`).
    unsafe { std::env::set_var("TILESHELL_SESSION", "1") };
    let shell = d.live();
    // Safe, for one test runs at a time (`TURN`).
    unsafe { std::env::remove_var("TILESHELL_SESSION") };
    std::thread::sleep(Duration::from_millis(600));
    // They start in any order. One that was not there before stays where the user is.
    let (c, del, a, b) = (d.open("gamma"), d.open("delta"), d.open("alpha"), d.open("beta"));
    d.after("", "all four", |s| s.len() == 4);
    let x = d.open("something new");
    let s = d.after("", "all five", |s| s.len() == 5);
    assert_eq!([c, a, b, del, x].map(|k| of(&s, k).place % 100), [2, 2, 2, 3, 1], "{s:#?}");
    assert!(!of(&s, x).is("hidden") && of(&s, a).is("hidden"));
    let s = d.after("workspace 2", "three tiles", |s| {
        !of(s, a).is("hidden") && !of(s, b).is("hidden") && !of(s, c).is("hidden")
    });
    let (a, b, c) = (of(&s, a), of(&s, b), of(&s, c));
    assert!((a.at[2] - (third - 20)).abs() < 12 && a.at[3] > h * 3 / 4, "{a:?}");
    assert!(b.at[0] == c.at[0] && b.at[0] > a.at[0] + a.at[2] && c.at[1] > b.at[1] + b.at[3], "{b:?} {c:?}");
    let s = d.after("workspace 3", "the one that floats", |s| !of(s, del).is("hidden"));
    assert!(of(&s, del).is("float") && of(&s, del).at == [300, 200, 640, 480], "{:?}", of(&s, del));

    // A window that starts out minimised is nobody's, until someone opens it.
    let quiet = d.there(|| unsafe {
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TileshellTest"),
            w!("a script"),
            WS_OVERLAPPEDWINDOW | WS_MINIMIZE,
            100,
            100,
            300,
            200,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
        h.0 as isize
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(!d.state().iter().any(|w| w.key == quiet));
    d.there(move || unsafe { ShowWindow(HWND(quiet as *mut _), SW_RESTORE).as_bool() });
    d.after("", "it among the others", |s| s.iter().any(|w| w.key == quiet));

    // Closing a panel from outside, as Alt+F4 does, leaves the shell alone.
    for h in d.shell_windows() {
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(unsafe { WaitForSingleObject(shell.hProcess, 0) }, WAIT_TIMEOUT);
    assert!(!d.state().is_empty());
}

const HEARD: &str = "TILESHELL_TEST_HEARD";

/// No test, but the program that the next one starts from this same file: an icon in the tray, and a note of each click.
#[test]
#[ignore = "the test below starts it"]
fn the_program_with_an_icon() {
    use std::io::Write;
    use windows::Win32::UI::Shell::*;
    const CALL: u32 = WM_APP + 1;
    fn note(what: &str) {
        let file = std::env::var_os(HEARD).expect("started by its test");
        let mut f = std::fs::OpenOptions::new().append(true).create(true).open(file).unwrap();
        writeln!(f, "{what}").unwrap();
    }
    unsafe extern "system" fn hear(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match m {
                CALL if lp.0 as u32 == WM_LBUTTONUP => note("left"),
                WM_DESTROY => PostQuitMessage(0),
                _ => return DefWindowProcW(h, m, wp, lp),
            }
        }
        LRESULT(0)
    }
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(hear), lpszClassName: w!("TileshellTestIcon"), ..Default::default() };
        RegisterClassW(&class);
        let style = (WINDOW_EX_STYLE(0), WS_OVERLAPPED);
        let h =
            CreateWindowExW(style.0, class.lpszClassName, None, style.1, 0, 0, 0, 0, None, None, None, None).unwrap();
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALL,
            hIcon: LoadIconW(None, IDI_INFORMATION).unwrap(),
            ..Default::default()
        };
        "a test".encode_utf16().zip(&mut n.szTip).for_each(|(c, t)| *t = c);
        let there = FindWindowW(w!("Shell_TrayWnd"), None).is_ok();
        note(&format!("tray {there}, taken {}", Shell_NotifyIconW(NIM_ADD, &n).as_bool()));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
}

/// A program with nothing but an icon in the tray is opened, quit and force quit from there.
#[test]
fn a_program_in_the_tray_is_opened_and_ended() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    std::fs::write(d.dir.join("layout.lua"), "return { center = {'pilot'} }").unwrap();
    // A click on its panel does with the first icon whatever page it was opened on.
    std::fs::write(
        d.dir.join("widgets/pilot.lua"),
        "local tray, what = source.tray(), nil
        return { view = function() return text(tray.count or 0) end, panel = { width = 300, view = function(page)
            what = page or what
            local i = (tray.list or {})[1]
            return { row { height = 200, fill = 'fill', text(i and i.quits and not i.admin and i.name or 'none'),
                on_click = function() action.tray(i.id, what ~= 'open' and what or nil) end } }
        end } }",
    )
    .unwrap();
    let heard = d.dir.join("heard.txt");
    unsafe { std::env::set_var(HEARD, &heard) };
    unsafe { std::env::set_var("TILESHELL_CACHE", d.dir.join("cache")) };
    d.live();
    std::thread::sleep(Duration::from_millis(700));
    let icons = || {
        let file = d.dir.join("tray.txt");
        let _ = std::fs::remove_file(&file);
        d.tell(&format!("state {}", file.display()));
        std::thread::sleep(Duration::from_millis(60));
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        text.lines().filter(|l| l.starts_with("tray ") && l.contains("\"a test\"")).count()
    };
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ok() {
            let said = |f: &str| std::fs::read_to_string(d.dir.join(f)).unwrap_or_default();
            let late = start.elapsed() > Duration::from_secs(20);
            assert!(!late, "{what}; it says {:?}, the shell {}", said("heard.txt"), said("tray.txt"));
            std::thread::sleep(Duration::from_millis(50));
        }
        start.elapsed()
    };
    let program = || {
        let own = std::env::current_exe().unwrap();
        let p = d.run(&format!("\"{}\" the_program_with_an_icon --exact --ignored", own.display()));
        until("its icon arrives", &|| icons() == 1);
        p
    };
    let choose = |what: &str| {
        d.tell(&format!("page pilot {what}"));
        std::thread::sleep(Duration::from_millis(400));
        let panel = d.shell_windows().into_iter().map(|h| real(h.0 as isize).1).find(|r| r[2] < 900 && r[3] > 200);
        let r = panel.expect("the panel is open");
        d.press((r[0] + r[2] / 2, r[1] + r[3] / 2), WM_LBUTTONUP);
    };
    let ended = |p: &PROCESS_INFORMATION| unsafe { WaitForSingleObject(p.hProcess, 0) }.0 == 0;

    let p = program();
    choose("open");
    until("a click reaches it", &|| std::fs::read_to_string(&heard).is_ok_and(|t| t.contains("left")));
    assert!(!ended(&p));
    choose("quit");
    until("it quits", &|| ended(&p));
    until("its icon goes", &|| icons() == 0);

    let p = program();
    choose("force");
    let took = until("it is force quit", &|| ended(&p));
    assert!(took < Duration::from_secs(2), "force quitting took {took:?}");
    until("its icon goes", &|| icons() == 0);
}

#[test]
fn changing_edges_refits_real_tiles_and_keeps_the_same_bar() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = Hidden::new();
    let home = d.dir.join("mine");
    std::fs::create_dir(&home).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell");
    for f in ["looks.lua", "customise.lua", "widgets/clock.lua"] {
        std::fs::copy(source.join(f), d.dir.join(f)).unwrap();
    }
    std::fs::write(d.dir.join("layout.lua"), "return { center = {'clock'}, other = { center = {'clock'} } }").unwrap();
    let a = d.open("tile");
    // Only the child inherits our test overlay. All launches are serialised by TURN.
    let old = std::env::var_os("TILESHELL_HOME");
    unsafe {
        std::env::set_var("TILESHELL_CACHE", d.dir.join("cache"));
        std::env::set_var("TILESHELL_HOME", &home);
    }
    d.live();
    unsafe {
        if let Some(value) = old {
            std::env::set_var("TILESHELL_HOME", value);
        } else {
            std::env::remove_var("TILESHELL_HOME");
        }
    }
    std::thread::sleep(Duration::from_millis(700));
    let initial = d.after("", "one tile", |s| s.iter().any(|w| w.key == a));
    let top = of(&initial, a).at;
    let bar = d
        .shell_windows()
        .into_iter()
        .find(|h| {
            let (_, [x, y, w, h]) = real(h.0 as isize);
            x <= top[0] && top[0] < x + w && y < top[1] && top[1] - y < 240 && w > 400 && h > 25 && h < 240
        })
        .expect("bar above the tile");
    let key = bar.0 as isize;
    let y = real(key).1[1];
    let mut ms = Vec::new();
    for n in 0..24 {
        let bottom = n % 2 == 0;
        let tmp = home.join("look.tmp");
        std::fs::write(
            &tmp,
            if bottom { "preset = Lagoon\nbar_height = 46\ngaps_out = 16\nborder = 0\n" } else { "preset = Orbit\n" },
        )
        .unwrap();
        let start = Instant::now();
        std::fs::rename(tmp, home.join("appearance.ini")).unwrap();
        loop {
            let (visible, rect) = real(key);
            assert!(visible, "the bar disappeared");
            if (rect[1] > y) == bottom {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "edge did not change: {rect:?}");
            std::thread::yield_now();
        }
        ms.push(start.elapsed().as_secs_f64() * 1000.);
        let current = d.after("", "work area follows the bar", |s| {
            let at = of(s, a).at;
            if bottom { at[1] < top[1] && at[1] + at[3] < top[1] + top[3] } else { at == top }
        });
        let (_, r) = real(a);
        assert!((of(&current, a).at[1] - r[1]).abs() <= 12);
    }
    println!("Atomic save to observed edge on the hidden desktop (ms): {ms:.3?}");
}
