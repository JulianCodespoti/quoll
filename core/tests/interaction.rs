//! Drives a parked shell with real window messages and checks what its widgets do.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

struct Shell {
    child: Child,
    dir: PathBuf,
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Shell {
    fn start() -> Shell {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tileshell-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("widgets")).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../shell");
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        for f in [
            "looks.lua",
            "customise.lua",
            "theme.lua",
            "keys.lua",
            "dock.lua",
            "banner.lua",
            "windows.lua",
            "assets/Inter.ttc",
            "assets/icons.tsv",
        ] {
            std::fs::copy(source.join(f), dir.join(f)).unwrap();
        }
        std::fs::write(dir.join("layout.lua"), "return { left = { 'probe' } }").unwrap();
        let s = Shell { child: Command::new("cmd").arg("/c").arg("exit").spawn().unwrap(), dir };
        s.write(
            "commands.lua",
            &format!(
                "return {{ {{ title = 'Quixotic', icon = 'star', run = function() {} end }} }}",
                s.note("command", "'ran'")
            ),
        );
        s.widget("one");
        s
    }

    fn run(mut self) -> Shell {
        std::fs::create_dir_all(self.dir.join("mine")).unwrap();
        self.child = Command::new(env!("CARGO_BIN_EXE_tileshell"))
            .args(["bench", "--scale", "1", "--config"])
            .arg(&self.dir)
            .arg("--log")
            .arg(self.dir.join("log"))
            .env("TILESHELL_HOME", self.dir.join("mine"))
            .env("TILESHELL_CACHE", self.dir.join("cache"))
            .spawn()
            .unwrap();
        self
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.dir.join(file), text).unwrap();
    }

    /// Lua that leaves a mark on disk.
    fn note(&self, file: &str, value: &str) -> String {
        format!(
            "action.run('echo ' .. {value} .. '> \"{}\"')",
            self.dir.join(file).to_string_lossy().replace('\\', "\\\\")
        )
    }

    fn widget(&self, version: &str) {
        let (click, scroll, change) =
            (self.note("click", &format!("'{version}'")), self.note("scroll", "up"), self.note("change", "v"));
        self.write("widgets/probe.lua", &format!(
            "return {{ on_click = function() {click}; action.toggle('probe') end, on_scroll = function(up) {scroll} end,
               view = function() return {{ row {{ width = 100 }} }} end,
               panel = {{ width = 300, view = function() return {{ slider(20, {{ height = 40, on_change = function(v) {change} end }}) }} end }} }}"
        ));
    }

    fn mark(&self, file: &str) -> String {
        let p = self.dir.join(file);
        let text = wait(file, || std::fs::read_to_string(&p).ok().filter(|t| !t.trim().is_empty()));
        // Whoever wrote it may still have it open.
        wait("the mark to go", || std::fs::remove_file(&p).ok());
        text.trim().to_string()
    }

    fn windows(&self) -> Vec<HWND> {
        let (mut out, mut last) = (Vec::new(), HWND::default());
        while let Ok(h) = unsafe { FindWindowExW(None, Some(last), w!("Tileshell"), None) } {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid == self.child.id() && unsafe { IsWindowVisible(h) }.as_bool() {
                out.push(h);
            }
            last = h;
        }
        out
    }

    /// The bar is as wide as the screen; panels are narrower.
    fn window(&self, bar: bool) -> Option<HWND> {
        let width = |h: &HWND| {
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(*h, &mut r) };
            assert!(r.top > 5000, "a test window reached the desktop");
            r.right - r.left
        };
        let screen = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        self.windows().into_iter().find(|h| (width(h) >= screen) == bar)
    }

    fn host(&self) -> HWND {
        let mut last = HWND::default();
        loop {
            let h = unsafe { FindWindowExW(Some(HWND_MESSAGE), Some(last), w!("TileshellHost"), None) }
                .expect("host window");
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid == self.child.id() {
                return h;
            }
            last = h;
        }
    }

    fn command(&self, text: &str) {
        let d = windows::Win32::System::DataExchange::COPYDATASTRUCT {
            dwData: 0,
            cbData: text.len() as u32,
            lpData: text.as_ptr() as *mut _,
        };
        unsafe { SendMessageW(self.host(), WM_COPYDATA, None, Some(LPARAM(&d as *const _ as isize))) };
    }
}

fn post(h: HWND, msg: u32, wp: usize, x: i32, y: i32) {
    unsafe { PostMessageW(Some(h), msg, WPARAM(wp), LPARAM((y << 16 | x & 0xffff) as isize)) }.unwrap();
}

