//! What was copied: the clipboard's history. Text stays in memory only and is gone with the shell. Pictures are
//! kept as files in the cache until then. What a program marks as secret, as password managers do, is not kept.

use crate::hands;
use crate::helper;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{HSTRING, PCWSTR, w};

const TEXT: u32 = 13;
const PIXELS: u32 = 8;
const FILES: u32 = 15;
/// How many are kept, and how much text all together, in bytes.
const MOST: usize = 100;
const ROOM: usize = 1 << 20;
/// The small version of a picture, in pixels at a scale of 1.
pub const SMALL: (i32, i32) = (116, 72);

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Text(String),
    /// Its width and height.
    Picture(i32, i32),
    Files(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub id: u64,
    pub what: What,
    pub at: f64,
}

static CLIPS: Mutex<Vec<Clip>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
/// Set while the shell itself puts something back.
static PASTING: AtomicBool = AtomicBool::new(false);

pub fn picture(id: u64) -> PathBuf {
    helper::cache().join(format!("clip-{id}.png"))
}

/// The pixels of its small version.
pub fn small(id: u64) -> PathBuf {
    helper::cache().join(format!("clip-{id}.raw"))
}

/// Starts listening. Pictures of the shell before this one go.
pub fn start(host: HWND) {
    for f in std::fs::read_dir(helper::cache()).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("clip-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
    let _ = unsafe { AddClipboardFormatListener(host) };
}

pub fn list() -> Vec<Clip> {
    CLIPS.lock().unwrap().clone()
}

/// The clipboard has something new.
pub fn changed() {
    hands::give("clipboard", || {
        // Programs often write in several steps.
        std::thread::sleep(Duration::from_millis(40));
        if PASTING.swap(false, Relaxed) {
            return;
        }
        if let Some(what) = read() {
            keep(what);
        }
    });
}

/// Opens the clipboard, which another program may just be using.
pub fn open() -> bool {
    (0..20).any(|_| {
        unsafe { OpenClipboard(None) }.is_ok() || {
            std::thread::sleep(Duration::from_millis(10));
            false
        }
    })
}

fn secret() -> bool {
    unsafe {
        let there = |name: PCWSTR| IsClipboardFormatAvailable(RegisterClipboardFormatW(name)).is_ok();
        if there(w!("ExcludeClipboardContentFromMonitorProcessing")) || there(w!("Clipboard Viewer Ignore")) {
            return true;
        }
        let allowed = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        GetClipboardData(allowed).ok().is_some_and(|h| {
            let p = GlobalLock(HGLOBAL(h.0)) as *const u32;
            let no = !p.is_null() && *p == 0;
            let _ = GlobalUnlock(HGLOBAL(h.0));
            no
        })
    }
}

fn read() -> Option<What> {
    if !open() {
        return None;
    }
    let what = unsafe {
        if secret() {
            None
        } else if IsClipboardFormatAvailable(FILES).is_ok() {
            GetClipboardData(FILES).ok().and_then(|h| {
                let drop = HDROP(h.0);
                let name = |i: u32| {
                    let mut b = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                    let n = DragQueryFileW(drop, i, Some(&mut b)) as usize;
                    String::from_utf16_lossy(&b[..n])
                };
                // All of them or none: whoever pastes the entry and then deletes what was copied must not lose any.
                let n = DragQueryFileW(drop, u32::MAX, None);
                (n > 0 && n <= 20_000).then(|| What::Files((0..n).map(name).collect()))
            })
        } else if IsClipboardFormatAvailable(TEXT).is_ok() {
            GetClipboardData(TEXT).ok().and_then(|h| {
                let h = HGLOBAL(h.0);
                let p = GlobalLock(h) as *const u16;
                if p.is_null() {
                    return None;
                }
                let len = (0..GlobalSize(h) / 2).take_while(|i| *p.add(*i) != 0).count();
                // More than this is a file someone copied by accident.
                let s = (len < ROOM / 4).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                let _ = GlobalUnlock(h);
                s.filter(|s| !s.trim().is_empty()).map(What::Text)
            })
        } else if IsClipboardFormatAvailable(PIXELS).is_ok() {
            Some(What::Picture(0, 0))
        } else {
            None
        }
    };
    let _ = unsafe { CloseClipboard() };
    what
}

fn keep(mut what: What) {
    let id = NEXT.fetch_add(1, Relaxed);
    if let What::Picture(w, h) = &mut what {
        // Pictures are large, so a process of its own takes them.
        let k = crate::shots::scale();
        let side = |v: i32| ((v as f32 * k).round() as i32).to_string();
        if !helper::ask(&[
            "take-picture",
            &picture(id).to_string_lossy(),
            &small(id).to_string_lossy(),
            &side(SMALL.0),
            &side(SMALL.1),
        ]) {
            return;
        }
        let size = std::fs::read_to_string(small(id).with_extension("size")).unwrap_or_default();
        let _ = std::fs::remove_file(small(id).with_extension("size"));
        let Some((a, b)) = size.split_once(' ') else { return };
        (*w, *h) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
    }
    let mut clips = CLIPS.lock().unwrap();
    // Copied once more, it moves to the front.
    clips.retain(|c| !matches!(c.what, What::Text(_) | What::Files(_)) || c.what != what);
    clips.insert(
        0,
        Clip { id, what, at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() },
    );
    let (mut sum, mut n) = (0, 0);
    let mut old = Vec::new();
    clips.retain(|c| {
        n += 1;
        sum += match &c.what {
            What::Text(t) => t.len(),
            What::Files(f) => f.iter().map(|f| f.len() + 24).sum(),
            _ => 200,
        };
        let stays = n <= MOST && (sum <= ROOM || n == 1);
        if !stays {
            old.push(c.id);
        }
        stays
    });
    drop(clips);
    old.into_iter().for_each(wipe);
    crate::hub::post(crate::hub::Note::Copied);
}

fn wipe(id: u64) {
    let _ = std::fs::remove_file(picture(id));
    let _ = std::fs::remove_file(small(id));
}

pub fn forget(id: Option<u64>) {
    let mut clips = CLIPS.lock().unwrap();
    let gone: Vec<u64> = clips.iter().filter(|c| id.is_none_or(|i| i == c.id)).map(|c| c.id).collect();
    clips.retain(|c| !gone.contains(&c.id));
    drop(clips);
    gone.into_iter().for_each(wipe);
}

/// Puts one back on the clipboard, and in front of the others.
pub fn put(id: u64) -> bool {
    let mut clips = CLIPS.lock().unwrap();
    let Some(n) = clips.iter().position(|c| c.id == id) else { return false };
    let c = clips.remove(n);
    clips.insert(0, c.clone());
    drop(clips);
    PASTING.store(true, Relaxed);
    let done = match c.what {
        What::Text(t) => crate::act::copy(&t),
        What::Picture(..) => helper::ask(&["copy-picture", &picture(id).to_string_lossy()]),
        What::Files(f) => copy_files(&f),
    };
    if !done {
        // Nothing was copied, so the next copy is one by the user.
        PASTING.store(false, Relaxed);
    }
    done
}

/// The layout Explorer uses for copied files: a header, then the names, each ended by a zero.
fn copy_files(files: &[String]) -> bool {
    let mut b: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    for f in files {
        b.extend(HSTRING::from(f).iter().chain([&0]).flat_map(|c| c.to_le_bytes()));
    }
    b.extend([0, 0]);
    if !open() {
        return false;
    }
    unsafe {
        let _ = EmptyClipboard();
        if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, b.len()) {
            std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(m) as *mut u8, b.len());
            let _ = GlobalUnlock(m);
            let _ = SetClipboardData(FILES, Some(HANDLE(m.0)));
        }
        let _ = CloseClipboard();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_copied_again_moves_to_the_front_and_the_oldest_go() {
        forget(None);
        for t in ["one", "two", "one"] {
            keep(What::Text(t.into()));
        }
        assert_eq!(
            list().iter().map(|c| c.what.clone()).collect::<Vec<_>>(),
            [What::Text("one".into()), What::Text("two".into())]
        );
        for n in 0..150 {
            keep(What::Text(format!("text {n}")));
        }
        assert_eq!(list().len(), MOST);
        keep(What::Text("x".repeat(ROOM - 10)));
        assert!(list().len() < 5);
        forget(None);
        assert!(list().is_empty());
    }
}
