//! Windows with per-pixel transparency, their pixels, and the events they produce.

use crate::gfx::{Canvas, Rect};
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Whose window it is. Those that exist once per monitor carry its number.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Id {
    Host,
    Search,
    Panel,
    Banner,
    /// Small words over everything, for the eye only.
    Tag,
    /// The overview.
    Board,
    /// The sheet a screenshot is drawn on.
    Snip,
    Ring,
    Bar(u8),
    Dock(u8),
    /// The line at the bottom of a monitor that calls the dock.
    Edge(u8),
    Tabs(u8),
    /// The gaps between the windows of a monitor: twice its number, and one more where they lie side by side.
    Seam(u8),
}

impl Id {
    pub fn pack(self) -> isize {
        let (kind, n) = match self {
            Id::Host => (1, 0),
            Id::Search => (2, 0),
            Id::Panel => (3, 0),
            Id::Ring => (4, 0),
            Id::Bar(n) => (5, n),
            Id::Dock(n) => (6, n),
            Id::Edge(n) => (7, n),
            Id::Tabs(n) => (8, n),
            Id::Banner => (9, 0),
            Id::Tag => (10, 0),
            Id::Board => (11, 0),
            Id::Snip => (12, 0),
            Id::Seam(n) => (13, n),
        };
        kind | (n as isize) << 8
    }
    fn unpack(v: isize) -> Option<Id> {
        let n = (v >> 8) as u8;
        Some(match v & 0xff {
            1 => Id::Host,
            2 => Id::Search,
            3 => Id::Panel,
            4 => Id::Ring,
            5 => Id::Bar(n),
            6 => Id::Dock(n),
            7 => Id::Edge(n),
            8 => Id::Tabs(n),
            9 => Id::Banner,
            10 => Id::Tag,
            11 => Id::Board,
            12 => Id::Snip,
            13 => Id::Seam(n),
            _ => return None,
        })
    }
}

pub enum Event {
    Move(Id, i32, i32),
    Leave(Id),
    Down(Id, i32, i32),
    Up(Id, i32, i32),
    /// The right button, on release.
    Menu(Id, i32, i32),
    /// The middle button, on release.
    Middle(Id, i32, i32),
    Wheel(Id, i32, i32, f64),
    Char(char),
    Key(u16),
    Close(Id),
    Timer(usize),
    Bus,
    Command(String),
    /// A shortcut, and when it was pressed.
    Chord(usize, i64),
    DisplayChanged,
    WallpaperChanged,
    /// A hand has moved the mouse, or pressed one of its buttons. This is only told while somebody waits for it.
    Hand(bool),
    /// Something was copied.
    Copied,
    AppBar(u32),
    /// The shell is to end: true when the user or the end of the session asked for it.
    /// With what the guard is told: 0 when someone wanted it so.
    Quit(u32),
}

impl Event {
    pub fn name(&self) -> String {
        match self {
            Event::Move(id, ..) => format!("pointer over {id:?}"),
            Event::Down(id, ..) | Event::Up(id, ..) => format!("click on {id:?}"),
            Event::Timer(n) => format!("timer {n}"),
            Event::Bus => "news".into(),
            Event::Command(c) => format!("command {c}"),
            Event::Chord(n, _) => format!("shortcut {n}"),
            Event::Key(k) => format!("key {k}"),
            Event::DisplayChanged => "monitors changed".into(),
            Event::WallpaperChanged => "wallpaper changed".into(),
            Event::AppBar(n) => format!("app bar {n}"),
            Event::Close(id) => format!("{id:?} is to close"),
            Event::Hand(down) => if *down { "mouse button" } else { "mouse" }.into(),
            _ => "event".into(),
        }
    }
}

pub const WM_APPBAR: u32 = WM_APP + 2;
pub const HOST_CLASS: PCWSTR = w!("TileshellHost");
pub const LIVE: PCWSTR = w!("live");

