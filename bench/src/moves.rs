//! How windows move, measured from outside: real keys and a real mouse button go in, and what Windows put on
//! the screen comes out, with the time of every picture. Runs on the desktop in use, on two workspaces of
//! its own, with windows of its own. Any touch of the real keyboard or mouse ends it.

use crate::{Report, Samples, stat};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, w};

/// The part of a movement in which a missing picture can be seen; after it, windows are within a few pixels
/// of their place and many pictures would be the same.
const SEEN: f64 = 120.0;

fn now() -> i64 {
    let mut t = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut t) };
    t
}

fn ms(ticks: i64) -> f64 {
    let mut hz = 1;
    let _ = unsafe { QueryPerformanceFrequency(&mut hz) };
    ticks as f64 * 1000.0 / hz as f64
}

// ---- the screen ----

pub struct Screen {
    pub name: String,
    pub area: RECT,
    pub hz: f64,
    adapter: IDXGIAdapter1,
    output: IDXGIOutput1,
}

/// Every monitor, the fastest first.
pub fn screens() -> Vec<Screen> {
    let mut out = Vec::new();
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
        for a in (0..).map_while(|i| f.EnumAdapters1(i).ok()) {
            for o in (0..).map_while(|i| a.EnumOutputs(i).ok()) {
                let d = o.GetDesc().unwrap();
                let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let _ =
                    EnumDisplaySettingsW(windows::core::PCWSTR(d.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m);
                let name = String::from_utf16_lossy(&d.DeviceName).trim_end_matches('\0').to_string();
                out.push(Screen {
                    name,
                    area: d.DesktopCoordinates,
                    hz: m.dmDisplayFrequency as f64,
                    adapter: a.clone(),
                    output: o.cast().unwrap(),
                });
            }
        }
    }
    out.sort_by(|a, b| b.hz.total_cmp(&a.hz));
    out
}

/// Notes the time of every picture shown, on a thread of its own.
pub struct Eye {
    seen: Arc<Mutex<Vec<(i64, u32)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

unsafe impl Send for Screen {}

impl Eye {
    pub fn open(s: Screen) -> Eye {
        let (seen, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (list, end) = (seen.clone(), stop.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let s = s;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut device = None;
            D3D11CreateDevice(
                &s.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .expect("a graphics device");
            let device = device.unwrap();
            let context = device.GetImmediateContext().unwrap();
            let mut copy = s.output.DuplicateOutput(&device).expect("Windows shows us the screen");
            let (wide, high) = ((s.area.right - s.area.left) as u32, (s.area.bottom - s.area.top) as u32);
            // Seven lines across the part below the bar, and what they showed last.
            let lines: Vec<u32> = (1..8).map(|n| 60 + (high - 60) * n / 8).collect();
            // Reading pixels back waits for the graphics card, so they are read a few pictures later.
            let mut strips: Vec<(ID3D11Texture2D, Option<(i64, u32)>)> = Vec::new();
            let mut at = 0;
            let mut last: Vec<u32> = Vec::new();
            let faint = std::env::var_os("FAINT").is_some();
            let mut read = |own: &ID3D11Texture2D, note: (i64, u32)| {
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(own, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
                let px: Vec<u32> =
                    std::slice::from_raw_parts(m.pData as *const u32, m.RowPitch as usize * lines.len() / 4)
                        .iter()
                        .step_by(2)
                        .copied()
                        .collect();
                context.Unmap(own, 0);
                // What nobody can see does not count: a point has changed when a colour moved by more than 6 of 255.
                // With FAINT set, a single point that differs at all is enough, as in `moves.c`.
                let apart = |a: u32, b: u32| {
                    (0..3).any(|c| {
                        ((a >> (c * 8) & 255) as i32 - (b >> (c * 8) & 255) as i32).abs() > if faint { 0 } else { 6 }
                    })
                };
                let enough = if faint { 1 } else { 8 };
                let new = last.len() != px.len()
                    || last.iter().zip(&px).filter(|(a, b)| a != b && apart(**a, **b)).take(enough).count() == enough;
                if new {
                    last = px;
                    list.lock().unwrap().push(note);
                }
            };
            tx.send(()).unwrap();
            while !end.load(Relaxed) {
                let (mut info, mut picture) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
                match copy.AcquireNextFrame(20, &mut info, &mut picture) {
                    Ok(()) => {
                        if let Some(t) =
                            picture.filter(|_| info.LastPresentTime != 0).and_then(|p| p.cast::<ID3D11Texture2D>().ok())
                        {
                            if strips.is_empty() {
                                let mut d = D3D11_TEXTURE2D_DESC::default();
                                t.GetDesc(&mut d);
                                (d.Height, d.Usage, d.BindFlags, d.MiscFlags, d.CPUAccessFlags) =
                                    (lines.len() as u32, D3D11_USAGE_STAGING, 0, 0, D3D11_CPU_ACCESS_READ.0 as u32);
                                for _ in 0..6 {
                                    let mut out = None;
                                    device.CreateTexture2D(&d, None, Some(&mut out)).unwrap();
                                    strips.push((out.unwrap(), None));
                                }
                            }
                            at = (at + 1) % strips.len();
                            if let Some(n) = strips[at].1.take() {
                                read(&strips[at].0, n);
                            }
                            for (n, y) in lines.iter().enumerate() {
                                let part =
                                    D3D11_BOX { left: 0, top: *y, front: 0, right: wide, bottom: y + 1, back: 1 };
                                context.CopySubresourceRegion(&strips[at].0, 0, 0, n as u32, 0, &t, 0, Some(&part));
                            }
                            context.Flush();
                            strips[at].1 = Some((info.LastPresentTime, info.AccumulatedFrames));
                            let _ = copy.ReleaseFrame();
                        } else {
                            let _ = copy.ReleaseFrame();
                        }
                    }
                    // Quiet: time to read what is left, oldest first.
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        for n in 1..=strips.len() {
                            let i = (at + n) % strips.len();
                            if let Some(note) = strips[i].1.take() {
                                read(&strips[i].0, note);
                            }
                        }
                    }
                    // A change of mode ends the view; look again.
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(200));
                        if let Ok(c) = s.output.DuplicateOutput(&device) {
                            copy = c;
                        }
                    }
                }
            }
        });
        rx.recv().expect("the screen can be watched");
        Eye { seen, stop, thread: Some(thread) }
    }

