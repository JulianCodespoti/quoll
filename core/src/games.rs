//! Tells games from other programs. Windows keeps a list of those it has recognised, for its Game Bar.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::{HSTRING, PWSTR, w};

/// On that list, or in a folder of games, but not games.
const NOT: [&str; 9] = [
    "java.exe",
    "client.exe",
    "robloxstudiobeta.exe",
    "leagueclientux.exe",
    "leagueclient.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
];

/// Programs that games are started with by shortcuts of their own: `launchers` in windows.lua.
static LAUNCHERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_launchers(names: Vec<String>) {
    *LAUNCHERS.lock().unwrap() = names.into_iter().map(|n| n.to_lowercase()).collect();
}

/// The launcher this program is, by the name of its file.
pub fn launcher(exe: &str) -> Option<String> {
    let name = exe.rsplit('\\').next()?.to_lowercase();
    LAUNCHERS.lock().unwrap().iter().find(|l| name.strip_suffix(".exe") == Some(l.as_str())).cloned()
}

#[derive(Default)]
pub struct Games {
    list: HashSet<String>,
    known: HashMap<String, bool>,
    read: Option<Instant>,
}

impl Games {
    /// A thumbnail must not wake a game, nor wait for the registry.
    pub fn known(&self, exe: &str) -> Option<bool> {
        self.known.get(exe).copied()
    }

    pub fn has(&mut self, exe: &str) -> bool {
        // A game may enter the list only once it runs, so what was not on it is looked up again later.
        let old = self.read.is_none_or(|r| r.elapsed() > Duration::from_secs(60));
        match self.known.get(exe) {
            Some(true) => return true,
            Some(false) if !old => return false,
            _ => {}
        }
        if old {
            self.list = recognised();
            self.read = Some(Instant::now());
            self.known.retain(|_, yes| *yes);
        }
        let yes = by_path(exe).unwrap_or_else(|| self.list.contains(&exe.to_lowercase()));
        self.known.insert(exe.into(), yes);
        yes
    }
}

/// What the path alone tells, if anything.
pub fn by_path(exe: &str) -> Option<bool> {
    let path = exe.to_lowercase();
    let name = path.rsplit('\\').next().unwrap_or_default();
    if NOT.contains(&name) || path.contains("\\program files\\java\\") {
        return Some(false);
    }
    ["\\steamapps\\common\\", "\\xboxgames\\", "\\games\\"].iter().any(|f| path.contains(f)).then_some(true)
}

fn recognised() -> HashSet<String> {
    let mut out = HashSet::new();
    unsafe {
        let mut all = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), None, KEY_READ, &mut all).is_err()
        {
            return out;
        }
        for i in 0.. {
            let (mut name, mut len) = ([0u16; 256], 256);
            if RegEnumKeyExW(all, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            let (mut path, mut size) = ([0u16; 520], 1040);
            let key = HSTRING::from_wide(&name[..len as usize]);
            if RegGetValueW(
                all,
                &key,
                w!("MatchedExeFullPath"),
                RRF_RT_REG_SZ,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .is_ok()
            {
                out.insert(String::from_utf16_lossy(&path[..(size as usize / 2).saturating_sub(1)]).to_lowercase());
            }
        }
        let _ = RegCloseKey(all);
    }
    out
}

/// When a program was started, in seconds since 1970.
pub fn since(pid: u32) -> Option<f64> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let [mut made, mut a, mut b, mut c] = [FILETIME::default(); 4];
        let got = GetProcessTimes(p, &mut made, &mut a, &mut b, &mut c);
        let _ = CloseHandle(p);
        got.ok()?;
        Some((((made.dwHighDateTime as u64) << 32 | made.dwLowDateTime as u64) / 10_000_000) as f64 - 11_644_473_600.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_speak_for_themselves() {
        assert_eq!(by_path(r"C:\Games\Factorio\bin\x64\factorio.exe"), Some(true));
        assert_eq!(by_path(r"C:\Program Files (x86)\Steam\steamapps\common\CloverPit\CloverPit.exe"), Some(true));
        assert_eq!(by_path(r"C:\Program Files\Java\jdk-23\bin\java.exe"), Some(false));
        assert_eq!(by_path(r"C:\Program Files\Epic Games\Launcher\EpicGamesLauncher.exe"), None);
        assert_eq!(by_path(r"C:\Users\me\AppData\Local\Programs\Tern\tern.exe"), None);
    }

    #[test]
    fn a_program_has_a_start() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let began = since(std::process::id()).unwrap();
        assert!(began <= now && now - began < 600.0, "{began} {now}");
    }
}