thread_local! {
    // The window procedure only takes notes; the main loop acts on them. Nothing re-enters the app.
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The lowest of the bars, for things that go right below everything the shell shows.
    static LOWEST: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

pub fn bar() -> Option<HWND> {
    Some(HWND(LOWEST.get() as *mut _)).filter(|h| !h.is_invalid())
}

pub fn events() -> Vec<Event> {
    EVENTS.with_borrow_mut(std::mem::take)
}

fn put(e: Event) {
    let first = EVENTS.with_borrow_mut(|v| {
        // A mouse reports up to eight thousand times a second; only its last place counts.
        if let (Event::Move(id, ..), Some(Event::Move(last, ..))) = (&e, v.last()) {
            if id == last {
                v.pop();
            }
        }
        v.push(e);
        v.len() == 1
    });
    if first {
        wake();
    }
}

/// Windows hands some messages and all notices about other windows to us without ending the main loop's
/// sleep. An empty message ends it.
pub fn wake() {
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(id) = Id::unpack(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }) else {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    };
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            put(Event::Move(id, x, y));
        }
        WM_MOUSELEAVE => put(Event::Leave(id)),
        WM_LBUTTONDOWN => put(Event::Down(id, x, y)),
        WM_LBUTTONUP => put(Event::Up(id, x, y)),
        WM_RBUTTONUP => put(Event::Menu(id, x, y)),
        WM_MBUTTONUP => put(Event::Middle(id, x, y)),
        WM_MOUSEWHEEL => {
            let mut p = POINT { x, y };
            let _ = unsafe { ScreenToClient(hwnd, &mut p) };
            put(Event::Wheel(id, p.x, p.y, (wp.0 >> 16) as i16 as f64 / 120.0));
        }
        WM_MOUSEACTIVATE if !matches!(id, Id::Search | Id::Panel | Id::Board | Id::Snip) => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32) {
                put(Event::Char(c));
            }
        }
        // Enter held a little too long must not say yes to the question that has just come up.
        WM_KEYDOWN if lp.0 & 1 << 30 != 0 && matches!(VIRTUAL_KEY(wp.0 as u16), VK_RETURN | VK_SPACE) => {}
        WM_KEYDOWN => put(Event::Key(wp.0 as u16)),
        WM_TIMER => put(Event::Timer(wp.0)),
        WM_INPUT => put(Event::Hand(crate::wnd::pressed(lp))),
        crate::hub::WM_BUS => put(Event::Bus),
        crate::keys::WM_CHORD => put(Event::Chord(wp.0, lp.0 as i64)),
        WM_DISPLAYCHANGE | WM_DPICHANGED if id == Id::Bar(0) => put(Event::DisplayChanged),
        WM_SETTINGCHANGE if id == Id::Bar(0) && wp.0 as u32 == SPI_SETDESKWALLPAPER.0 => put(Event::WallpaperChanged),
        WM_CLIPBOARDUPDATE => put(Event::Copied),
        WM_APPBAR => put(Event::AppBar(wp.0 as u32)),
        WM_COPYDATA => {
            let d = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
            if d.cbData == 0 {
                return LRESULT(0);
            }
            let b = unsafe { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) };
            put(Event::Command(String::from_utf8_lossy(b).into_owned()));
            return LRESULT(1);
        }
        // Alt+F4 in a panel closes that panel, never the shell.
        WM_CLOSE if id == Id::Host => {
            eprintln!("asked to close by another program");
            put(Event::Quit(3));
        }
        WM_CLOSE => put(Event::Close(id)),
        // Installers send this too, to programs they believe to be in the way; the guard then starts us again.
        WM_ENDSESSION if wp.0 != 0 => {
            let installer = lp.0 as u32 & ENDSESSION_CLOSEAPP != 0;
            eprintln!("{}", if installer { "an installer closed the shell" } else { "the session ends" });
            put(Event::Quit(if installer { 3 } else { crate::helper::ENDED }));
        }
        WM_ENDSESSION => {}
        WM_QUERYENDSESSION => {
            // An installer only wants this one program out of its way.
            if lp.0 as u32 & ENDSESSION_CLOSEAPP == 0 {
                crate::session::ending();
            }
            return LRESULT(1);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

pub fn class(name: PCWSTR) {
    unsafe {
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&c);
    }
}

