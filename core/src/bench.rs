//! Plays the benchmark scenario.

use crate::app::App;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

static LOG: OnceLock<File> = OnceLock::new();

pub fn open(path: &Path) {
    if let Ok(f) = File::create(path) {
        let _ = LOG.set(f);
    }
}

fn say(text: String) {
    if let Some(mut f) = LOG.get() {
        let _ = writeln!(f, "BENCH {text}");
    }
}

pub fn stamp(what: &str) {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
    say(format!("{what} {ms:.3}"));
}

enum Step {
    Search,
    Panel,
    Clear,
    Key(String),
    Watch,
    Swing(&'static str),
    Report,
    Done,
}

pub struct Bench {
    plan: Vec<(u32, Step)>,
    at: usize,
    host: HWND,
    clock: Instant,
    watching: bool,
    frames: Vec<u128>,
    starts: Vec<u128>,
}

impl Bench {
    pub fn start(host: HWND) -> Bench {
        let queries = ["downloads", "blue", "vol 30", "1920*1080/2", "visual studio code", "chr", "startup", "zz"];
        let mut p = Vec::new();
        for _ in 0..30 {
            p.push((400, Step::Search));
            p.push((250, Step::Search));
        }
        for _ in 0..30 {
            p.push((400, Step::Panel));
            p.push((250, Step::Panel));
        }
        p.push((600, Step::Search));
        for _ in 0..3 {
            for q in queries {
                p.push((250, Step::Clear));
                p.extend((1..=q.len()).map(|n| (70, Step::Key(q[..n].into()))));
            }
        }
        p.push((500, Step::Clear));
        p.push((10, Step::Watch));
        p.extend((0..24).map(|i| (300, Step::Swing(if i % 2 == 1 { "s" } else { "fa" }))));
        p.push((10, Step::Report));
        p.push((10, Step::Search));
        p.push((10, Step::Done));
        unsafe { SetTimer(Some(host), 3, 10, None) };
        Bench { plan: p, at: 0, host, clock: Instant::now(), watching: false, frames: Vec::new(), starts: Vec::new() }
    }

    pub fn step(&mut self, app: &mut App) {
        let Some((wait, step)) = self.plan.get(self.at) else {
            let _ = unsafe { KillTimer(Some(self.host), 3) };
            return;
        };
        self.at += 1;
        unsafe { SetTimer(Some(self.host), 3, *wait, None) };
        let t = Instant::now();
        match step {
            Step::Search => {
                let opening = !app.searching();
                app.toggle_search();
                if opening {
                    say(format!("open_search {}", t.elapsed().as_nanos()));
                }
            }
            Step::Panel => {
                let opening = !app.panel_shown();
                app.toggle_panel("quick");
                if opening {
                    say(format!("open_controls {}", t.elapsed().as_nanos()));
                }
            }
            Step::Clear => {
                app.set_query("");
                app.show_results();
            }
            Step::Key(q) => {
                app.set_query(q);
                let compute = t.elapsed().as_nanos();
                app.show_results();
                say(format!("key_frame {}", t.elapsed().as_nanos()));
                say(format!("key_compute {compute} {}", app.field.rows.len()));
            }
            Step::Watch => {
                self.clock = t;
                self.watching = true;
            }
            Step::Swing(q) => {
                self.starts.push(self.clock.elapsed().as_nanos());
                app.set_query(q);
                app.show_results();
            }
            Step::Report => {
                self.watching = false;
                let list = |v: &[u128]| v.iter().map(u128::to_string).collect::<Vec<_>>().join(" ");
                say(format!("anim_starts {}", list(&self.starts)));
                say(format!("frames {}", list(&self.frames)));
            }
            Step::Done => say("done 0".into()),
        }
    }

    pub fn frame(&mut self) {
        if self.watching {
            self.frames.push(self.clock.elapsed().as_nanos());
        }
    }

