//! What the shell costs a game: a full-screen program draws as fast as it can, in turns with and without the shell, and
//! notes the length of every frame, how long keys and mouse movements take to reach it, and whether Windows shows
//! its pictures directly.

use crate::moves::{idle, screens, sign};
use crate::{Report, Samples, stat};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, w};

fn now() -> i64 {
    let mut t = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut t) };
    t
}

/// When the hand last pressed or moved something, and how long each took to arrive.
static SENT: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
static TOOK: Mutex<[Vec<f64>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
static HANDS: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn procedure(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_INPUT {
            let t = now();
            let (mut r, mut n) = (RAWINPUT::default(), size_of::<RAWINPUT>() as u32);
            GetRawInputData(
                HRAWINPUT(lp.0 as *mut _),
                RID_INPUT,
                Some(&mut r as *mut _ as *mut _),
                &mut n,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            let kind = if r.header.dwType == RIM_TYPEKEYBOARD.0 { 0 } else { 1 };
            let sent = SENT[kind].swap(0, Relaxed);
            if sent != 0 {
                TOOK.lock().unwrap()[kind].push((t - sent) as f64 / 1e4);
            }
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

fn hand() {
    let mut n = 0;
    loop {
        std::thread::sleep(Duration::from_millis(9));
        if !HANDS.load(Relaxed) {
            continue;
        }
        n += 1;
        unsafe {
            // A walks: down, then up. The mouse looks around by a point.
            let key = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_A,
                        dwFlags: if n % 4 < 2 { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP },
                        ..Default::default()
                    },
                },
            };
            let look = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: if n % 4 < 2 { 1 } else { -1 },
                        dwFlags: MOUSEEVENTF_MOVE,
                        ..Default::default()
                    },
                },
            };
            let kind = n % 2;
            SENT[kind].store(now(), Relaxed);
            SendInput(&[if kind == 0 { key } else { look }], size_of::<INPUT>() as i32);
        }
    }
}

fn shell(root: &Path, on: bool) {
    let exe = root.join("tileshellw.exe");
    if on {
        let _ = Command::new(&exe).arg("live").spawn();
        std::thread::sleep(Duration::from_millis(7000));
    } else {
        let _ = Command::new(root.join("tileshell.exe")).args(["send", "quit"]).output();
        std::thread::sleep(Duration::from_millis(3500));
    }
}

