//! Notifications. Windows goes on collecting them, but in silence: its "do not disturb" keeps its own banners
//! away, and what comes in is shown by the shell. A thread sleeps until Windows notes in the registry that an
//! app has sent something; nothing is polled.

use crate::hands;
use crate::hub::{Note, post};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::time::Duration;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, Result, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    /// Windows' number for it; ours are above `OURS`.
    pub id: u32,
    /// The app's name and the one it gives itself.
    pub app: String,
    pub app_id: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970.
    pub at: f64,
}

pub const OURS: u32 = 0xF000_0000;
/// More than anyone reads.
pub const MOST: usize = 40;

static OWN: Mutex<Vec<Notice>> = Mutex::new(Vec::new());
static LAST: Mutex<Vec<Notice>> = Mutex::new(Vec::new());
/// Windows' list is being read for the first time. What the shell has to say waits for that, or all of the list would pass for new.
static FIRST: AtomicBool = AtomicBool::new(false);

/// Lets Windows show its own banners, or keeps them away. The setting is the one of its "do not disturb".
pub fn silence(on: bool) {
    let set = || -> Result<()> {
        type Put = unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT;
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        const HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
        const SETTINGS: GUID = GUID::from_u128(0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f);
        unsafe {
            let u: IUnknown = CoCreateInstance(&HOURS, None, CLSCTX_LOCAL_SERVER)?;
            let mut q = std::ptr::null_mut();
            u.query(&SETTINGS, &mut q).ok()?;
            let table = *(q as *const *const *const c_void);
            let (put, release): (Put, Release) = (
                std::mem::transmute::<*const c_void, Put>(*table.add(4)),
                std::mem::transmute::<*const c_void, Release>(*table.add(2)),
            );
            let r = put(
                q,
                if on {
                    w!("Microsoft.QuietHoursProfile.AlarmsOnly")
                } else {
                    w!("Microsoft.QuietHoursProfile.Unrestricted")
                },
            );
            release(q);
            r.ok()
        }
    };
    if let Err(e) = set() {
        eprintln!("notifications: Windows keeps its own banners: {e}");
    }
}

fn read(l: &UserNotificationListener) -> Result<Vec<Notice>> {
    let mut out = Vec::new();
    for n in l.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
        let one = || -> Result<Notice> {
            let info = n.AppInfo();
            let app = info
                .as_ref()
                .ok()
                .and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok())
                .map(|s| s.to_string_lossy())
                .unwrap_or_default();
            let app_id =
                info.ok().and_then(|a| a.AppUserModelId().ok()).map(|s| s.to_string_lossy()).unwrap_or_default();
            let mut lines: Vec<String> = Vec::new();
            for b in n.Notification()?.Visual()?.Bindings()? {
                for t in b.GetTextElements()? {
                    let t = t.Text()?.to_string_lossy();
                    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !t.is_empty() {
                        lines.push(t);
                    }
                }
                if !lines.is_empty() {
                    break;
                }
            }
            let at = n.CreationTime()?.universal_time as f64 / 1e7 - 11_644_473_600.0;
            let title = if lines.is_empty() { app.clone() } else { lines.remove(0) };
            Ok(Notice { id: n.Id()?, app, app_id, title, body: lines.join("  "), at })
        };
        // One that cannot be read must not hide the others.
        out.extend(one());
    }
    Ok(out)
}

/// Tells the shell what there is now, ours among them, the newest first.
fn tell(theirs: Vec<Notice>) {
    FIRST.store(false, Relaxed);
    *LAST.lock().unwrap() = theirs.clone();
    let mut all = theirs;
    all.extend(OWN.lock().unwrap().iter().cloned());
    all.sort_by(|a, b| b.at.total_cmp(&a.at));
    post(Note::Notices(all));
}

/// Whether something waits to be seen. It may be read on the phone meanwhile, and Windows does not say so.
pub static WAITING: AtomicBool = AtomicBool::new(false);
static BELL: AtomicIsize = AtomicIsize::new(0);

