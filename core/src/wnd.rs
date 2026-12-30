//! Other programs' windows: reading, placing, hiding and focusing them. Nothing is ever loaded into
//! another process.

use crate::gfx::{Color, Rect};
use crate::tile::Key;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, w};

pub fn hwnd(k: Key) -> HWND {
    HWND(k as *mut c_void)
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

// ---- what a window is ----

pub fn class(k: Key) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd(k), &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

pub fn title(k: Key) -> String {
    let mut b = [0u16; 256];
    // Asks Windows' own copy of the title, so a program that hangs cannot hold us up.
    let n = unsafe { InternalGetWindowText(hwnd(k), &mut b) };
    String::from_utf16_lossy(&b[..n as usize])
}

pub fn visible(k: Key) -> bool {
    unsafe { IsWindowVisible(hwnd(k)) }.as_bool()
}

pub fn alive(k: Key) -> bool {
    unsafe { IsWindow(Some(hwnd(k))) }.as_bool()
}

fn style(k: Key) -> (WINDOW_STYLE, WINDOW_EX_STYLE) {
    unsafe {
        (
            WINDOW_STYLE(GetWindowLongW(hwnd(k), GWL_STYLE) as u32),
            WINDOW_EX_STYLE(GetWindowLongW(hwnd(k), GWL_EXSTYLE) as u32),
        )
    }
}

pub fn minimised(k: Key) -> bool {
    unsafe { IsIconic(hwnd(k)) }.as_bool()
}

pub fn hung(k: Key) -> bool {
    unsafe { IsHungAppWindow(hwnd(k)) }.as_bool()
}

pub fn maximised(k: Key) -> bool {
    unsafe { IsZoomed(hwnd(k)) }.as_bool()
}

/// 0 when Windows shows the window; 2 when the desktop keeps it out of sight.
pub fn cloaked(k: Key) -> u32 {
    let mut v = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd(k), DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4) };
    v
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Tile,
    Float,
}

/// Whether a window is one the user works with, and whether it can fill a tile.
pub fn sort(k: Key) -> Option<Sort> {
    let (s, ex) = style(k);
    if !s.contains(WS_VISIBLE) || s.contains(WS_CHILD) || ex.contains(WS_EX_NOACTIVATE) || ex.contains(WS_EX_TOOLWINDOW)
    {
        return None;
    }
    unsafe {
        if GetAncestor(hwnd(k), GA_ROOT) != hwnd(k) {
            return None;
        }
    }
    // Overlays: click-through, or without a frame and always on top.
    let framed = s.contains(WS_CAPTION);
    if ex.contains(WS_EX_TRANSPARENT) || (!framed && ex.contains(WS_EX_TOPMOST) && !covers(k)) {
        return None;
    }
    if matches!(
        class(k).as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "TaskManagerWindow_Hidden"
    ) {
        return None;
    }
    let r = bounds(k);
    if !framed && (r.w < 60 || r.h < 60) {
        return None;
    }
    // Dialogs, also those that belong to nobody, and the progress of Explorer's copying with its questions.
    let dialog = matches!(class(k).as_str(), "#32770" | "OperationStatusWindow");
    Some(if s.contains(WS_THICKFRAME) && !owned(k) && !dialog { Sort::Tile } else { Sort::Float })
}

/// The window it belongs to, as a dialog does.
pub fn owner(k: Key) -> Option<Key> {
    let o = unsafe { GetWindow(hwnd(k), GW_OWNER) }.ok().filter(|o| !o.is_invalid())?;
    unsafe { IsWindowVisible(o) }.as_bool().then_some(o.0 as Key)
}

/// Whether this belongs to that window as menus and lists that drop down do: without a frame, and there to be seen.
pub fn hangs_on(k: Key, of: Key) -> bool {
    let (s, ex) = style(k);
    if k == of
        || !s.contains(WS_VISIBLE)
        || s.contains(WS_CAPTION)
        || s.contains(WS_CHILD)
        || ex.contains(WS_EX_TRANSPARENT)
        || cloaked(k) != 0
    {
        return false;
    }
    if class(k) == "#32768" { pid(k) == pid(of) } else { unsafe { GetAncestor(hwnd(k), GA_ROOTOWNER) == hwnd(of) } }
}