    fn since(&self, t: i64) -> Vec<(i64, u32)> {
        self.seen.lock().unwrap().iter().copied().filter(|f| f.0 >= t).collect()
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        let _ = self.thread.take().map(|t| t.join());
    }
}

// ---- the hand ----

static TOUCHED: AtomicI64 = AtomicI64::new(0);

unsafe extern "system" fn keys(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == 0 && !(*(lp.0 as *const KBDLLHOOKSTRUCT)).flags.contains(LLKHF_INJECTED) {
            TOUCHED.store(now(), Relaxed);
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == 0 && (*(lp.0 as *const MSLLHOOKSTRUCT)).flags & LLMHF_INJECTED == 0 {
            TOUCHED.store(now(), Relaxed);
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Lets go of everything and leaves when the user comes back.
pub fn watch_for_the_user() {
    std::thread::spawn(|| unsafe {
        let _a = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0);
        let _b = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0);
        SetTimer(None, 0, 20, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if TOUCHED.load(Relaxed) != 0 {
                for k in [VK_MENU, VK_SHIFT, VK_CONTROL] {
                    key(k, true);
                }
                click(MOUSEEVENTF_LEFTUP);
                click(MOUSEEVENTF_RIGHTUP);
                eprintln!("someone is at the PC; stopped");
                std::process::exit(3);
            }
        }
    });
}

const HAND: &str = ".runtime/hand.txt";

fn last_input() -> u32 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut i) };
    i.dwTime
}

/// Remembers that the latest input was ours, so that the next run does not take it for the user's.
pub fn sign() {
    std::thread::sleep(Duration::from_millis(60));
    let _ = std::fs::write(HAND, last_input().to_string());
}

const REAL: &str = ".runtime/real.txt";

/// Notes when a real hand touches the keyboard or the mouse, until it is ended: Windows marks what programs send.
/// Windows' own count of idle time also starts anew with every key a test presses.
pub fn watch() {
    unsafe {
        let one = CreateMutexW(None, false, w!("TileshellBenchWatch"));
        if GetLastError() == ERROR_ALREADY_EXISTS || one.is_err() {
            return;
        }
        // Whatever came before counts as real.
        let _ = std::fs::write(REAL, last_input().to_string());
        let _a = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), None, 0);
        let _b = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0);
        SetTimer(None, 0, 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if TOUCHED.swap(0, Relaxed) != 0 {
                let _ = std::fs::write(REAL, windows::Win32::System::SystemInformation::GetTickCount().to_string());
            }
        }
    }
}

/// How long nobody has touched the PC, in seconds.
pub fn idle() -> u32 {
    let watched = unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x00100000), false, w!("TileshellBenchWatch")) };
    if let (Ok(m), Some(t)) = (watched, std::fs::read_to_string(REAL).ok().and_then(|t| t.parse::<u32>().ok())) {
        let _ = unsafe { CloseHandle(m) };
        return unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(t) / 1000;
    }
    if std::fs::read_to_string(HAND).is_ok_and(|t| t == last_input().to_string()) {
        return u32::MAX;
    }
    unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(last_input()) / 1000
}