fn click(h: HWND, x: i32, y: i32) {
    post(h, WM_LBUTTONDOWN, 1, x, y);
    post(h, WM_LBUTTONUP, 0, x, y);
}

#[test]
fn widgets_answer_the_pointer_the_keyboard_and_edits() {
    let shell = Shell::start().run();
    let bar = wait("bar", || shell.window(true));

    // Scrolling over a capsule reaches its handler; the wheel reports screen positions.
    let mut r = RECT::default();
    unsafe { GetWindowRect(bar, &mut r) }.unwrap();
    post(bar, WM_MOUSEWHEEL, 120 << 16, r.left + 60, r.top + 25);
    assert_eq!(shell.mark("scroll"), "1.0");

    // A click runs the handler, which opens the widget's panel.
    click(bar, 60, 25);
    assert_eq!(shell.mark("click"), "one");
    let panel = wait("panel", || shell.window(false));

    // Dragging a slider reports whole percentages, also past its end. The panel has 56 px of shadow
    // and 16 px of padding, so the slider spans 72 to 340.
    post(panel, WM_LBUTTONDOWN, 1, 72 + 134, 56 + 30);
    assert_eq!(shell.mark("change"), "50.0");
    post(panel, WM_MOUSEMOVE, 1, 900, 56 + 30);
    assert_eq!(shell.mark("change"), "100.0");
    post(panel, WM_LBUTTONUP, 0, 900, 56 + 30);

    // Escape closes it.
    post(panel, WM_KEYDOWN, 0x1b, 0, 0);
    wait("panel to close", || shell.window(false).is_none().then_some(()));

    // Typing in search finds a command and Enter runs it.
    shell.command("search");
    let search = wait("search", || shell.window(false));
    for c in "quixx".bytes() {
        post(search, WM_CHAR, c as usize, 0, 0);
    }
    post(search, WM_KEYDOWN, 0x08, 0, 0);
    post(search, WM_KEYDOWN, 0x0d, 0, 0);
    assert_eq!(shell.mark("command"), "ran");
    wait("search to close", || shell.window(false).is_none().then_some(()));

    // Saving a widget swaps it in while the shell runs.
    shell.widget("two");
    std::thread::sleep(Duration::from_millis(600));
    click(bar, 60, 25);
    assert_eq!(shell.mark("click"), "two");
    wait("panel", || shell.window(false));
    click(bar, 60, 25);
    assert_eq!(shell.mark("click"), "two");
    wait("panel to close", || shell.window(false).is_none().then_some(()));

    // A broken edit leaves the working version running.
    shell.write("widgets/probe.lua", "return { view = function(");
    std::thread::sleep(Duration::from_millis(600));
    click(bar, 60, 25);
    assert_eq!(shell.mark("click"), "two");

    // So does one that misuses the shell's own functions.
    shell.write("widgets/probe.lua", "return { view = function() return { text(source.nonsense().x) } end }");
    std::thread::sleep(Duration::from_millis(600));
    click(bar, 60, 25);
    std::thread::sleep(Duration::from_millis(300));

    // And one that never finishes: it is stopped, and the shell still answers.
    shell.write(
        "widgets/probe.lua",
        &format!(
            "return {{ on_click = function() {} end, view = function() while true do end end }}",
            shell.note("click", "'alive'")
        ),
    );
    std::thread::sleep(Duration::from_millis(2500));
    click(bar, 40, 25);
    assert_eq!(shell.mark("click"), "alive");
}

#[test]
fn a_part_of_a_board_goes_where_the_hand_takes_it() {
    let shell = Shell::start();
    let (moved, clicked) =
        (shell.note("moved", "string.format('%d %d %s', dx, dy, tostring(done))"), shell.note("clicked", "'yes'"));
    shell.write("widgets/probe.lua", &format!(
        "local x, y = 20, 20
         return {{ view = function() return {{ row {{ width = 100 }} }} end,
           panel = {{ width = 300, view = function() return {{ board {{ height = 200,
             row {{ id = 'thing', x = x, y = y, width = 60, height = 40, fill = 'accent', on_click = function() {clicked} end,
               on_move = function(dx, dy, done) if done then x, y = 20 + dx, 20 + dy; {moved} end end }} }} }} end }} }}"
    ));
    let shell = shell.run();
    let bar = wait("bar", || shell.window(true));
    click(bar, 60, 25);
    let panel = wait("panel", || shell.window(false));
    // The panel has 56 px of shadow and 16 px of padding, and the part begins 20 px further in.
    let at = 56 + 16 + 20;
    let drag = |from: (i32, i32), to: (i32, i32)| {
        post(panel, WM_LBUTTONDOWN, 1, from.0, from.1);
        for n in 1..=5 {
            post(panel, WM_MOUSEMOVE, 1, from.0 + (to.0 - from.0) * n / 5, from.1 + (to.1 - from.1) * n / 5);
            std::thread::sleep(Duration::from_millis(8));
        }
        post(panel, WM_LBUTTONUP, 0, to.0, to.1);
    };
    drag((at + 10, at + 10), (at + 110, at + 60));
    assert_eq!(shell.mark("moved"), "100 50 true");
    // Taken again at its new place.
    drag((at + 110, at + 60), (at + 80, at + 60));
    assert_eq!(shell.mark("moved"), "-30 0 true");
    // A hand that trembles has clicked.
    drag((at + 5, at + 5), (at + 7, at + 6));
    assert_eq!(shell.mark("clicked"), "yes");
    assert!(!shell.dir.join("moved").exists());
}