pub fn run(root: &Path, blocks: usize, seconds: u64) -> Report {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if idle() < 120 {
        eprintln!("someone is at the PC");
        std::process::exit(3);
    }
    let s = screens().into_iter().next().expect("a monitor");
    let (a, hz) = (s.area, s.hz);
    let mut out = Samples::new();
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("TileshellBenchGame"),
            ..Default::default()
        });
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("TileshellBenchGame"),
            w!("Benchmark game"),
            WS_POPUP | WS_VISIBLE,
            a.left,
            a.top,
            a.right - a.left,
            a.bottom - a.top,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let raw =
            |usage: u16| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: h };
        RegisterRawInputDevices(&[raw(6), raw(2)], size_of::<RAWINPUTDEVICE>() as u32).unwrap();
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .unwrap();
        let (device, context) = (device.unwrap(), context.unwrap());
        let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetParent().unwrap();
        let d = DXGI_SWAP_CHAIN_DESC1 {
            Width: (a.right - a.left) as u32,
            Height: (a.bottom - a.top) as u32,
            Format: DXGI_FORMAT_R10G10B10A2_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32,
            ..Default::default()
        };
        let chain = factory.CreateSwapChainForHwnd(&device, h, &d, None, None).unwrap();
        let media: Option<IDXGISwapChainMedia> = chain.cast().ok();
        // Work for the graphics card: halving a large picture over and over.
        let mut big = None;
        device
            .CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: 4096,
                    Height: 4096,
                    MipLevels: 0,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut big),
            )
            .unwrap();
        let mut view = None;
        device.CreateShaderResourceView(&big.unwrap(), None, Some(&mut view)).unwrap();
        let view = view.unwrap();
        std::thread::spawn(hand);
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        let mut m = MSG::default();
        let mut play = |time: Duration, note: Option<&str>, out: &mut Samples| {
            let begun = Instant::now();
            let (mut frames, mut last, mut direct) = (Vec::new(), now(), Vec::new());
            let mut n = 0u32;
            while begun.elapsed() < time {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                let buffer: ID3D11Texture2D = chain.GetBuffer(0).unwrap();
                let mut target = None;
                device.CreateRenderTargetView(&buffer, None, Some(&mut target)).unwrap();
                let c = 0.1 + (n % 200) as f32 / 1000.0;
                context.ClearRenderTargetView(&target.unwrap(), &[c * 0.6, c * 0.5, c, 1.0]);
                for _ in 0..40 {
                    context.GenerateMips(&view);
                }
                // The game's own thinking.
                let t = now();
                while now() - t < 8_000 {
                    std::hint::spin_loop();
                }
                let _ = chain.Present(0, DXGI_PRESENT_ALLOW_TEARING);
                let t = now();
                frames.push((t - last) as f64 / 1e4);
                last = t;
                n += 1;
                if n.is_multiple_of(200) {
                    let mut f = DXGI_FRAME_STATISTICS_MEDIA::default();
                    if media.as_ref().is_some_and(|m| m.GetFrameStatisticsMedia(&mut f).is_ok()) {
                        direct.push((f.CompositionMode != DXGI_FRAME_PRESENTATION_MODE_COMPOSED) as u8 as f64 * 100.0);
                    }
                }
            }
            if let Some(k) = note {
                let secs = frames.iter().sum::<f64>() / 1000.0;
                let mut put = |m: &str, v: f64| out.entry(format!("{k}_{m}")).or_default().push(v);
                put("fps", frames.len() as f64 / secs);
                frames.sort_by(f64::total_cmp);
                let at = |q: f64| frames[((frames.len() - 1) as f64 * q) as usize];
                put("fps_low_1pct", 1000.0 / at(0.99));
                put("frame_ms_999", at(0.999));
                if !direct.is_empty() {
                    put("direct_pct", direct.iter().sum::<f64>() / direct.len() as f64);
                }
                let took = std::mem::take(&mut *TOOK.lock().unwrap());
                for (n, v) in took.into_iter().enumerate() {
                    out.entry(format!("{k}_{}_ms", ["key", "mouse"][n])).or_default().extend(v);
                }
            }
        };
        let front = |h: HWND| {
            let nudge = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
            SendInput(&[nudge], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(h);
        };
        // With and without take turns, and which comes first takes turns too, so that nothing else can favour one.
        for b in 0..blocks {
            for on in if b % 2 == 0 { [true, false] } else { [false, true] } {
                HANDS.store(false, Relaxed);
                shell(root, on);
                front(h);
                play(Duration::from_millis(2500), None, &mut out);
                HANDS.store(true, Relaxed);
                TOOK.lock().unwrap().iter_mut().for_each(Vec::clear);
                play(Duration::from_secs(seconds), Some(if on { "with" } else { "without" }), &mut out);
                if GetForegroundWindow() != h {
                    println!("  the game lost the front in block {b}");
                }
            }
        }
        HANDS.store(false, Relaxed);
        let _ = DestroyWindow(h);
    }
    // Whichever came last, the shell is there again afterwards; a second one leaves by itself.
    let _ = Command::new(root.join("tileshellw.exe")).arg("live").spawn();
    std::thread::sleep(Duration::from_secs(1));
    sign();
    Report {
        target: "game".into(),
        runs: blocks,
        idle_seconds: seconds,
        refresh_hz: hz,
        metrics: out.iter().map(|(k, v)| (k.clone(), stat(v))).collect(),
    }
}