pub fn key(vk: VIRTUAL_KEY, up: bool) {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let i = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
    };
    unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
}

pub fn click(flag: MOUSE_EVENT_FLAGS) {
    let i =
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flag, ..Default::default() } } };
    unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
}

/// Presses a chord; returns the moment its last key went down.
pub fn chord(mods: &[VIRTUAL_KEY], k: VIRTUAL_KEY) -> i64 {
    mods.iter().for_each(|m| key(*m, false));
    std::thread::sleep(Duration::from_millis(30));
    let t = now();
    key(k, false);
    std::thread::sleep(Duration::from_millis(15));
    key(k, true);
    mods.iter().rev().for_each(|m| key(*m, true));
    t
}

// ---- windows of our own ----

unsafe extern "system" fn procedure(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                // As much drawing as a simple program does: a background and some lines of text.
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut p);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let hue = (h.0 as usize >> 1) as u32 % 7;
                let b = CreateSolidBrush(COLORREF(0x2a1e18 + hue * 0x0a0c06));
                FillRect(dc, &r, b);
                let _ = DeleteObject(b.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0xf0e8e0));
                for n in 0..(r.bottom / 22).min(60) {
                    let line: Vec<u16> =
                        format!("{n:>3}  the quick brown fox jumps over the lazy dog").encode_utf16().collect();
                    let _ = TextOutW(dc, 14, 10 + n * 22, &line);
                }
                let _ = EndPaint(h, &p);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_USER => {
                let title = HSTRING::from("Tileshell benchmark");
                let h = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("TileshellBenchWindow"),
                    &title,
                    WS_OVERLAPPEDWINDOW,
                    wp.0 as i32,
                    200,
                    900,
                    600,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap_or_default();
                let _ = ShowWindow(h, SW_SHOW);
                let _ = SetForegroundWindow(h);
                LRESULT(h.0 as isize)
            }
            WM_USER_CLOSE => {
                let _ = DestroyWindow(HWND(wp.0 as *mut _));
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}
const WM_USER_CLOSE: u32 = WM_USER + 1;

/// A thread that owns the windows and answers for them, as a program does.
struct Stand(isize, i32);

impl Stand {
    fn new(x: i32) -> Stand {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                lpszClassName: w!("TileshellBenchWindow"),
                style: CS_HREDRAW | CS_VREDRAW,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            });
            let h = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("TileshellBenchWindow"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap();
            tx.send(h.0 as isize).unwrap();
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        });
        Stand(rx.recv().unwrap(), x)
    }
    fn open(&self) -> HWND {
        HWND(unsafe { SendMessageW(HWND(self.0 as *mut _), WM_USER, Some(WPARAM(self.1 as usize)), None) }.0 as *mut _)
    }
    fn close(&self, h: HWND) {
        unsafe { SendMessageW(HWND(self.0 as *mut _), WM_USER_CLOSE, Some(WPARAM(h.0 as usize)), None) };
    }
}

fn bounds(h: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}

// ---- the scenario ----

