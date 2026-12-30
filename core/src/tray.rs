//! Icons that background programs put beside the clock. They are sent to whichever window carries the
//! taskbar's name, so the shell opens one of that name in front of Windows' own, keeps a copy of each
//! icon and passes every message on.

use crate::gfx::Image;
use crate::hub::{Note, Value, post};
use crate::wnd;
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Side of the pictures kept, in pixels.
const SIDE: i32 = 32;

/// The part of a notice that stays the same on every version of Windows: 32-bit fields throughout.
#[repr(C)]
#[derive(Clone, Copy)]
struct Wire {
    magic: u32,
    message: u32,
    size: u32,
    window: u32,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
}

struct Icon {
    window: u32,
    id: u32,
    callback: u32,
    version: u32,
    tip: String,
    /// The path of its program; empty when Windows keeps that to itself.
    program: String,
    /// It runs as administrator.
    admin: bool,
    hidden: bool,
    /// Changes with the picture, so that nobody shows an old one.
    turn: u32,
}

#[derive(Default)]
struct Tray {
    window: HWND,
    icons: Vec<Icon>,
    turn: u32,
}

thread_local! {
    static TRAY: RefCell<Tray> = RefCell::default();
}

/// Windows' own tray, behind ours.
fn real() -> Option<HWND> {
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(None, last, w!("Shell_TrayWnd"), None) } {
        if wnd::pid(h.0 as isize) != std::process::id() {
            return Some(h);
        }
        last = Some(h);
    }
    None
}

fn picture(icon: HICON) -> Option<Image> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE,
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0).ok()?;
        let old = SelectObject(dc, bmp.into());
        let ok = DrawIconEx(dc, 0, 0, icon, SIDE, SIDE, 0, None, DI_NORMAL).is_ok();
        let _ = GdiFlush();
        let mut out: Vec<u32> = std::slice::from_raw_parts(px as *const u32, (SIDE * SIDE) as usize).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        // Old icons carry no transparency of their own.
        if out.iter().all(|p| p >> 24 == 0) {
            out.iter_mut().filter(|p| **p != 0).for_each(|p| *p |= 0xff000000);
        }
        ok.then_some(Image { w: SIDE, h: SIDE, px: out })
    }
}

impl Tray {
    fn take(&mut self, d: &Wire) {
        let at = self.icons.iter().position(|i| (i.window, i.id) == (d.window, d.id));
        match d.message {
            // Add and modify.
            0 | 1 => {
                let i = at.unwrap_or_else(|| {
                    self.icons.push(Icon {
                        window: d.window,
                        id: d.id,
                        callback: 0,
                        version: 0,
                        tip: String::new(),
                        program: wnd::program(d.window as isize),
                        admin: wnd::above(wnd::pid(d.window as isize)),
                        hidden: false,
                        turn: 0,
                    });
                    self.icons.len() - 1
                });
                let i = &mut self.icons[i];
                if d.flags & 1 != 0 {
                    i.callback = d.callback;
                }
                if d.flags & 4 != 0 {
                    let n = d.tip.iter().position(|c| *c == 0).unwrap_or(128);
                    i.tip = String::from_utf16_lossy(&d.tip[..n]);
                }
                if d.flags & 8 != 0 && d.state_mask & 1 != 0 {
                    i.hidden = d.state & 1 != 0;
                }
                if d.flags & 2 != 0 && d.icon != 0 {
                    if let Some(p) = picture(HICON(d.icon as usize as *mut _)) {
                        self.turn += 1;
                        i.turn = self.turn;
                        post(Note::Picture(format!("tray:{}:{}:{}", i.window, i.id, i.turn), p.w, p.px));
                    }
                }
            }
            2 => {
                if let Some(i) = at {
                    self.icons.remove(i);
                }
            }
            4 => {
                if let Some(i) = at {
                    self.icons[i].version = d.version;
                }
            }
            _ => return,
        }
        self.report();
    }