/// Whether it is large enough for one. Hints are lower, and shadows narrower.
pub fn is_menu(k: Key) -> bool {
    let r = outer(k);
    r.w > 60 && r.h > 45
}

/// Whether it is there to be seen, though perhaps below others.
pub fn in_sight(k: Key) -> bool {
    alive(k) && unsafe { IsWindowVisible(hwnd(k)) }.as_bool() && !minimised(k) && cloaked(k) == 0
}

/// The window that answers when this one is used: a dialog that has to be dealt with first locks its own window.
pub fn answers(k: Key) -> Key {
    if unsafe { IsWindowEnabled(hwnd(k)) }.as_bool() {
        return k;
    }
    unsafe { GetWindow(hwnd(k), GW_ENABLEDPOPUP) }.ok().filter(|p| !p.is_invalid()).map_or(k, |p| p.0 as Key)
}

/// Puts a window of ours right above another, unless it lies there already.
pub fn just_above(ours: HWND, k: Key) {
    unsafe {
        let over = GetWindow(hwnd(k), GW_HWNDPREV).unwrap_or_default();
        if over != ours {
            let _ = SetWindowPos(
                ours,
                Some(if over.0.is_null() { HWND_TOP } else { over }),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
}

/// Whether Windows lets us move it. It does not when it runs as administrator.
pub fn movable(k: Key) -> bool {
    let done = unsafe {
        SetWindowPos(
            hwnd(k),
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    };
    // One that is just going cannot be moved either, but that says nothing.
    done.is_ok() || done.is_err_and(|e| e.code() != E_ACCESSDENIED)
}

/// Whether nobody can see it, and no menu of its is open either.
pub fn hollow(k: Key) -> bool {
    let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd(k), None), &mut i) };
    let menu = i.flags.contains(GUI_INMENUMODE) || i.flags.contains(GUI_POPUPMENUMODE);
    k != 0 && !is_desktop(k) && !menu && (!unsafe { IsWindowVisible(hwnd(k)) }.as_bool() || cloaked(k) != 0)
}

/// Whether it is the bare desktop.
pub fn is_desktop(k: Key) -> bool {
    k != 0 && (k == unsafe { GetShellWindow() }.0 as Key || matches!(class(k).as_str(), "Progman" | "WorkerW"))
}

/// Whether a mouse button is down.
pub fn held() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|b| unsafe { GetAsyncKeyState(b.0 as i32) } < 0)
}

pub fn held_right() -> bool {
    unsafe { GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 }
}

/// Whether it belongs to another window, as a dialog does.
pub fn owned(k: Key) -> bool {
    unsafe { GetWindow(hwnd(k), GW_OWNER) }.is_ok_and(|o| !o.is_invalid() && unsafe { IsWindowVisible(o) }.as_bool())
}

/// Whether it is minimised or just about to be. Windows moves it far away first, and only then says so.
pub fn sinking(k: Key) -> bool {
    minimised(k) || outer(k).x < -20_000
}

/// Whether a window without a title bar covers a whole monitor, as games and films do.
pub fn covers(k: Key) -> bool {
    let (s, _) = style(k);
    if s.contains(WS_CAPTION) || minimised(k) {
        return false;
    }
    unsafe {
        let mut r = RECT::default();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetWindowRect(hwnd(k), &mut r);
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd(k), MONITOR_DEFAULTTONEAREST), &mut m);
        let m = m.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

pub fn path(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| String::from_utf16_lossy(&b[..n as usize]))
    }
}

/// Whether a program runs as administrator. Also true when Windows does not even let us ask.
unsafe fn raised(process: HANDLE) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if let Err(e) = OpenProcessToken(process, TOKEN_QUERY, &mut token) {
            return e.code() == ERROR_ACCESS_DENIED.to_hresult();
        }
        let (mut t, mut n) = (TOKEN_ELEVATION::default(), 0);
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, Some((&raw mut t).cast()), size, &mut n).is_ok();
        let _ = CloseHandle(token);
        ok && t.TokenIsElevated != 0
    }
}

fn admin(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let out = raised(p);
        let _ = CloseHandle(p);
        out
    }
}