#[test]
fn the_bar_moves_and_resizes_without_dropping_panel_or_capture() {
    let shell = Shell::start().run();
    let bar = wait("bar", || shell.window(true));
    let rect = |h| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.unwrap();
        r
    };
    let top = rect(bar).top;
    let height = || rect(bar).bottom - rect(bar).top;
    let file = shell.dir.join("mine/appearance.ini");
    shell.command("probe");
    let panel = wait("probe", || shell.window(false));
    shell.write("mine/appearance.ini", "bar_height = 50\nbar_position = bottom\nbar_margin = 3\n");
    wait("bottom", || {
        (height() == 56 && rect(bar).top > top && rect(panel).bottom <= rect(bar).top + 56).then_some(())
    });
    assert_eq!(shell.window(true), Some(bar));
    assert_eq!(shell.window(false), Some(panel));
    shell.write("mine/appearance.ini", "bar_height = -8\n");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(height(), 56);
    assert_eq!(shell.window(false), Some(panel));
    shell.write("mine/appearance.ini", "# keep\npreset = Carbon\n");
    wait("top", || (height() == 36 && rect(bar).top == top).then_some(()));
    shell.command("appearance");
    wait("editor", || (rect(panel).right - rect(panel).left == 526 + 112).then_some(()));
    let saved = || std::fs::read_to_string(&file).unwrap_or_default();
    click(panel, 56 + 260, 56 + 160); // Pearl
    wait("preset persisted", || saved().contains("preset = Pearl").then_some(()));
    assert!(saved().contains("# keep"));
    assert_eq!(height(), 58);
    click(panel, 56 + 165, 56 + 83); // Bar
    std::thread::sleep(Duration::from_millis(350));
    let y = 56 + 20 + 34 + 14 + 34 + 14 + 8 + 48 + 22;
    post(panel, WM_LBUTTONDOWN, 1, 56 + 292, y);
    wait("live drag", || (height() != 58).then_some(()));
    assert!(!saved().contains("bar_height"));
    post(panel, WM_MOUSEMOVE, 1, 56 + 450, y);
    wait("end of slider", || (height() == 84).then_some(()));
    post(panel, WM_LBUTTONUP, 0, 56 + 450, y);
    wait("gesture persisted", || saved().contains("bar_height = 64").then_some(()));
    assert_eq!(shell.window(false), Some(panel));
    shell.write("mine/appearance.ini", "left =\nright = probe\npreset = Iris\n");
    wait("layout change", || (height() == 72).then_some(()));
    assert_eq!(shell.window(false), Some(panel));
    std::fs::remove_file(file).unwrap();
    wait("inherit", || (height() == 50).then_some(()));
    assert_eq!(shell.window(true), Some(bar));
}

#[test]
fn the_editor_can_move_and_hide_the_last_widget_then_restore_it() {
    let shell = Shell::start().run();
    let bar = wait("bar", || shell.window(true));
    shell.command("page appearance Widgets");
    let editor = wait("editor", || shell.window(false));
    let file = shell.dir.join("mine/appearance.ini");
    let saved = || std::fs::read_to_string(&file).ok();
    // First row on the Widgets page, with 56 pixels of shadow on all sides.
    let row = 56 + 116 + 34 + 6 + 23;
    click(editor, 56 + 405, row);
    wait("probe on right", || saved().filter(|t| t.contains("right = probe")));
    click(editor, 56 + 464, row);
    wait("empty bar", || saved().filter(|t| !t.contains("probe")));
    assert_eq!(shell.window(false), Some(editor));
    click(editor, 56 + 135, 56 + 461); // Revert
    wait("inherited layout", || saved().filter(String::is_empty));
    assert_eq!(shell.window(true), Some(bar));
    click(bar, 60, 25);
    assert_eq!(shell.mark("click"), "one");
}