/// Reads the notifications again now.
pub fn look_again() {
    let h = BELL.load(Relaxed);
    if h != 0 {
        let _ = unsafe { SetEvent(HANDLE(h as *mut _)) };
    }
}

pub fn start() {
    FIRST.store(true, Relaxed);
    silence(true);
    let l = UserNotificationListener::Current().and_then(|l| {
        if l.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
            l.RequestAccessAsync()?.join()?;
        }
        Ok(l)
    });
    let Ok(l) = l else {
        eprintln!("notifications: Windows does not let us read them");
        return tell(Vec::new());
    };
    unsafe {
        let mut key = HKEY::default();
        let place = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings");
        let Ok(bell) = CreateEventW(None, false, false, None) else { return };
        let _ = RegOpenKeyExW(HKEY_CURRENT_USER, place, None, KEY_NOTIFY, &mut key);
        BELL.store(bell.0 as isize, Relaxed);
        let mut before: Option<Vec<Notice>> = None;
        let mut rung = true;
        loop {
            let watched = RegNotifyChangeKeyValue(
                key,
                true,
                REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME,
                Some(bell),
                true,
            )
            .is_ok();
            let mut told = false;
            // The note comes a moment before the notification can be read.
            for wait in [0, 40, 160, 600].into_iter().take(if rung { 4 } else { 1 }) {
                std::thread::sleep(Duration::from_millis(wait));
                let Ok(now) = read(&l) else { continue };
                if before.as_ref() != Some(&now) {
                    before = Some(now.clone());
                    tell(now);
                    told = true;
                    break;
                }
            }
            if FIRST.load(Relaxed) {
                tell(Vec::new());
            }
            // What was told just now may be waiting to be seen; the shell says so only once it has heard of it.
            let time = if !watched {
                5_000
            } else if told || WAITING.load(Relaxed) {
                10_000
            } else {
                60_000
            };
            rung = WaitForSingleObject(bell, time) == WAIT_OBJECT_0;
        }
    }
}

/// The number of whatever is only said in passing.
pub const HINT: u32 = u32::MAX;

/// Shows a few words for a moment. They are not kept.
pub fn hint(title: &str, body: &str) {
    post(Note::Hint(Notice {
        id: HINT,
        app: "Tileshell".into(),
        app_id: String::new(),
        title: title.into(),
        body: body.into(),
        at: seconds(),
    }));
}

fn seconds() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// Shows a notification of the shell's own.
pub fn say(title: &str, body: &str) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(OURS);
    let n = Notice {
        id: NEXT.fetch_add(1, Relaxed),
        app: "Tileshell".into(),
        app_id: String::new(),
        title: title.into(),
        body: body.into(),
        at: seconds(),
    };
    let mut own = OWN.lock().unwrap();
    // The same words again take the place of the old ones.
    own.retain(|o| (&o.title, &o.body) != (&n.title, &n.body));
    own.push(n);
    if own.len() > 12 {
        own.remove(0);
    }
    drop(own);
    if !FIRST.load(Relaxed) {
        let last = LAST.lock().unwrap().clone();
        tell(last);
    }
}

/// Takes notifications away for good, here and in Windows. Without a number, all of them.
pub fn dismiss(id: Option<u32>) {
    OWN.lock().unwrap().retain(|n| id.is_some_and(|i| i != n.id));
    let mut last = LAST.lock().unwrap().clone();
    last.retain(|n| id.is_some_and(|i| i != n.id));
    tell(last);
    if id.is_none_or(|i| i < OURS) {
        hands::give(&format!("notice {id:?}"), move || {
            if let Ok(l) = UserNotificationListener::Current() {
                let _ = match id {
                    Some(i) => l.RemoveNotification(i),
                    None => l.ClearNotifications(),
                };
            }
        });
    }
}

/// Notifications that were not there before.
pub fn fresh(now: &[Notice], known: &mut HashSet<u32>) -> Vec<Notice> {
    let new: Vec<Notice> = now.iter().filter(|n| !known.contains(&n.id)).cloned().collect();
    *known = now.iter().map(|n| n.id).collect();
    new
}