/// Whether a program has more rights than the shell. Windows then keeps nearly everything from it that we send.
pub fn above(pid: u32) -> bool {
    !unsafe { raised(GetCurrentProcess()) } && admin(pid)
}

/// Whether a program has more rights than what the shell opens. A second copy of it could then not tell the first to show its window.
pub fn deaf(pid: u32) -> bool {
    above(pid) || crate::rights::raised() && admin(pid)
}

/// A readable name for a program that has none in the app list.
pub fn app_name(path: &str) -> String {
    let stem = path.rsplit('\\').next().unwrap_or_default();
    let stem = stem.rsplit_once('.').map_or(stem, |s| s.0);
    let mut c = stem.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

pub fn pid(k: Key) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(hwnd(k), Some(&mut p)) };
    p
}

/// The program behind a window. Store apps live in a frame that belongs to Windows; look inside it.
pub fn program(k: Key) -> String {
    let exe = path(pid(k)).unwrap_or_default();
    if !exe.to_lowercase().ends_with("applicationframehost.exe") {
        return exe;
    }
    unsafe extern "system" fn inside(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let (own, out) = (pid(h.0 as Key), &mut *(out.0 as *mut (u32, u32)));
            if own != out.0 {
                out.1 = own;
            }
            BOOL::from(out.1 == 0)
        }
    }
    let mut found = (pid(k), 0u32);
    unsafe {
        let _ = EnumChildWindows(Some(hwnd(k)), Some(inside), LPARAM(&mut found as *mut _ as isize));
    }
    path(found.1).unwrap_or(exe)
}

/// The name an app gives itself for grouping its windows, when it has one, or the one it has in the Store.
pub fn app_id(k: Key) -> Option<String> {
    window_id(k).or_else(|| store_id(pid(k)))
}

fn store_id(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 256], 256);
        let r =
            windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        (r == ERROR_SUCCESS && n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
    }
}

fn window_id(k: Key) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(hwnd(k)).ok()?;
        let id = s.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
        (!id.is_empty()).then_some(id)
    }
}

// ---- where a window is ----

pub fn outer(k: Key) -> Rect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd(k), &mut r) };
    rect(r)
}

/// What the eye sees of a window, without the invisible edge Windows adds for resizing.
pub fn bounds(k: Key) -> Rect {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd(k),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if ok && r.right > r.left { rect(r) } else { outer(k) }
}

/// How small its program lets a window become, as the eye sees it. It has to answer, so this may take a moment. Nothing
/// when it does not.
pub fn least(k: Key) -> Option<(i32, i32)> {
    let mut m = MINMAXINFO::default();
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd(k),
            WM_GETMINMAXINFO,
            WPARAM(0),
            LPARAM(&mut m as *mut _ as isize),
            SMTO_ABORTIFHUNG,
            500,
            None,
        )
    };
    let (mut o, mut b) = (outer(k), bounds(k));
    // Its program may move it between the two questions; then they do not belong together.
    for _ in 0..3 {
        let again = outer(k);
        if again == o {
            break;
        }
        (o, b) = (again, bounds(k));
    }
    (ok.0 != 0 && !b.empty())
        .then(|| ((m.ptMinTrackSize.x - (o.w - b.w)).max(0), (m.ptMinTrackSize.y - (o.h - b.h)).max(0)))
}

/// Moves a window so that what the eye sees fills `r`. False when Windows does not let us, which is
/// the case for programs that run as administrator.
pub fn put(k: Key, r: Rect) -> bool {
    let (o, b) = (outer(k), bounds(k));
    let (l, t) = (b.x - o.x, b.y - o.y);
    let to = Rect::new(r.x - l, r.y - t, r.w + o.w - b.w, r.h + o.h - b.h);
    if to == o {
        return true;
    }
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    if (to.w, to.h) == (o.w, o.h) {
        flags |= SWP_NOSIZE;
    }
    unsafe { SetWindowPos(hwnd(k), None, to.x, to.y, to.w, to.h, flags) }.is_ok()
}

/// Where a minimised window lies once it is open again.
pub fn normal(k: Key) -> Rect {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    match unsafe { GetWindowPlacement(hwnd(k), &mut p) } {
        Ok(()) => {
            let r = p.rcNormalPosition;
            Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
        }
        Err(_) => bounds(k),
    }
}