/// A plain black window over a part of the screen, `alpha` of 255 dark. With `takes`, the pointer is for it.
pub fn veil(id: Id, r: Rect, alpha: u8, takes: bool) -> HWND {
    unsafe {
        let h = veil_window(id, r, takes);
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), alpha, LWA_ALPHA);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        h
    }
}

fn veil_window(id: Id, r: Rect, takes: bool) -> HWND {
    unsafe {
        let name = w!("TileshellVeil");
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&c);
        let ex = WS_EX_LAYERED
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | if takes { WINDOW_EX_STYLE(0) } else { WS_EX_TRANSPARENT | WS_EX_NOACTIVATE };
        let h =
            CreateWindowExW(ex, name, None, WS_POPUP, r.x, r.y, r.w, r.h, None, None, None, None).unwrap_or_default();
        SetWindowLongPtrW(h, GWLP_USERDATA, id.pack());
        h
    }
}

/// Which of the shell's own windows this is, and where in it a point of the screen lies.
pub fn own(h: HWND, (x, y): (i32, i32)) -> Option<(Id, i32, i32)> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    if pid != std::process::id() {
        return None;
    }
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    Some((Id::unpack(unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) })?, x - r.left, y - r.top))
}

/// An unseen window for the mouse alone, with the pointer for moving an edge. Its shape is set by `shape`.
pub fn seam(n: u8) -> HWND {
    unsafe {
        let (name, cursor) =
            if n % 2 == 1 { (w!("TileshellSeamAcross"), IDC_SIZEWE) } else { (w!("TileshellSeam"), IDC_SIZENS) };
        let c = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            lpszClassName: name,
            hCursor: LoadCursorW(None, cursor).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&c);
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            name,
            None,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap_or_default();
        SetWindowLongPtrW(h, GWLP_USERDATA, Id::Seam(n).pack());
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
        h
    }
}