    fn report(&mut self) {
        // A program that was killed leaves its icon behind.
        self.icons.retain(|i| wnd::alive(i.window as isize));
        // Windows' own sound icon says nothing about how to call it, and a line that does nothing is of no use.
        let mut list: Vec<(String, Value)> = self
            .icons
            .iter()
            .filter(|i| !i.hidden && i.turn > 0 && i.callback != 0)
            .map(|i| {
                let tip = i.tip.lines().next().unwrap_or_default().trim();
                // Many icons have no text; the program's name will do.
                let tip = if tip.is_empty() { wnd::app_name(&i.program) } else { tip.to_string() };
                (
                    tip.to_lowercase(),
                    Value::Map(vec![
                        ("id".into(), format!("{}:{}", i.window, i.id).into()),
                        ("name".into(), tip.into()),
                        ("icon".into(), format!("tray:{}:{}:{}", i.window, i.id, i.turn).into()),
                        ("admin".into(), i.admin.into()),
                        // Explorer's own, such as the one for removing drives, cannot be ended by themselves.
                        (
                            "quits".into(),
                            (!i.program.is_empty() && !i.program.to_lowercase().ends_with(r"\explorer.exe")).into(),
                        ),
                    ]),
                )
            })
            .collect();
        // Always in the same order, whoever was first to announce itself.
        list.sort_by(|a, b| a.0.cmp(&b.0));
        let list: Vec<Value> = list.into_iter().map(|l| l.1).collect();
        post(Note::Values("tray".into(), vec![("count", (list.len() as f64).into()), ("list", Value::List(list))]));
    }
}

/// Hands something on to Explorer's own taskbar. When Explorer is busy, nobody waits for it: for as long as that takes nothing
/// of the shell's would move, and what its hidden taskbar shows matters to no one.
unsafe fn pass(to: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let mut said = 0;
        let done = SendMessageTimeoutW(to, msg, wp, lp, SMTO_ABORTIFHUNG, 60, Some(&mut said));
        LRESULT(if done.0 != 0 { said as isize } else { 1 })
    }
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COPYDATA => {
                let c = &*(lp.0 as *const COPYDATASTRUCT);
                // An icon's place on the screen: menus open at the pointer, which is on our own icon.
                if c.dwData == 3 {
                    let (x, y) = wnd::pointer();
                    let message = *(c.lpData as *const u32).add(1);
                    return LRESULT(if message == 1 {
                        x as u16 as isize | (y as u16 as isize) << 16
                    } else {
                        (x + 1) as u16 as isize | ((y + 1) as u16 as isize) << 16
                    });
                }
                let out = match real() {
                    Some(r) => pass(r, msg, wp, lp),
                    None => LRESULT(1),
                };
                if c.dwData == 1 && c.cbData as usize >= size_of::<Wire>() {
                    let d = std::ptr::read_unaligned(c.lpData as *const Wire);
                    TRAY.with_borrow_mut(|t| t.take(&d));
                }
                out
            }
            // Everything else that is meant for the taskbar goes to the taskbar.
            WM_COMMAND | WM_USER..=0x7fff => match real() {
                Some(r) => pass(r, msg, wp, lp),
                None => LRESULT(0),
            },
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

/// Opens our tray and asks every program to announce its icon again.
pub fn start() {
    unsafe {
        let class =
            WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&class);
        let Ok(h) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Shell_TrayWnd"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        ) else {
            return;
        };
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        TRAY.with_borrow_mut(|t| t.window = h);
        first();
        announce();
        // From here on a new taskbar is noticed.
        again();
    }
}

/// The windows that the icons belong to.
pub fn windows() -> Vec<isize> {
    TRAY.with_borrow(|t| t.icons.iter().map(|i| i.window as isize).collect())
}

/// The icons as text, for `tileshell state`.
pub fn state() -> String {
    TRAY.with_borrow(|t| {
        t.icons
            .iter()
            .map(|i| {
                format!(
                    "tray {} {:?}{}\n",
                    wnd::app_name(&i.program),
                    i.tip.lines().next().unwrap_or_default(),
                    if i.callback == 0 {
                        " deaf"
                    } else if i.hidden {
                        " hidden"
                    } else {
                        ""
                    }
                )
            })
            .collect()
    })
}

/// The window behind an icon, by the name the widgets have for it.
pub fn window(id: &str) -> Option<isize> {
    TRAY.with_borrow(|t| t.icons.iter().find(|i| format!("{}:{}", i.window, i.id) == id).map(|i| i.window as isize))
}