    pub fn files(&mut self, asked: Instant) {
        say(format!("files_ready {}", asked.elapsed().as_nanos()));
    }
}

// ---- how a slider feels ----

static DRAWN: std::sync::Mutex<Option<Vec<(Instant, f32)>>> = std::sync::Mutex::new(None);

/// Notes what a drawing of a panel shows on its first slider.
pub fn drawn(l: &crate::motion::Live) {
    if let Some(list) = DRAWN.lock().unwrap().as_mut() {
        if let Some(v) = l.first_level() {
            list.push((Instant::now(), v));
        }
    }
}

/// What kept the main thread longer than a picture lasts, the worst first: for `tileshell state`.
static STALLS: std::sync::Mutex<Vec<(f32, String)>> = std::sync::Mutex::new(Vec::new());

pub struct Watch(Instant);

pub fn watch() -> Watch {
    Watch(Instant::now())
}

impl Watch {
    /// Names what was just done, should it have taken long, and starts again.
    pub fn lap(&mut self, what: impl FnOnce() -> String) {
        let ms = self.0.elapsed().as_secs_f32() * 1000.0;
        if ms > 4.0 {
            let mut v = STALLS.lock().unwrap();
            v.push((ms, what()));
            v.sort_by(|a, b| b.0.total_cmp(&a.0));
            v.truncate(12);
        }
        self.0 = Instant::now();
    }
}

static TRACE: std::sync::Mutex<Option<std::collections::VecDeque<(Instant, String)>>> = std::sync::Mutex::new(None);

/// Starts to note what happens, for `tileshell state` to tell. `bench soak` reads it where something has gone wrong.
pub fn trace_on() {
    *TRACE.lock().unwrap() = Some(Default::default());
}

/// Notes one thing that has happened, if anybody wants to know.
pub fn trace(what: impl FnOnce() -> String) {
    if let Some(t) = TRACE.lock().unwrap().as_mut() {
        if t.len() == 90 {
            t.pop_front();
        }
        t.push_back((Instant::now(), what()));
    }
}

pub fn traced() -> String {
    TRACE
        .lock()
        .unwrap()
        .iter()
        .flatten()
        .map(|(t, what)| format!("trace -{:.0} ms {what}\n", t.elapsed().as_secs_f64() * 1000.0))
        .collect()
}

/// How much of this program's own memory is in use, and how much of it only lies between what is.
pub fn memory() -> String {
    use windows::Win32::System::Memory::{GetProcessHeaps, HEAP_SUMMARY, HeapSummary};
    let mut list = [windows::Win32::Foundation::HANDLE::default(); 32];
    let n = unsafe { GetProcessHeaps(&mut list) } as usize;
    list[..n.min(32)]
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let mut s = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
            let _ = unsafe { HeapSummary(*h, 0, &mut s) };
            format!(
                "heap {i} {:.2} MB in use of {:.2}\n",
                s.cbAllocated as f64 / 1048576.0,
                s.cbCommitted as f64 / 1048576.0
            )
        })
        .collect()
}

pub fn stalls() -> String {
    STALLS.lock().unwrap().iter().map(|(ms, what)| format!("stall {ms:.1} ms {what}\n")).collect()
}

static FRAMES: std::sync::Mutex<Option<Vec<(Instant, f64, bool)>>> = std::sync::Mutex::new(None);

/// Notes when a frame began, how long it took and whether another follows.
pub fn framed(began: Instant, moving: bool) {
    if let Some(list) = FRAMES.lock().unwrap().as_mut() {
        list.push((began, began.elapsed().as_secs_f64() * 1000.0, moving));
    }
}

fn spread(v: &mut [f64]) -> String {
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v.get(((v.len().max(1) - 1) as f64 * q) as usize).copied().unwrap_or(0.0);
    format!("median {:.2} ms, 95 of 100 within {:.2}, most {:.2}", at(0.5), at(0.95), at(1.0))
}