/// What one movement looked like: when the first new picture came, and how evenly the rest followed.
fn judge(out: &mut Samples, name: &str, asked: i64, frames: &[(i64, u32)], hz: f64, length: f64) {
    let mut put = |k: &str, v: f64| out.entry(format!("{name}_{k}")).or_default().push(v);
    let Some(first) = frames.first() else { return put("delivered_pct", 0.0) };
    put("first_ms", ms(first.0 - asked));
    if std::env::var_os("TRACE").is_some() {
        println!(
            "{name}: {}",
            frames
                .iter()
                .take(120)
                .map(|f| format!(
                    "{:.1}{}",
                    ms(f.0 - asked),
                    if f.1 > 1 { format!("({})", f.1) } else { String::new() }
                ))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    let inside: Vec<_> = frames.iter().filter(|f| ms(f.0 - first.0) <= length).collect();
    let shown = inside.len() - 1;
    put("missed_by_us", inside.iter().skip(1).map(|f| f.1.saturating_sub(1)).sum::<u32>() as f64);
    put("delivered_pct", (100.0 * shown as f64 / (length * hz / 1000.0).floor()).min(100.0));
    put("worst_gap_ms", inside.windows(2).map(|w| ms(w[1].0 - w[0].0)).fold(0.0, f64::max));
}

pub fn run(rounds: usize, wanted: Option<String>) -> Report {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let away = idle();
    if away < 120 {
        eprintln!("the PC was used {away} s ago; this needs it for itself");
        std::process::exit(3);
    }
    let s =
        screens().into_iter().find(|s| wanted.as_ref().is_none_or(|w| s.name.contains(w.as_str()))).expect("a monitor");
    let (area, hz) = (s.area, s.hz);
    println!("{} at {hz} Hz, {} x {}, {rounds} rounds", s.name, area.right - area.left, area.bottom - area.top);
    let out = std::cell::RefCell::new(Samples::new());
    watch_for_the_user();
    let eye = Eye::open(s);
    let mut start = POINT::default();
    let _ = unsafe { GetCursorPos(&mut start) };
    let middle = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
    let _ = unsafe { SetCursorPos(middle.0, middle.1) };
    let settle = |t: u64| std::thread::sleep(Duration::from_millis(t));
    let digit = |n: u16| VIRTUAL_KEY(0x30 + n);
    let alt = [VK_MENU];
    // `ONLY=switch`, `ONLY=keys` or `ONLY=hand` measures less, to compare two builds in a short time; with any value the results are not kept.
    let only = std::env::var("ONLY").ok();
    // Two workspaces nobody uses, three windows on the first and two on the second.
    let stand = Stand::new(area.left + 300);
    let mut windows = Vec::new();
    for (place, n) in [(9, 2), (8, 3)] {
        chord(&alt, digit(place));
        settle(700);
        for _ in 0..n {
            windows.push(stand.open());
            settle(600);
        }
    }
    let measure = |name: &str, length: f64, act: &mut dyn FnMut() -> i64| {
        let t = act();
        settle(620);
        judge(&mut out.borrow_mut(), name, t, &eye.since(t), hz, length);
    };
    for _ in 0..rounds {
        if only.as_deref() != Some("hand") {
            measure("switch", SEEN, &mut || chord(&alt, digit(9)));
            measure("switch", SEEN, &mut || chord(&alt, digit(8)));
            if only.as_deref() == Some("switch") {
                continue;
            }
            let mut h = HWND::default();
            measure("open", SEEN, &mut || {
                let t = now();
                h = stand.open();
                t
            });
            let (r, wide) = (bounds(h), area.right - area.left);
            let (there, back) = if r.left - area.left > wide / 3 { (VK_LEFT, VK_RIGHT) } else { (VK_RIGHT, VK_LEFT) };
            measure("move", SEEN, &mut || chord(&[VK_MENU, VK_SHIFT], there));
            measure("move", SEEN, &mut || chord(&[VK_MENU, VK_SHIFT], back));
            measure("resize", SEEN, &mut || chord(&[VK_MENU, VK_CONTROL], VK_OEM_PLUS));
            measure("resize", SEEN, &mut || chord(&[VK_MENU, VK_CONTROL], VK_OEM_MINUS));
            measure("close", SEEN, &mut || {
                let t = now();
                stand.close(h);
                t
            });
            if only.as_deref() == Some("keys") {
                continue;
            }
        }
        // By hand: half a second of a pointer that reports a thousand times a second.
        for (name, down, up) in [
            ("drag", MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            ("drag_size", MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        ] {
            let r = bounds(windows[2]);
            let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let _ = unsafe { SetCursorPos(x, y) };
            settle(150);
            key(VK_MENU, false);
            settle(40);
            click(down);
            settle(60);
            let t = now();
            let began = Instant::now();
            let mut n = 0;
            while began.elapsed() < Duration::from_millis(500) {
                n += 1;
                // There and back again at an even 1800 pixels a second, so that every picture has something new.
                let way = 1.8
                    * if n < 125 {
                        n as f64
                    } else if n < 375 {
                        250.0 - n as f64
                    } else {
                        n as f64 - 500.0
                    };
                let _ = unsafe { SetCursorPos(x + way as i32, y + (way / 3.0) as i32) };
                while began.elapsed().as_micros() < n * 1000 {
                    std::hint::spin_loop();
                }
            }
            click(up);
            key(VK_MENU, true);
            let frames = eye.since(t);
            if std::env::var_os("TRACE").is_some() {
                println!(
                    "{name} before: {}",
                    eye.since(0)
                        .iter()
                        .filter(|f| (-80.0..30.0).contains(&ms(f.0 - t)))
                        .map(|f| format!("{:.1}", ms(f.0 - t)))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            judge(&mut out.borrow_mut(), name, t, &frames, hz, 480.0);
            settle(620);
        }
    }
    for h in windows {
        stand.close(h);
    }
    settle(500);
    chord(&alt, digit(1));
    let _ = unsafe { SetCursorPos(start.x, start.y) };
    sign();
    let out = out.into_inner();
    Report {
        target: "windows".into(),
        runs: rounds,
        idle_seconds: 0,
        refresh_hz: hz,
        metrics: out.iter().map(|(k, v)| (k.clone(), stat(v))).collect(),
    }
}
