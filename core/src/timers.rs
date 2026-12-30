//! Timers and reminders set in search: "timer 10 minutes", "remind me at 5pm to call mum". They are kept in a file, so they
//! outlast a restart.

use crate::hub::{Note, Value, post};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::core::w;

/// When each is due, in seconds since 1970, and what for.
static ALL: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
const FILE: &str = "timers.tsv";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn start() {
    let text = std::fs::read_to_string(crate::helper::cache().join(FILE)).unwrap_or_default();
    let old: Vec<(u64, String)> = text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(t, w)| Some((t.parse().ok()?, w.into())))
        .collect();
    old.into_iter().for_each(|(t, w)| wait(t, w));
}

pub fn set(seconds: u64, what: &str) {
    wait(now() + seconds, what.into());
    save();
}

pub fn list() -> Vec<(u64, String)> {
    ALL.lock().unwrap().clone()
}

pub fn stop(due: u64, what: &str) {
    ALL.lock().unwrap().retain(|t| (t.0, &t.1[..]) != (due, what));
    save();
}

fn wait(due: u64, what: String) {
    let mut all = ALL.lock().unwrap();
    all.push((due, what.clone()));
    all.sort();
    drop(all);
    tell();
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
        if now() >= due {
            // It was due while the PC was off. The shell is only just starting.
            std::thread::sleep(Duration::from_secs(4));
        }
        // The PC may sleep meanwhile, so it looks at the clock again now and then.
        while now() < due {
            std::thread::sleep(Duration::from_secs((due - now()).clamp(1, 30)));
            if !ALL.lock().unwrap().iter().any(|t| (t.0, &t.1) == (due, &what)) {
                return;
            }
        }
        stop(due, &what);
        let late = now() - due > 90;
        crate::notices::say(
            if what.starts_with("Timer") { "Time is up" } else { &what },
            &if late {
                format!("This was for {}", crate::when::wall(due as i64))
            } else if what.starts_with("Timer") {
                what.clone()
            } else {
                "You asked to be reminded".into()
            },
        );
        let _ =
            unsafe { PlaySoundW(w!(r"C:\Windows\Media\Alarm03.wav"), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) };
        // The sound goes round. Twice is enough.
        std::thread::sleep(Duration::from_secs(6));
        let _ = unsafe { PlaySoundW(None, None, SND_ASYNC) };
    });
}

/// The time of day of a moment, as the clock on the wall shows it.
pub fn at(due: u64) -> String {
    crate::when::wall(due as i64)
}

fn save() {
    let text: String = ALL.lock().unwrap().iter().map(|(t, w)| format!("{t}\t{w}\n")).collect();
    let file = crate::helper::cache().join(FILE);
    let _ =
        crate::rights::as_user(
            || {
                if text.is_empty() { std::fs::remove_file(file) } else { std::fs::write(file, text) }
            },
        );
    tell();
}

fn tell() {
    let list: Vec<Value> = ALL
        .lock()
        .unwrap()
        .iter()
        .map(|(t, w)| {
            Value::Map(vec![
                ("due".into(), (*t as f64).into()),
                ("at".into(), at(*t).into()),
                ("name".into(), w.clone().into()),
            ])
        })
        .collect();
    post(Note::Values("timers".into(), vec![("count", (list.len() as f64).into()), ("list", Value::List(list))]));
}