/// Uses the shell the way a hand does, through its real windows and its real loop, and says how it keeps up.
/// The mouse reports 1000 times a second. Neither the volume nor anything else is really changed.
pub fn feel(app: &mut App) {
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    crate::audio::DRY.store(true, std::sync::atomic::Ordering::Relaxed);
    app.frame();
    app.toggle_panel("quick");
    app.pump(Duration::from_millis(600));
    let (h, r) = app.slider().expect("a slider");
    let (h, host) = (h.0 as isize, app.window().0 as isize);
    *DRAWN.lock().unwrap() = Some(Vec::new());
    *FRAMES.lock().unwrap() = Some(Vec::new());
    let hand = std::thread::spawn(move || {
        let (h, host) = (HWND(h as *mut _), HWND(host as *mut _));
        let send = |m: u32, x: i32| {
            let _ = unsafe {
                PostMessageW(Some(h), m, WPARAM(1), LPARAM(((r.y + r.h / 2) as isize) << 16 | (x as u16 as isize)))
            };
        };
        let say = |text: &str| {
            let d = COPYDATASTRUCT { dwData: 0, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
            unsafe { SendMessageW(host, WM_COPYDATA, None, Some(LPARAM(&d as *const _ as isize))) };
        };
        std::thread::sleep(Duration::from_millis(400));
        let mut way = Vec::new();
        let start = Instant::now();
        send(WM_LBUTTONDOWN, r.x + r.w / 10);
        for n in 0..2400 {
            while start.elapsed().as_micros() < n * 1000 {
                std::hint::spin_loop();
            }
            // Four strokes of 0.6 seconds.
            let t = (n % 1200) as f32 / 600.0;
            let share = 0.1 + 0.8 * if t < 1.0 { t } else { 2.0 - t };
            let x = r.x + (r.w as f32 * share).round() as i32;
            way.push((Instant::now(), (x - r.x) as f32 / r.w as f32));
            send(WM_MOUSEMOVE, x);
        }
        let end = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        send(WM_LBUTTONUP, r.x + r.w / 10);
        std::thread::sleep(Duration::from_millis(500));
        // Pages, and one panel turning into another.
        let mut parts = vec![("dragging a slider", start, end)];
        for (name, steps) in [
            ("changing pages", ["page quick sound", "page quick main"]),
            ("one panel into another", ["stats", "quick"]),
            ("opening and closing search", ["search", "search"]),
        ] {
            let from = Instant::now();
            for n in 0..12 {
                say(steps[n % 2]);
                std::thread::sleep(Duration::from_millis(330));
            }
            parts.push((name, from, Instant::now()));
        }
        let _ = unsafe { PostMessageW(Some(host), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        (way, start, parts)
    });
    app.run();
    let (way, start, parts) = hand.join().unwrap();
    let list = DRAWN.lock().unwrap().take().unwrap();
    let frames = FRAMES.lock().unwrap().take().unwrap();
    // For each moment of the drag, once it is in the hand: how far the pointer is ahead of what was last drawn.
    let held = start + Duration::from_millis(200);
    let mut off: Vec<f64> = way
        .iter()
        .filter(|w| w.0 > held)
        .step_by(4)
        .filter_map(|(t, at)| list.iter().rev().find(|d| d.0 <= *t).map(|d| ((d.1 - at).abs() * r.w as f32) as f64))
        .collect();
    off.sort_by(f64::total_cmp);
    println!(
        "slider behind the pointer: median {:.0} px, 95 of 100 within {:.0} px, most {:.0} px",
        off[off.len() / 2],
        off[off.len() * 95 / 100],
        off[off.len() - 1]
    );
    for (name, from, to) in parts {
        let own: Vec<_> = frames.iter().filter(|f| f.0 >= from && f.0 <= to).collect();
        let mut work: Vec<f64> = own.iter().map(|f| f.1).collect();
        let mut gaps: Vec<f64> =
            own.windows(2).filter(|w| w[0].2).map(|w| (w[1].0 - w[0].0).as_secs_f64() * 1000.0).collect();
        println!("{name}: a frame every {}; work per frame {}", spread(&mut gaps), spread(&mut work));
    }
    println!("drawing the dock: {}", spread(&mut app.time_dock()));
    println!("{}", crate::audio::timings());
}