/// The icon of a program that can be clicked, by the number of its process.
pub fn icon_of(pid: u32) -> Option<String> {
    TRAY.with_borrow(|t| {
        let fits = |i: &&Icon| !i.hidden && i.callback != 0 && wnd::pid(i.window as isize) == pid;
        t.icons.iter().find(fits).map(|i| format!("{}:{}", i.window, i.id))
    })
}

/// Tells the widgets about the icons again.
pub fn refresh() {
    TRAY.with_borrow_mut(Tray::report);
}

/// Makes sure programs find our window before Windows' own.
pub fn first() {
    let h = TRAY.with_borrow(|t| t.window);
    if !h.is_invalid() {
        let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

/// Takes away the icons of programs that were killed, and stays the taskbar that programs find: Explorer puts its own in front
/// now and then, unseen. Nobody tells of either.
pub fn sweep() {
    let own = TRAY.with_borrow(|t| t.window);
    if !own.is_invalid() && unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_ok_and(|h| h != own) {
        crate::bench::trace(|| "Explorer's taskbar was in front of ours".into());
        first();
    }
    TRAY.with_borrow_mut(|t| {
        if t.icons.iter().any(|i| !wnd::alive(i.window as isize)) {
            t.report()
        }
    });
}

/// Explorer has shown its taskbar. When that is a new one, programs have told it about their icons, and tell us too. True for a new one.
pub fn again() -> bool {
    static LAST: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    if TRAY.with_borrow(|t| t.window.is_invalid()) {
        return false;
    }
    let now = real().map_or(0, |h| h.0 as isize);
    let last = LAST.swap(now, std::sync::atomic::Ordering::Relaxed);
    first();
    let new = last != 0 && now != 0 && now != last;
    if new {
        announce();
    }
    new
}

fn announce() {
    unsafe {
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0));
    }
}

pub fn stop() {
    let h = TRAY.with_borrow_mut(|t| std::mem::take(&mut t.window));
    if !h.is_invalid() {
        let _ = unsafe { DestroyWindow(h) };
    }
}

/// Clicks an icon the way the taskbar would, once whatever the click was made in is closed. Its program comes forward in no time at all, and must not
/// be taken for one that does so on its own.
pub fn click(id: &str, menu: bool) {
    CLICK.set(Some((id.to_string(), menu)));
}

thread_local! {
    static CLICK: std::cell::Cell<Option<(String, bool)>> = const { std::cell::Cell::new(None) };
}

pub fn clicked() -> Option<(String, bool)> {
    CLICK.take()
}

pub fn send_click(id: &str, menu: bool) {
    let found = TRAY.with_borrow(|t| {
        t.icons.iter().find(|i| format!("{}:{}", i.window, i.id) == id).map(|i| (i.window, i.id, i.callback, i.version))
    });
    let Some((window, id, callback, version)) = found.filter(|f| f.2 != 0) else {
        return;
    };
    let h = wnd::hwnd(window as isize);
    let (x, y) = wnd::pointer();
    let send = |event: u32| {
        let (wp, lp) = if version >= 4 {
            ((x as u16 as usize) | (y as u16 as usize) << 16, event as isize | (id as isize) << 16)
        } else {
            (id as usize, event as isize)
        };
        let _ = unsafe { PostMessageW(Some(h), callback, WPARAM(wp), LPARAM(lp)) };
    };
    // The program may bring its window or menu to the front.
    crate::keys::nudge();
    let may = unsafe { AllowSetForegroundWindow(wnd::pid(window as isize)) };
    crate::bench::trace(|| format!("click for an icon of {window}: {may:?}"));
    if menu {
        send(WM_RBUTTONDOWN);
        send(WM_RBUTTONUP);
        if version >= 3 {
            send(WM_CONTEXTMENU);
        }
    } else {
        send(WM_LBUTTONDOWN);
        send(WM_LBUTTONUP);
        if version >= 3 {
            // NIN_SELECT
            send(WM_USER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_have_the_layout_windows_sends() {
        assert_eq!(std::mem::offset_of!(Wire, tip), 32);
        assert_eq!(std::mem::offset_of!(Wire, state), 288);
        assert_eq!(std::mem::offset_of!(Wire, version), 808);
    }
}