/// Gives it the shape of these pieces of a monitor, or hides it when there are none.
pub fn shape(h: HWND, area: Rect, pieces: &[Rect]) {
    unsafe {
        if pieces.is_empty() {
            let _ = ShowWindow(h, SW_HIDE);
            return;
        }
        let all = CreateRectRgn(0, 0, 0, 0);
        for p in pieces.iter().map(|p| p.shift(-area.x, -area.y)) {
            let one = CreateRectRgn(p.x, p.y, p.right(), p.bottom());
            CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
            let _ = DeleteObject(one.into());
        }
        // Windows owns the shape from here on.
        SetWindowRgn(h, Some(all), false);
        let _ = SetWindowPos(h, None, area.x, area.y, area.w, area.h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
    }
}

/// The whole screen as it was at one moment.
pub struct Photo(isize);

impl Photo {
    /// It lies in Windows' memory for pictures, not in ours.
    pub fn take(r: Rect) -> Option<Photo> {
        unsafe {
            let screen = GetDC(None);
            let (dc, bmp) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, r.w, r.h));
            let photo = Photo(bmp.0 as isize);
            let old = SelectObject(dc, bmp.into());
            let done = BitBlt(dc, 0, 0, r.w, r.h, Some(screen), r.x, r.y, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            done.ok().map(|_| photo)
        }
    }

    pub fn bmp(&self) -> HBITMAP {
        HBITMAP(self.0 as *mut _)
    }

    /// Puts what a window itself shows over a part of it. `corner` is the corner of the photo on the screen.
    pub fn uncover(&self, k: crate::tile::Key, part: Rect, corner: (i32, i32)) {
        unsafe {
            let h = crate::wnd::hwnd(k);
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_err() {
                return;
            }
            let screen = GetDC(None);
            let (from, to) = (CreateCompatibleDC(Some(screen)), CreateCompatibleDC(Some(screen)));
            let own = CreateCompatibleBitmap(screen, r.right - r.left, r.bottom - r.top);
            let old = (SelectObject(from, own.into()), SelectObject(to, self.bmp().into()));
            // All that is drawn by the graphics card included.
            const WHOLE: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
            if PrintWindow(h, from, WHOLE).as_bool() {
                let _ = BitBlt(
                    to,
                    part.x - corner.0,
                    part.y - corner.1,
                    part.w,
                    part.h,
                    Some(from),
                    part.x - r.left,
                    part.y - r.top,
                    SRCCOPY,
                );
            }
            SelectObject(from, old.0);
            SelectObject(to, old.1);
            let _ = DeleteObject(own.into());
            let _ = (DeleteDC(from), DeleteDC(to));
            ReleaseDC(None, screen);
        }
    }

    /// Hangs it over the screen.
    pub fn show(&self, id: Id, r: Rect) -> HWND {
        unsafe {
            let h = veil_window(id, r, false);
            let (screen, dc) = (GetDC(None), CreateCompatibleDC(None));
            let old = SelectObject(dc, self.bmp().into());
            let (at, size, from) = (POINT { x: r.x, y: r.y }, SIZE { cx: r.w, cy: r.h }, POINT::default());
            let _ = UpdateLayeredWindow(
                h,
                Some(screen),
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&from),
                COLORREF(0),
                None,
                ULW_OPAQUE,
            );
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            h
        }
    }
}

impl Drop for Photo {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.bmp().into()) };
    }
}

/// An invisible window that receives notes and commands.
/// Only the shell on the user's own desktop is `live`: commands without a process number go to that one,
/// never to a copy that runs for a test.
pub fn host(live: bool) -> HWND {
    class(HOST_CLASS);
    unsafe {
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            HOST_CLASS,
            if live { LIVE } else { w!("") },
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
        .expect("host window");
        SetWindowLongPtrW(h, GWLP_USERDATA, Id::Host.pack());
        hear(h, &[WM_COPYDATA]);
        h
    }
}

/// Has Windows pass on what programs with fewer rights than the shell may tell this window. When the shell runs as administrator,
/// it would keep that to itself.
fn hear(h: HWND, what: &[u32]) {
    what.iter().for_each(|m| drop(unsafe { ChangeWindowMessageFilterEx(h, *m, MSGFLT_ALLOW, None) }));
}

enum Store {
    Dib { dc: HDC, bmp: HBITMAP, px: *mut u32 },
    Heap(Vec<u32>),
}

/// A window's pixels, or plain memory when rendering a preview.
pub struct Surface {
    pub hwnd: Option<HWND>,
    store: Store,
    pub w: i32,
    pub h: i32,
    pub x: i32,
    pub y: i32,
    pub alpha: u8,
    shown: bool,
    /// Bars and the edge that calls the dock keep the place they have.
    bar: bool,
}