/// Ends the maximised or minimised state without bringing the window forward.
pub fn restore(k: Key) {
    let _ = unsafe { ShowWindowAsync(hwnd(k), SW_SHOWNOACTIVATE) };
}

pub fn minimise(k: Key) {
    let _ = unsafe { ShowWindowAsync(hwnd(k), SW_SHOWMINNOACTIVE) };
}

pub fn close(k: Key) {
    let _ = unsafe { PostMessageW(Some(hwnd(k)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// Puts a window right below another one, without anything else changing.
pub fn below(k: Key, above: Key) {
    let _ = unsafe {
        SetWindowPos(
            hwnd(k),
            Some(hwnd(above)),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    };
}

/// Puts a window above all others that are not on top of everything.
pub fn raise(k: Key) {
    let _ = unsafe {
        SetWindowPos(
            hwnd(k),
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        )
    };
}

/// Whether Windows keeps it above all ordinary windows.
pub fn on_top_of_all(k: Key) -> bool {
    style(k).1.contains(WS_EX_TOPMOST)
}

pub fn on_top(k: Key, yes: bool) {
    let _ = unsafe {
        SetWindowPos(
            hwnd(k),
            Some(if yes { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
}

const LIFTED: PCWSTR = w!("Tileshell.Lifted");

/// Puts a window above all that are not on top of everything, right below `under`.
pub fn lift(k: Key, under: HWND) {
    unsafe {
        let _ = SetPropW(hwnd(k), LIFTED, Some(HANDLE(std::ptr::dangling_mut())));
        let _ = SetWindowPos(
            hwnd(k),
            Some(under),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        );
    }
}

pub fn drop(k: Key) {
    let _ = unsafe { RemovePropW(hwnd(k), LIFTED) };
    on_top(k, false);
}

/// Colours the hairline Windows draws around a window.
pub fn hairline(k: Key, c: Option<Color>) {
    let v = c.map_or(DWMWA_COLOR_DEFAULT, |c| c.r as u32 | (c.g as u32) << 8 | (c.b as u32) << 16);
    let _ = unsafe { DwmSetWindowAttribute(hwnd(k), DWMWA_BORDER_COLOR, &v as *const _ as *const _, 4) };
}

// ---- hiding ----

/// Windows hides a window without telling its program by "cloaking" it. For other programs' windows
/// only the desktop may do that, so this asks it, through the interface its virtual desktops use.
struct Views(*mut c_void);

thread_local! {
    static VIEWS: std::cell::RefCell<Option<Views>> = const { std::cell::RefCell::new(None) };
}

unsafe fn method(object: *mut c_void, n: usize) -> *const c_void {
    unsafe { *(*(object as *const *const *const c_void)).add(n) }
}

impl Views {
    fn open() -> Option<Views> {
        type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
        const SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
        const COLLECTION: GUID = GUID::from_u128(0x1841C6D7_4F9D_42C0_AF41_8747538F10E5);
        unsafe {
            let shell: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER).ok()?;
            let query: Query = std::mem::transmute(method(shell.as_raw(), 3));
            let mut out = std::ptr::null_mut();
            query(shell.as_raw(), &COLLECTION, &COLLECTION, &mut out).is_ok().then_some(Views(out))
        }
    }

    fn cloak(&self, k: Key, on: bool) -> HRESULT {
        type Find = unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT;
        type Set = unsafe extern "system" fn(*mut c_void, u32, i32) -> HRESULT;
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        unsafe {
            let find: Find = std::mem::transmute(method(self.0, 6));
            let mut view = std::ptr::null_mut();
            let r = find(self.0, hwnd(k), &mut view);
            if r.is_err() {
                return r;
            }
            let set: Set = std::mem::transmute(method(view, 12));
            let r = set(view, 1, if on { 2 } else { 0 });
            let release: Release = std::mem::transmute(method(view, 2));
            release(view);
            r
        }
    }
}

thread_local! {
    /// Windows Explorer could not cloak, which are hidden outright instead.
    static OUTRIGHT: std::cell::RefCell<Vec<Key>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether it was this shell that hid a window outright.
pub fn outright(k: Key) -> bool {
    OUTRIGHT.with_borrow(|o| o.contains(&k))
}

/// Takes the cloak off a window that is no longer the shell's business. Whether it is shown is up to its program.
pub fn unveil(k: Key) {
    cloak(k, false);
}

/// Takes a window out of sight, or brings it back.
pub fn hide(k: Key, on: bool) {
    let done = cloak(k, on);
    OUTRIGHT.with_borrow_mut(|o| {
        o.retain(|x| *x != k);
        if on && !done {
            o.push(k);
        }
    });
    if !done || (!on && cloaked(k) == 0) {
        let _ = unsafe { ShowWindowAsync(hwnd(k), if on { SW_HIDE } else { SW_SHOWNA }) };
    }
}

fn cloak(k: Key, on: bool) -> bool {
    VIEWS.with_borrow_mut(|v| {
        // Explorer may have restarted since; a second try opens it afresh.
        for _ in 0..2 {
            if v.is_none() {
                *v = Views::open();
            }
            match v.as_ref().map(|v| v.cloak(k, on)) {
                Some(r) if r.is_ok() => return true,
                // Element not found: Explorer does not know the window. Asking again will not help.
                Some(r) if r.0 == 0x8002802Bu32 as i32 => return false,
                _ => *v = None,
            }
        }
        false
    })
}

/// Shows a window that was hidden outright.
pub fn reveal(k: Key) {
    if !unsafe { IsWindowVisible(hwnd(k)) }.as_bool() {
        let _ = unsafe { ShowWindow(hwnd(k), SW_SHOWNA) };
    }
}

// ---- notes that outlive us ----

const NOTE: PCWSTR = w!("Tileshell.Place");

/// Leaves a number on a window, so that a shell started later knows where the window belongs, also
/// after a crash.
pub fn note(k: Key, v: Option<i32>) {
    unsafe {
        let _ = match v {
            Some(v) => SetPropW(hwnd(k), NOTE, Some(HANDLE(v as isize as *mut _))),
            None => RemovePropW(hwnd(k), NOTE).map(|_| ()),
        };
    }
}

pub fn noted(k: Key) -> Option<i32> {
    let h = unsafe { GetPropW(hwnd(k), NOTE) };
    (!h.is_invalid()).then_some(h.0 as isize as i32)
}

pub fn all() -> Vec<Key> {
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

// ---- focus and pointer ----

pub fn front() -> Key {
    unsafe { GetForegroundWindow() }.0 as Key
}

/// Gives a window the keyboard.
pub fn focus(k: Key) {
    unsafe {
        if GetForegroundWindow() == hwnd(k) {
            return;
        }
        crate::keys::nudge();
        let _ = SetForegroundWindow(hwnd(k));
    }
}

/// Gives the keyboard to the bare desktop, for a workspace without windows.
pub fn focus_nothing() {
    focus(unsafe { GetShellWindow() }.0 as Key);
}

thread_local! {
    /// From where to where the shell has just sent the pointer. Windows may take a few milliseconds over it.
    static SENT: std::cell::Cell<Option<((i32, i32), (i32, i32))>> = const { std::cell::Cell::new(None) };
}

/// Where the pointer is, or will be in a moment: its old place would look as if a hand had moved it.
pub fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    match SENT.get() {
        Some((from, to)) if from == (p.x, p.y) => to,
        _ => {
            SENT.set(None);
            (p.x, p.y)
        }
    }
}

pub fn point_at(r: Rect) {
    let (x, y) = pointer();
    if !r.has(x, y) {
        let mut from = POINT::default();
        let to = (r.x + r.w / 2, r.y + r.h / 2);
        let _ = unsafe { GetCursorPos(&mut from) };
        if unsafe { SetCursorPos(to.0, to.1) }.is_ok() {
            SENT.set(Some(((from.x, from.y), to)));
        }
    }
}

static FOLLOWED: AtomicBool = AtomicBool::new(false);

/// Lets focus follow the mouse, by Windows' own setting. It lasts until logoff at most.
pub fn follow_mouse(on: bool) {
    // The setting is the whole session's, so a shell on a test desktop leaves it alone.
    if on_stage() && FOLLOWED.swap(on, Ordering::Relaxed) != on {
        unsafe {
            let set = |what, v: usize| {
                SystemParametersInfoW(what, 0, Some(v as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
            };
            let _ = set(SPI_SETACTIVEWNDTRKZORDER, 0);
            let _ = set(SPI_SETACTIVEWNDTRKTIMEOUT, 0);
            let _ = set(SPI_SETACTIVEWINDOWTRACKING, on as usize);
        }
    }
}

/// Has every movement of the mouse told to this window, or no longer.
pub fn watch_hand(host: HWND, on: bool) {
    let d = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { host } else { HWND::default() },
    };
    let _ = unsafe { RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32) };
}

/// Whether what the mouse has just told is that a button went down.
pub fn pressed(lp: LPARAM) -> bool {
    let mut r = RAWINPUT::default();
    let mut n = size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(
            HRAWINPUT(lp.0 as *mut _),
            RID_INPUT,
            Some(&mut r as *mut _ as *mut _),
            &mut n,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    let downs = (RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN) as u16;
    got != u32::MAX && got > 0 && unsafe { r.data.mouse.Anonymous.Anonymous.usButtonFlags } & downs != 0
}

/// The window at a place of the screen.
pub fn at(p: (i32, i32)) -> Key {
    unsafe { GetAncestor(WindowFromPoint(POINT { x: p.0, y: p.1 }), GA_ROOT).0 as Key }
}

/// Whether Windows offers to arrange windows itself when one is dragged to an edge or its maximise button is
/// pointed at. Like the setting above, it lasts until logoff at most.
pub fn snapping(on: bool) {
    if on_stage() {
        let _ = unsafe {
            SystemParametersInfoW(SPI_SETWINARRANGING, on as u32, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        };
    }
}

/// Windows minimises what is on a monitor that is switched off, and puts windows back by a list of its own when one returns.
/// Both get in the way of ours. These are the two switches of its display settings.
pub fn stay_open() {
    use windows::Win32::System::Registry::*;
    for name in [w!("MonitorRemovalRecalcBehavior"), w!("RestorePreviousStateRecalcBehavior")] {
        let one = 1u32;
        let _ = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w!("Control Panel\\Desktop"),
                name,
                REG_DWORD.0,
                Some(&one as *const _ as *const _),
                4,
            )
        };
    }
}

/// Has the shell start with Windows, or no longer.
pub fn autostart(own: &std::path::Path, on: bool) -> windows::core::Result<()> {
    use windows::Win32::System::Registry::*;
    let (place, name) = (w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!("Tileshell"));
    // The one without a console, where there is one.
    let quiet = own.with_file_name("tileshellw.exe");
    let line = format!("\"{}\" live", if quiet.exists() { &quiet } else { own }.display());
    if on {
        let line = HSTRING::from(line);
        let size = (line.len() as u32 + 1) * 2;
        return unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, place, name, REG_SZ.0, Some(line.as_ptr().cast()), size) }
            .ok();
    }
    let mut b = [0u16; 1024];
    let mut size = size_of_val(&b) as u32;
    let to = Some(b.as_mut_ptr().cast());
    let there =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, place, name, RRF_RT_REG_SZ, None, to, Some(&mut size)) }.is_ok();
    // Another copy, in another folder, keeps its place.
    if !there || !String::from_utf16_lossy(&b[..(size as usize / 2).saturating_sub(1)]).eq_ignore_ascii_case(&line) {
        return Ok(());
    }
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, place, name) }.ok()
}

// ---- monitors ----

#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    pub name: String,
    pub area: Rect,
    pub main: bool,
    pub scale: f32,
}

/// The monitors from left to right.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe {
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut i as *mut _ as *mut _).as_bool() {
                let name = i
                    .szDevice
                    .iter()
                    .position(|c| *c == 0)
                    .map_or(String::new(), |n| String::from_utf16_lossy(&i.szDevice[..n]));
                let (mut x, mut y) = (96, 96);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                (*(out.0 as *mut Vec<Screen>)).push(Screen {
                    name,
                    area: rect(i.monitorInfo.rcMonitor),
                    main: i.monitorInfo.dwFlags & 1 != 0,
                    scale: x as f32 / 96.0,
                });
            }
            true.into()
        }
    }
    let mut v: Vec<Screen> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut v as *mut _ as isize)) };
    v.sort_by_key(|s| (s.area.x, s.area.y));
    v
}

