//! What was open, and where, so that it comes back after a restart. The list is kept up to date while the PC is in
//! use and left alone while Windows shuts down, when programs close one after the other. At the next logon the shell
//! starts the apps again and gives their windows the places they had.

use crate::gfx::Rect;
use crate::helper;
use std::sync::Mutex;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IShellWindows, IWebBrowser2, PathCreateFromUrlW, ShellWindows};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
use windows::core::{HSTRING, Interface, PWSTR};

const FILE: &str = "session.tsv";

#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    /// The app's identity in the app list, and its program.
    pub key: String,
    pub program: String,
    pub title: String,
    /// The folder, for a window of Explorer.
    pub folder: String,
    /// The monitor's name and the workspace on it. Special ones have no monitor.
    pub monitor: String,
    pub slot: i32,
    pub float: bool,
    pub small: bool,
    pub at: Rect,
}

/// Which workspace each monitor showed.
pub type Views = Vec<(String, i32)>;

/// Windows' number for this logon. A fast start-up keeps counting the time since the last full one, so that says
/// nothing.
fn logon() -> String {
    unsafe {
        let mut token = HANDLE::default();
        let mut s = TOKEN_STATISTICS::default();
        let mut n = 0;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_ok() {
            let _ = GetTokenInformation(
                token,
                TokenStatistics,
                Some(&mut s as *mut _ as *mut _),
                size_of::<TOKEN_STATISTICS>() as u32,
                &mut n,
            );
            let _ = CloseHandle(token);
        }
        format!("{:x}-{:x}", s.AuthenticationId.HighPart, s.AuthenticationId.LowPart)
    }
}

static LAST: Mutex<String> = Mutex::new(String::new());
/// Until when nothing is written down, because the session is about to end.
static ENDING: Mutex<Option<Instant>> = Mutex::new(None);

/// Has Windows tell this program first that it shuts down, before the others begin to close.
pub fn first_to_know() {
    let _ = unsafe { SetProcessShutdownParameters(0x3ff, 0) };
}

/// Has the shell's guard be the last to go. Whoever calls the shutdown off after the shell has gone gets it back.
pub fn last_to_go() -> bool {
    let _ = unsafe { SetProcessShutdownParameters(0x100, 0) };
    loop {
        // Windows may need a moment until it says that it is shutting down.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } == 0 {
            return true;
        }
    }
}

/// The session is about to end. Should someone call that off, things go on as before after a while.
pub fn ending() {
    *ENDING.lock().unwrap() = Some(Instant::now());
}

pub fn save(list: &[Left], views: &Views) {
    if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0
        || ENDING.lock().unwrap().is_some_and(|t| t.elapsed().as_secs() < 90)
    {
        return;
    }
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut text = format!("{}\n", logon());
    for (name, slot) in views {
        text += &format!("view\t{name}\t{slot}\n");
    }
    for l in list {
        text += &format!(
            "window\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{} {} {} {}\n",
            clean(&l.key),
            clean(&l.program),
            clean(&l.title),
            clean(&l.folder),
            l.monitor,
            l.slot,
            l.float as u8,
            l.small as u8,
            l.at.x,
            l.at.y,
            l.at.w,
            l.at.h
        );
    }
    // Written only when something is different.
    let mut last = LAST.lock().unwrap();
    if *last != text && helper::keep(FILE, text.as_bytes()).is_ok() {
        *last = text;
    }
}

fn read(text: &str) -> (String, Vec<Left>, Views) {
    let mut lines = text.lines();
    let id = lines.next().unwrap_or_default().to_string();
    let (mut list, mut views) = (Vec::new(), Vec::new());
    for l in lines {
        let p: Vec<&str> = l.split('\t').collect();
        match p.as_slice() {
            ["view", name, slot] => views.extend(slot.parse().ok().map(|s| (name.to_string(), s))),
            ["window", key, program, title, folder, monitor, slot, float, small, at] => {
                let n: Vec<i32> = at.split(' ').filter_map(|v| v.parse().ok()).collect();
                if let ([x, y, w, h], Ok(slot)) = (n.as_slice(), slot.parse()) {
                    list.push(Left {
                        key: key.to_string(),
                        program: program.to_string(),
                        title: title.to_string(),
                        folder: folder.to_string(),
                        monitor: monitor.to_string(),
                        slot,
                        float: *float == "1",
                        small: *small == "1",
                        at: Rect::new(*x, *y, *w, *h),
                    });
                }
            }
            _ => {}
        }
    }
    (id, list, views)
}

/// What was left open before this logon. Nothing when the shell merely starts anew.
pub fn left() -> Option<(Vec<Left>, Views)> {
    let (id, list, views) = read(&std::fs::read_to_string(helper::cache().join(FILE)).ok()?);
    (id != logon()).then_some((list, views))
}

/// Whether two titles are of the same thing: programs add to them what changes.
pub fn alike(a: &str, b: &str) -> bool {
    let head = |s: &str| s.split([' ', '-', '|', '\u{2014}']).find(|w| w.len() > 2).unwrap_or_default().to_lowercase();
    a == b || (!head(a).is_empty() && head(a) == head(b))
}

/// The folders open in Explorer, by window.
pub fn folders() -> Vec<(isize, String)> {
    let read = || -> windows::core::Result<Vec<(isize, String)>> {
        unsafe {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let mut out = Vec::new();
            for i in 0..all.Count()? {
                let one = || -> windows::core::Result<(isize, String)> {
                    let b: IWebBrowser2 = all.Item(&VARIANT::from(i))?.cast()?;
                    let url = b.LocationURL()?;
                    let (mut path, mut n) = ([0u16; 1024], 1024);
                    PathCreateFromUrlW(
                        &HSTRING::from(String::try_from(&url).unwrap_or_default()),
                        PWSTR(path.as_mut_ptr()),
                        &mut n,
                        0,
                    )?;
                    Ok((b.HWND()?.0 as isize, String::from_utf16_lossy(&path[..n as usize])))
                };
                out.extend(one().ok().filter(|o| !o.1.is_empty()));
            }
            Ok(out)
        }
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_left_open_is_read_back() {
        let l = Left {
            key: "Mozilla.Firefox".into(),
            program: r"C:\ff\firefox.exe".into(),
            title: "News\tand more".into(),
            folder: String::new(),
            monitor: r"\\.\DISPLAY2".into(),
            slot: 3,
            float: true,
            small: false,
            at: Rect::new(-5, 6, 700, 800),
        };
        let line = format!(
            "1-2\nview\t{}\t4\nwindow\t{}\t{}\t{}\t\t{}\t3\t1\t0\t-5 6 700 800\nnonsense\n",
            l.monitor, l.key, l.program, "News and more", l.monitor
        );
        let (id, list, views) = read(&line);
        assert_eq!((id.as_str(), views), ("1-2", vec![(l.monitor.clone(), 4)]));
        assert_eq!(list, [Left { title: "News and more".into(), ..l }]);
        assert!(alike("Inbox - Mail", "Inbox (3) - Mail") && !alike("Inbox - Mail", "Calendar - Mail"));
    }
}