impl Surface {
    pub fn new(id: Id, r: Rect, windowed: bool) -> Surface {
        let mut s = Surface {
            hwnd: None,
            store: Store::Heap(Vec::new()),
            w: 0,
            h: 0,
            x: r.x,
            y: r.y,
            alpha: 255,
            shown: false,
            bar: matches!(id, Id::Bar(_) | Id::Edge(_)),
        };
        if windowed {
            class(w!("Tileshell"));
            unsafe {
                let ex = WS_EX_LAYERED
                    | WS_EX_TOOLWINDOW
                    | match id {
                        Id::Search | Id::Panel => WS_EX_TOPMOST,
                        Id::Ring => WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                        Id::Tag => WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                        Id::Tabs(_) => WS_EX_NOACTIVATE,
                        _ => WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    };
                let h = CreateWindowExW(
                    ex,
                    w!("Tileshell"),
                    w!("Tileshell"),
                    WS_POPUP,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    None,
                    None,
                    None,
                    None,
                )
                .expect("window");
                SetWindowLongPtrW(h, GWLP_USERDATA, id.pack());
                if matches!(id, Id::Bar(_)) {
                    hear(h, &[WM_APPBAR, WM_SETTINGCHANGE]);
                }
                s.hwnd = Some(h);
                if id == Id::Bar(0) {
                    LOWEST.set(h.0 as isize);
                }
            }
        }
        s.resize(r.w, r.h);
        s
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        if (w, h) == (self.w, self.h) {
            return;
        }
        self.free();
        (self.w, self.h) = (w, h);
        self.store = if self.hwnd.is_some() {
            unsafe {
                let dc = CreateCompatibleDC(None);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut px = std::ptr::null_mut();
                let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0).expect("pixels");
                SelectObject(dc, bmp.into());
                Store::Dib { dc, bmp, px: px.cast() }
            }
        } else {
            Store::Heap(vec![0; (w * h) as usize])
        };
    }

    /// Frees the pixels but keeps the hidden window, which costs nearly nothing and saves the next
    /// opening more than half a millisecond.
    pub fn rest(mut self) -> Surface {
        if let (Some(h), Store::Dib { dc, .. }) = (self.hwnd, &self.store) {
            // Windows keeps the last picture of a hidden window; make that one pixel.
            let (zero, size) = (POINT::default(), SIZE { cx: 1, cy: 1 });
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 0,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
                let _ = UpdateLayeredWindow(
                    h,
                    None,
                    None,
                    Some(&size),
                    Some(*dc),
                    Some(&zero),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }
        self.shown = false;
        self.free();
        (self.w, self.h) = (0, 0);
        self
    }

    /// Puts a resting surface back to work.
    pub fn wake(mut self, r: Rect) -> Surface {
        self.resize(r.w, r.h);
        (self.x, self.y) = (r.x, r.y);
        self
    }

    fn free(&mut self) {
        if let Store::Dib { dc, bmp, .. } = &self.store {
            unsafe {
                let _ = DeleteDC(*dc);
                let _ = DeleteObject((*bmp).into());
            }
        }
        self.store = Store::Heap(Vec::new());
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        let (w, h) = (self.w, self.h);
        let px = match &mut self.store {
            Store::Dib { px, .. } => unsafe { std::slice::from_raw_parts_mut(*px, (w * h) as usize) },
            Store::Heap(v) => v.as_mut_slice(),
        };
        Canvas::new(px, w, h)
    }

    /// Hands the pixels in `dirty` to Windows, with the window's place and opacity.
    pub fn present(&mut self, dirty: Rect) {
        let (Some(hwnd), Store::Dib { dc, .. }) = (self.hwnd, &self.store) else { return };
        unsafe {
            let _ = GdiFlush();
            let (zero, at, size) = (POINT::default(), POINT { x: self.x, y: self.y }, SIZE { cx: self.w, cy: self.h });
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: self.alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let part = RECT { left: dirty.x, top: dirty.y, right: dirty.right(), bottom: dirty.bottom() };
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &at,
                psize: &size,
                hdcSrc: *dc,
                pptSrc: &zero,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: if self.shown { &part } else { std::ptr::null() },
                ..Default::default()
            };
            let _ = UpdateLayeredWindowIndirect(hwnd, &info);
            if !self.shown {
                self.shown = true;
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                // Others that stay on top may have come since.
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 && !self.bar {
                    let _ =
                        SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn hide(&mut self) {
        self.shown = false;
        if let Some(h) = self.hwnd {
            let _ = unsafe { ShowWindow(h, SW_HIDE) };
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.free();
        if let Some(h) = self.hwnd {
            let _ = unsafe { DestroyWindow(h) };
        }
    }
}
