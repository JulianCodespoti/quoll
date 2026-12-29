//! The latest screenshots: their pictures, and copying, dragging and deleting them.

use crate::folder::{Bell, Watch};
use crate::hub::{self, Note, Value, post};
use crate::{hands, helper};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::*;
use windows::core::HSTRING;

/// How many are shown, and the size of their pictures in logical pixels.
const COUNT: usize = 6;
const PICTURE: (f32, f32) = (153.0, 96.0);
/// How long a new one is offered on the bar.
const FRESH: Duration = Duration::from_secs(12);

static BELL: OnceLock<Bell> = OnceLock::new();
/// Pixels per logical pixel, in hundredths.
static SCALE: AtomicU32 = AtomicU32::new(100);

pub fn set_scale(k: f32) {
    SCALE.store((k * 100.0).round() as u32, Ordering::Relaxed);
}

pub fn scale() -> f32 {
    SCALE.load(Ordering::Relaxed) as f32 / 100.0
}

/// The size of the pictures, in pixels.
pub fn size() -> (i32, i32) {
    let k = scale();
    ((PICTURE.0 * k).round() as i32, (PICTURE.1 * k).round() as i32)
}

/// Where Windows keeps them. Tests and previews name another folder.
pub fn folder() -> PathBuf {
    if let Some(p) = std::env::var_os("TILESHELL_SHOTS") {
        return p.into();
    }
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_DEFAULT, None) else { return PathBuf::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s.into()
    }
}

struct Shot {
    path: PathBuf,
    at: SystemTime,
    mark: String,
}

fn latest(dir: &Path) -> Vec<Shot> {
    let picture =
        |p: &Path| p.extension().is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| picture(&f.path()))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.0));
    all.truncate(COUNT);
    let (w, _) = size();
    all.into_iter()
        .map(|(at, path)| Shot { mark: format!("{:016x}-{w}", helper::mark(&(&path, at))), path, at })
        .collect()
}

/// The file with the pixels of one picture.
pub fn pixels(mark: &str) -> PathBuf {
    helper::cache().join(format!("shot-{mark}.raw"))
}

/// Drops the pictures of screenshots that are no longer shown.
fn sweep(list: &[Shot]) {
    let end = format!("-{}.raw", size().0);
    for f in std::fs::read_dir(helper::cache()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("shot-") && name.ends_with(&end) && !list.iter().any(|s| pixels(&s.mark) == f.path()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn report(list: &[Shot], fresh: bool) {
    let one = |s: &Shot| {
        let at = s.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as f64;
        let picture = if pixels(&s.mark).exists() { Value::Text(format!("shot:{}", s.mark)) } else { Value::Nil };
        Value::Map(vec![
            ("path".into(), s.path.to_string_lossy().into_owned().into()),
            ("at".into(), at.into()),
            ("picture".into(), picture),
        ])
    };
    post(Note::Values(
        "screenshots".into(),
        vec![("list", Value::List(list.iter().map(one).collect())), ("fresh", fresh.into())],
    ));
}

pub fn start() {
    let dir = folder();
    // Windows makes the folder with the first screenshot.
    let _ = std::fs::create_dir_all(&dir);
    let Some(mut watch) = Watch::new(&dir, false, Some(BELL.get_or_init(Bell::new))) else { return };
    let mut newest = latest(&dir).first().map(|s| s.at);
    let mut until: Option<Instant> = None;
    loop {
        let list = latest(&dir);
        let first = list.first().map(|s| s.at);
        if first > newest {
            until = Some(Instant::now() + FRESH);
        } else if first < newest {
            // The new one has been deleted.
            until = None;
        }
        newest = newest.max(first);
        let (w, h) = size();
        for s in &list {
            let to = pixels(&s.mark);
            if !to.exists() {
                helper::thumbnail(&s.path, w, h, &to);
            }
        }
        sweep(&list);
        until = until.filter(|u| *u > Instant::now());
        report(&list, until.is_some() && !list.is_empty());
        if let Some(names) = watch.wait(until.map(|u| u.saturating_duration_since(Instant::now()))) {
            // A large picture takes a moment to be written.
            watch.gather(names, Duration::from_millis(200));
        }
    }
}

fn ours(path: &str) -> bool {
    Path::new(path).parent() == Some(&folder())
}

/// Puts the picture itself on the clipboard, as a capture does.
pub fn copy(path: &str) {
    let path = path.to_string();
    hands::give("copy", move || {
        helper::ask(&["copy-picture", &path]);
    });
}

/// Takes a part of the screen: onto the clipboard and into the folder.
pub fn capture(r: crate::gfx::Rect) {
    hands::give("capture", move || {
        helper::ask(&["capture", &r.x.to_string(), &r.y.to_string(), &r.w.to_string(), &r.h.to_string()]);
    });
}

/// The same from a photo of the screen, whose corner is at `from`. The photo is done with afterwards. Of the window `of`, the
/// parts below `cards` are taken from itself: whom a message is from is not for everyone who gets a picture of a window.
pub fn capture_from(
    photo: crate::win::Photo,
    from: (i32, i32),
    r: crate::gfx::Rect,
    of: Option<crate::tile::Key>,
    cards: Vec<crate::gfx::Rect>,
) {
    hands::give("capture", move || {
        let photo = photo;
        if let Some(k) = of {
            cards.iter().map(|c| c.cut(r)).filter(|c| !c.empty()).for_each(|c| photo.uncover(k, c, from));
        }
        let file = helper::cache().join("photo.raw");
        match helper::write_part(photo.bmp(), r.x - from.0, r.y - from.1, r.w, r.h, &file) {
            Ok(()) => drop(helper::ask(&[
                "capture",
                &r.x.to_string(),
                &r.y.to_string(),
                &r.w.to_string(),
                &r.h.to_string(),
                &file.to_string_lossy(),
            ])),
            Err(e) => eprintln!("the screenshot failed: {e}"),
        }
    });
}

/// Moves it to the Recycle Bin.
pub fn delete(path: &str) {
    if !ours(path) {
        return;
    }
    hub::alter("screenshots", "list", |v| {
        if let Value::List(l) = v {
            l.retain(
                |s| !matches!(s, Value::Map(m) if m.iter().any(|e| e.0 == "path" && e.1 == Value::Text(path.into()))),
            );
        }
    });
    let path = path.to_string();
    // None takes the place of another.
    hands::give(&format!("delete {path}"), move || {
        helper::ask(&["recycle", &path]);
        // Whatever became of it.
        if let Some(b) = BELL.get() {
            b.ring();
        }
    });
}

static DRAGGING: Mutex<bool> = Mutex::new(false);

/// Hands the file to whatever window the user lets go over. Windows runs a loop of its own until then, so it
/// has a thread of its own, which shares the mouse with the calling one.
pub fn drag(path: &str) {
    let mut busy = DRAGGING.lock().unwrap();
    if *busy || unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
        return;
    }
    let (path, main) = (path.to_string(), unsafe { GetCurrentThreadId() });
    *busy = std::thread::Builder::new()
        .spawn(move || {
            unsafe {
                if OleInitialize(None).is_ok() {
                    let me = GetCurrentThreadId();
                    let _ = AttachThreadInput(me, main, true);
                    let carry = || -> windows::core::Result<()> {
                        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&path), None)?;
                        let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
                        if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 {
                            SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
                        }
                        Ok(())
                    };
                    if let Err(e) = carry() {
                        eprintln!("dragging {path}: {e}");
                    }
                    let _ = AttachThreadInput(me, main, false);
                    OleUninitialize();
                }
            }
            *DRAGGING.lock().unwrap() = false;
        })
        .is_ok();
}