// ---- Windows' own taskbar and desktop ----

fn taskbars() -> Vec<HWND> {
    let mut out = Vec::new();
    for name in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(h) = unsafe { FindWindowExW(None, last, name, None) } {
            // Our own tray window carries the same name.
            if pid(h.0 as Key) != std::process::id() {
                out.push(h);
            }
            last = Some(h);
        }
    }
    out
}

pub fn is_taskbar(k: Key) -> bool {
    matches!(class(k).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") && pid(k) != std::process::id()
}

/// Whether Windows' taskbar is to stay hidden.
static AWAY: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Shows or hides Windows' taskbar. While hidden it is also set to hide itself, which frees its strip
/// of the screen.
pub fn taskbar(show: bool) {
    let mut away = AWAY.lock().unwrap();
    *away = !show;
    let bars = taskbars();
    let Some(first) = bars.first() else { return };
    if !show {
        bars.iter().for_each(|h| veil(*h, true));
    }
    unsafe {
        let mut d = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: *first,
            lParam: LPARAM(if show { ABS_ALWAYSONTOP } else { ABS_AUTOHIDE } as isize),
            ..Default::default()
        };
        SHAppBarMessage(ABM_SETSTATE, &mut d);
        for h in bars {
            let _ = ShowWindow(h, if show { SW_SHOWNA } else { SW_HIDE });
            if show {
                veil(h, false);
            }
        }
    }
}

/// Explorer has brought its taskbar back, as it does when a window asks for attention. Telling it once more to
/// hide itself would only bring it back again.
pub fn taskbar_again() {
    // Explorer answers this, and may take its time. Being perfectly clear, the taskbar is not seen meanwhile.
    crate::hands::give("taskbar", || {
        let away = AWAY.lock().unwrap();
        for h in taskbars().into_iter().filter(|_| *away) {
            veil(h, true);
            let _ = unsafe { ShowWindow(h, SW_HIDE) };
        }
    });
}

/// Makes a window perfectly clear, and lets clicks through. Whoever shows it then shows nothing.
fn veil(h: HWND, on: bool) {
    unsafe {
        let old = GetWindowLongW(h, GWL_EXSTYLE);
        let own = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as i32;
        if on {
            if old & own != own {
                SetWindowLongW(h, GWL_EXSTYLE, old | own);
            }
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        } else if old & own != 0 {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongW(h, GWL_EXSTYLE, old & !own);
        }
    }
}

/// Shows or hides the icons on the desktop, as its own menu does, but without saving the choice.
pub fn desktop_icons(show: bool) {
    unsafe {
        let mut view = FindWindowW(w!("Progman"), None)
            .ok()
            .and_then(|p| FindWindowExW(Some(p), None, w!("SHELLDLL_DefView"), None).ok());
        let mut last = None;
        while let (None, Ok(h)) = (view, FindWindowExW(None, last, w!("WorkerW"), None)) {
            view = FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).ok();
            last = Some(h);
        }
        if let Some(list) = view.and_then(|v| FindWindowExW(Some(v), None, w!("SysListView32"), None).ok()) {
            let _ = ShowWindowAsync(list, if show { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

/// Whether this program runs on the desktop the user sees, rather than on one made for a test.
pub fn on_stage() -> bool {
    let mut b = [0u16; 64];
    unsafe {
        let Ok(d) = GetThreadDesktop(GetCurrentThreadId()) else {
            return true;
        };
        let _ = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(b.as_mut_ptr().cast()), 128, None);
    }
    String::from_utf16_lossy(&b).trim_end_matches('\0').eq_ignore_ascii_case("default")
}

/// Puts everything back the way Windows had it. Works without a running shell, so it also cleans up
/// after one that crashed.
pub fn release() {
    for k in all() {
        if noted(k).is_some() {
            if cloaked(k) == 2 || !unsafe { IsWindowVisible(hwnd(k)) }.as_bool() {
                hide(k, false);
            }
            hairline(k, None);
            if !unsafe { GetPropW(hwnd(k), LIFTED) }.is_invalid() {
                drop(k);
            }
        }
    }
    if on_stage() {
        crate::notices::silence(false);
        FOLLOWED.store(true, Ordering::Relaxed);
        follow_mouse(false);
        snapping(true);
        desktop_icons(true);
        // While Windows shuts down it stays hidden, and Windows remembers that: at the next logon it is not seen
        // before the shell is there.
        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
            taskbar(true);
        }
    }
}

/// Sets one picture per monitor, from left to right.
pub fn set_wallpapers(files: &[String]) -> windows::core::Result<()> {
    unsafe {
        let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        let mut list = Vec::new();
        for i in 0..d.GetMonitorDevicePathCount()? {
            let id = d.GetMonitorDevicePathAt(i)?;
            // Monitors that are not connected have no place.
            if let Ok(r) = d.GetMonitorRECT(id) {
                list.push((r.left, id));
            }
        }
        list.sort_by_key(|m| m.0);
        d.SetPosition(DWPOS_FILL)?;
        for (i, (_, id)) in list.iter().enumerate() {
            if let Some(f) = files.get(i.min(files.len().saturating_sub(1))) {
                d.SetWallpaper(*id, &HSTRING::from(f))?;
            }
        }
        Ok(())
    }
}

/// Gives a monitor its picture back when Windows has lost it: it numbers the monitors with a picture of their own, and after one
/// was away for a while its number may be too high to be read when Explorer starts. Then it shows whatever there was before.
/// The entry is still there, though, and says which monitor it is for.
pub fn mend_wallpapers() {
    use windows::Win32::System::Registry::*;
    let read = |name: &str| {
        let mut b = vec![0u16; 2048];
        let mut size = (b.len() * 2) as u32;
        let ok = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Control Panel\Desktop"),
                &HSTRING::from(name),
                RRF_RT_ANY,
                None,
                Some(b.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .is_ok();
        b.truncate(size as usize / 2);
        ok.then_some(b)
    };
    // The picture's path comes after a few numbers, and the monitor's after that.
    let names = |b: Vec<u16>| {
        b[12.min(b.len())..]
            .split(|c| *c == 0)
            .filter(|p| p.len() > 3)
            .map(String::from_utf16_lossy)
            .collect::<Vec<_>>()
    };
    let own = read("TranscodedImageCount").map_or(0, |b| b[0]);
    let (Some(before), true) = (read("TranscodedImageCache").and_then(|b| names(b).into_iter().next()), own > 1) else {
        return;
    };
    let mend = || -> windows::core::Result<()> {
        unsafe {
            let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            for i in 0..d.GetMonitorDevicePathCount()? {
                let id = d.GetMonitorDevicePathAt(i)?;
                let (Ok(_), Ok(now)) = (d.GetMonitorRECT(id), d.GetWallpaper(id)) else { continue };
                let name = id.to_string().unwrap_or_default();
                if now.to_string().unwrap_or_default() != before {
                    continue;
                }
                let mine = (0..16)
                    .filter_map(|n| read(&format!("TranscodedImageCache_{n:03}")).map(names))
                    .find(|p| p.len() > 1 && p[1] == name && p[0] != before && std::path::Path::new(&p[0]).exists());
                if let Some(p) = mine {
                    d.SetWallpaper(id, &HSTRING::from(&p[0]))?;
                }
            }
            Ok(())
        }
    };
    let _ = mend();
}

/// The picture on each monitor, and Windows' long name for that monitor.
pub fn wallpapers() -> Vec<(Rect, String, String)> {
    let read = || -> windows::core::Result<Vec<(Rect, String, String)>> {
        unsafe {
            let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            let mut out = Vec::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let id = d.GetMonitorDevicePathAt(i)?;
                if let (Ok(r), Ok(p)) = (d.GetMonitorRECT(id), d.GetWallpaper(id)) {
                    out.push((rect(r), p.to_string().unwrap_or_default(), id.to_string().unwrap_or_default()));
                    CoTaskMemFree(Some(p.0 as *const _));
                }
            }
            Ok(out)
        }
    };
    read().unwrap_or_default()
}
