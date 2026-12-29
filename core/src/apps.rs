//! Everything that can be started or set: apps from every place Windows and the game shops record them, and
//! the pages of Windows' settings. Runs in the helper process, except for `changed`.

use crate::art;
use crate::helper::{bytes, cache, icon, mark, take};
use crate::hub::Value;
use crate::json;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_FileDescription, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath, PKEY_Software_ProductName,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_DIGITIZER};
use windows::core::{Error, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// The program that opens web pages.
pub fn browser() -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            w!("https"),
            w!("open"),
            Some(PWSTR(b.as_mut_ptr())),
            &mut n,
        )
    }
    .ok()
    .ok()?;
    Some(String::from_utf16_lossy(&b[..n.saturating_sub(1) as usize])).filter(|p| Path::new(p).exists())
}

const UNINSTALL: [(HKEY, &str); 3] = [
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
];

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Key> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k) }.ok().ok()?;
        Some(Key(k))
    }

    /// When a key was last added or removed below this one.
    fn changed(&self) -> u64 {
        let mut t = FILETIME::default();
        let _ = unsafe {
            RegQueryInfoKeyW(self.0, None, None, None, None, None, None, None, None, None, None, Some(&mut t))
        };
        (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
    }

    fn below(&self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let (mut name, mut len) = ([0u16; 260], 260);
            if unsafe {
                RegEnumKeyExW(
                    self.0,
                    out.len() as u32,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .is_err()
            {
                return out;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }

    fn text(&self, below: &str, value: &str) -> String {
        let (mut b, mut size) = ([0u16; 1024], 2048);
        let got = unsafe {
            RegGetValueW(
                self.0,
                &HSTRING::from(below),
                &HSTRING::from(value),
                RRF_RT_REG_SZ,
                None,
                Some(b.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if got.is_err() {
            String::new()
        } else {
            String::from_utf16_lossy(&b[..(size as usize / 2).saturating_sub(1)]).trim().to_string()
        }
    }

    fn number(&self, below: &str, value: &str) -> Option<u32> {
        let (mut n, mut size) = (0u32, 4);
        unsafe {
            RegGetValueW(
                self.0,
                &HSTRING::from(below),
                &HSTRING::from(value),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut n).cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(n)
    }
}

/// The folders shortcuts are kept in, each with how many levels of folders to look into.
fn places() -> Vec<(PathBuf, usize)> {
    let known =
        [(FOLDERID_Programs, 8), (FOLDERID_CommonPrograms, 8), (FOLDERID_Desktop, 2), (FOLDERID_PublicDesktop, 2)];
    known
        .iter()
        .filter_map(|(id, deep)| {
            Some((PathBuf::from(take(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?)), *deep))
        })
        .collect()
}

fn links() -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let mut out = Vec::new();
    for (root, deep) in places() {
        let mut open = vec![(root, 0)];
        while let Some((dir, level)) = open.pop() {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() && level < deep => open.push((e.path(), level + 1)),
                    Ok(t) if t.is_file() && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) => {
                        out.push((e.path(), e.metadata().and_then(|m| m.modified()).ok()))
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// A number that is another one as soon as something was installed or removed.
fn signature() -> u64 {
    let mut links = links();
    links.sort();
    let keys = UNINSTALL.iter().copied().chain([
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages",
        ),
    ]);
    let keys: Vec<u64> = keys.map(|(root, path)| Key::open(root, path).map_or(0, |k| k.changed())).collect();
    let mut games = manifests();
    games.sort();
    let mut unpacked: Vec<PathBuf> =
        shelves().iter().flat_map(std::fs::read_dir).flatten().flatten().map(|e| e.path()).collect();
    unpacked.sort();
    // The number at the end changes when this file learns something new.
    mark(&(links, keys, games, unpacked, 3))
}

/// Whether apps have come or gone since the list was made. Takes a few milliseconds, so not for the main thread.
pub fn changed() -> bool {
    let read = |f: &str| std::fs::read_to_string(cache().join(f)).unwrap_or_default();
    read("apps.sig") != signature().to_string()
}

/// Shortcuts that open documentation or remove software are not apps.
fn is_noise(name: &str, id: &str) -> bool {
    // An app from the Store is one, whatever its name: "Get Help".
    if id.contains('!') {
        return false;
    }
    let n = name.to_lowercase();
    let ends = [".url", ".txt", ".html", ".chm", ".pdf"];
    n.contains("uninstall")
        || n.starts_with("readme")
        || n.ends_with(" help")
        || n.ends_with(" documentation")
        || n.ends_with(" website")
        || id.starts_with("http")
        || ends.iter().any(|e| id.to_lowercase().ends_with(e))
}

struct Found {
    name: String,
    /// What starts it: a name in Windows' app list, or `file:` and a path.
    id: String,
    /// The program behind it; empty when that is not known, or when it is only a host for something else.
    program: String,
    item: IShellItem,
}

fn text(item: &IShellItem, key: &PROPERTYKEY) -> String {
    let read = || unsafe { item.cast::<IShellItem2>()?.GetString(key) };
    read().map(take).unwrap_or_default().replace(['\t', '\n'], " ")
}

/// A name without the differences that do not make another app: "BlitzPremium" and "Blitz Premium".
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether a program was removed. Places such as File Explorer have no file, so they cannot be gone.
fn gone(program: &str) -> bool {
    program.get(1..3) == Some(r":\")
        && std::fs::metadata(program).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Part of Windows itself.
fn system(path: &str) -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    !root.is_empty() && path.to_lowercase().starts_with(&root)
}

/// Shortcuts in the Start menu, on the desktop, and in folders there up to two levels down.
fn shortcuts() -> Vec<Found> {
    let read = |p: PathBuf| {
        let name = p.file_stem()?.to_str()?.trim_end_matches(" - Shortcut").to_string();
        if !p.extension()?.eq_ignore_ascii_case("lnk") {
            return None;
        }
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(p.as_path()), None) }.ok()?;
        let program = text(&item, &PKEY_Link_TargetParsingPath);
        let starts = Path::new(&program)
            .extension()
            .is_some_and(|e| ["exe", "bat", "cmd", "msc"].iter().any(|k| e.eq_ignore_ascii_case(k)));
        if !starts || !Path::new(&program).exists() {
            return None;
        }
        // With something to run, a program that runs scripts is a host for it. The rest of Windows' own
        // programs are in its list already.
        let host = !text(&item, &PKEY_Link_Arguments).is_empty();
        let runs = ["wscript", "cscript", "cmd", "powershell", "explorer"]
            .iter()
            .any(|h| Path::new(&program).file_stem().is_some_and(|s| s.eq_ignore_ascii_case(h)));
        if system(&program) && !(host && runs) {
            return None;
        }
        Some(Found {
            name,
            id: format!("file:{}", p.display()),
            program: if host { String::new() } else { program },
            item,
        })
    };
    links().into_iter().filter_map(|l| read(l.0)).collect()
}

/// Programs that have told Windows where they are. Many entries are parts of other programs; an app is
/// one whose file carries the product's own name.
fn registered() -> Vec<Found> {
    let mut out = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(root, w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"), None, KEY_READ, &mut key)
                .is_err()
            {
                continue;
            }
            for n in 0.. {
                let (mut name, mut len) = ([0u16; 260], 260);
                if RegEnumKeyExW(key, n, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                    break;
                }
                let (mut path, mut size) = ([0u16; 1024], 2048);
                if RegGetValueW(
                    key,
                    PCWSTR(name.as_ptr()),
                    None,
                    RRF_RT_REG_SZ,
                    None,
                    Some(path.as_mut_ptr().cast()),
                    Some(&mut size),
                )
                .is_err()
                {
                    continue;
                }
                let path = PWSTR(path.as_mut_ptr()).to_string().unwrap_or_default().trim_matches('"').to_string();
                if system(&path)
                    || path.contains(r"\WindowsApps\")
                    || path.contains(r"\Internet Explorer\")
                    || !path.to_lowercase().ends_with(".exe")
                    || !Path::new(&path).exists()
                {
                    continue;
                }
                let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(&path), None) else {
                    continue;
                };
                let (what, product) = (text(&item, &PKEY_FileDescription), text(&item, &PKEY_Software_ProductName));
                if !what.is_empty() && what == product {
                    out.push(Found { name: what, id: format!("file:{path}"), program: path, item });
                }
            }
            let _ = RegCloseKey(key);
        }
    }
    out
}

/// The files in which Steam and Epic note what is installed.
fn manifests() -> Vec<PathBuf> {
    let files = |dir: PathBuf, kind: &str| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == kind))
            .collect::<Vec<_>>()
    };
    let mut out = files(
        PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default())
            .join(r"Epic\EpicGamesLauncher\Data\Manifests"),
        "item",
    );
    let steam =
        Key::open(HKEY_CURRENT_USER, r"Software\Valve\Steam").map(|k| k.text("", "SteamPath")).unwrap_or_default();
    if !steam.is_empty() {
        let list = std::fs::read_to_string(Path::new(&steam).join("steamapps/libraryfolders.vdf")).unwrap_or_default();
        let mut roots: Vec<PathBuf> = list.lines().filter_map(|l| field(l, "path")).map(PathBuf::from).collect();
        roots.push(steam.into());
        let mut seen = std::collections::HashSet::new();
        for r in roots {
            if seen.insert(r.to_string_lossy().to_lowercase().replace('/', "\\")) {
                out.extend(files(r.join("steamapps"), "acf"));
            }
        }
    }
    out
}

/// The value on a line such as `"name"  "Portal"`.
fn field(line: &str, key: &str) -> Option<String> {
    let mut p = line.trim().strip_prefix('"')?.splitn(2, '"');
    (p.next()? == key).then_some(())?;
    Some(p.next()?.trim().strip_prefix('"')?.strip_suffix('"')?.replace("\\\\", "\\"))
}

fn item(path: &str) -> Option<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()
}

/// The largest program in a folder: for a game, the game.
fn largest(dir: &Path) -> Option<PathBuf> {
    programs(dir, 4).into_iter().max_by_key(|p| std::fs::metadata(p).map_or(0, |m| m.len()))
}

fn steam() -> Vec<Found> {
    let icons: Vec<Key> = UNINSTALL.iter().filter_map(|(root, path)| Key::open(*root, path)).collect();
    let read = |p: PathBuf| {
        let text = std::fs::read_to_string(&p).ok()?;
        let get = |k: &str| text.lines().find_map(|l| field(l, k));
        let (id, name) = (get("appid")?, get("name")?);
        // Parts that games share are not games.
        if ["Redistributable", "Proton ", "Steam Linux Runtime"].iter().any(|n| name.contains(n)) {
            return None;
        }
        let dir = p.parent()?.join("common").join(get("installdir")?);
        let picture = icons
            .iter()
            .map(|k| k.text(&format!("Steam App {id}"), "DisplayIcon"))
            .find(|i| Path::new(i).exists())
            .or_else(|| Some(largest(&dir)?.to_string_lossy().into_owned()));
        let item = item(&picture.unwrap_or_else(|| dir.to_string_lossy().into_owned()))?;
        Some(Found { name, id: format!("file:steam://rungameid/{id}"), program: String::new(), item })
    };
    manifests().into_iter().filter(|p| p.extension().is_some_and(|e| e == "acf")).filter_map(read).collect()
}

fn epic() -> Vec<Found> {
    let read = |p: PathBuf| {
        let j = json::parse(&std::fs::read_to_string(p).ok()?)?;
        let Value::Map(j) = j else { return None };
        let get = |k: &str| {
            j.iter().find_map(|(n, v)| match v {
                Value::Text(s) if n == k => Some(s.clone()),
                _ => None,
            })
        };
        let program =
            Path::new(&get("InstallLocation")?).join(get("LaunchExecutable")?).to_string_lossy().replace('/', "\\");
        Some(Found {
            name: get("DisplayName")?,
            id: format!("file:com.epicgames.launcher://apps/{}?action=launch&silent=true", get("AppName")?),
            item: item(&program)?,
            program,
        })
    };
    manifests().into_iter().filter(|p| p.extension().is_some_and(|e| e == "item")).filter_map(read).collect()
}

/// Whether a program has windows, as opposed to one for the terminal.
fn windowed(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> std::io::Result<bool> {
        let mut f = std::fs::File::open(path)?;
        let mut b = [0u8; 64];
        f.read_exact(&mut b)?;
        f.seek(SeekFrom::Start(u32::from_le_bytes(b[60..64].try_into().unwrap()) as u64 + 92))?;
        let mut kind = [0u8; 2];
        f.read_exact(&mut kind)?;
        Ok(b[..2] == *b"MZ" && kind == [2, 0])
    };
    read().unwrap_or(false)
}

/// Programs that serve another one: installers, crash reporters and the like.
fn servant(path: &Path) -> bool {
    let n = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let p = path.to_string_lossy().to_lowercase();
    [
        "unins",
        "setup",
        "install",
        "updat",
        "redist",
        "crash",
        "helper",
        "report",
        "service",
        "dxweb",
        "oalinst",
        "elevat",
        "prereq",
        "cefprocess",
        "subprocess",
        "webview",
        "notification",
        "handler",
        "compatib",
    ]
    .iter()
    .any(|w| n.contains(w))
        || p.contains(r"\package cache\")
        || p.contains(r"\_commonredist\")
}

fn programs(dir: &Path, deep: usize) -> Vec<PathBuf> {
    let (mut out, mut open, mut left) = (Vec::new(), vec![(dir.to_path_buf(), 0)], 6000);
    while let Some((dir, level)) = open.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            left -= 1;
            if left == 0 {
                return out;
            }
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() && level < deep => open.push((p, level + 1)),
                Ok(t)
                    if t.is_file()
                        && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))
                        && !servant(&p)
                        && windowed(&p) =>
                {
                    out.push(p)
                }
                _ => {}
            }
        }
    }
    out
}

/// A name without its version and other additions: "HxD Hex Editor 2.5 (x64)" is "HxD Hex Editor".
fn bare(name: &str) -> String {
    let mut open = 0;
    let flat: String = name
        .chars()
        .filter(|c| {
            open += (*c == '(') as i32;
            let keep = open == 0;
            open -= (*c == ')') as i32;
            keep
        })
        .collect();
    let version = |w: &str| {
        w == "version"
            || w == "x64"
            || w == "x86"
            || w == "64-bit"
            || (w.contains('.') && w.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))
    };
    flat.split_whitespace().filter(|w| !version(&w.to_lowercase())).collect::<Vec<_>>().join(" ")
}

/// How surely a program is the one behind a name. 0 is not at all.
fn kinship(name: &str, program: &Path) -> i32 {
    let (n, p) = (plain(name), plain(&program.file_stem().unwrap_or_default().to_string_lossy()));
    let first: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .flat_map(char::to_lowercase)
        .collect();
    match () {
        _ if n == p => 100,
        _ if p.len() > 2 && (n.starts_with(&p) || p.starts_with(&n)) => 70,
        _ if p.len() > 3 && (n.contains(&p) || p.contains(&n)) => 50,
        _ if first.len() > 1 && p.starts_with(&first) => 30,
        _ => 0,
    }
}

/// The last net: programs that are in Windows' list of installed software and still not among the apps.
fn installed(list: &mut Vec<Found>) {
    let noise = [
        "redistributable",
        "runtime",
        " sdk",
        "driver",
        "update",
        "toolkit",
        "framework",
        "add-in",
        "service",
        "language pack",
        "maintenance",
        "firmware",
        "assistant installer",
        "chipset",
        "prerequisites",
        "wow64",
    ];
    for (root, path) in UNINSTALL {
        let Some(key) = Key::open(root, path) else { continue };
        for one in key.below() {
            let get = |v: &str| key.text(&one, v).trim_matches('"').to_string();
            let name = get("DisplayName").replace(['\t', '\n'], " ");
            let low = name.to_lowercase();
            if name.is_empty()
                || one.starts_with("Steam App ")
                || key.number(&one, "SystemComponent") == Some(1)
                || !get("ParentKeyName").is_empty()
                || noise.iter().any(|n| low.contains(n))
            {
                continue;
            }
            let short = bare(&name);
            let icon = get("DisplayIcon");
            let icon = icon
                .rsplit_once(',')
                .filter(|(_, n)| n.trim().parse::<i32>().is_ok())
                .map_or(icon.as_str(), |(p, _)| p)
                .trim_matches('"')
                .to_string();
            let shown = Some(PathBuf::from(&icon)).filter(|p| {
                p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                    && !servant(p)
                    && !system(&icon)
                    && windowed(p)
            });
            // A folder that several programs share says nothing about this one.
            let home = Some(get("InstallLocation").replace('/', "\\").trim_end_matches('\\').to_string()).filter(|h| {
                h.matches('\\').count() > 1
                    || (h.matches('\\').count() == 1 && !h.to_lowercase().contains("program files"))
            });
            let inside = home.as_ref().map(|h| h.to_lowercase() + "\\");
            let known = |f: &Found| {
                let p = f.program.to_lowercase();
                plain(&f.name) == plain(&short)
                    || (!p.is_empty()
                        && (inside.as_ref().is_some_and(|h| p.starts_with(h))
                            || shown.as_ref().is_some_and(|s| p == s.to_string_lossy().to_lowercase())))
            };
            if list.iter().any(known) || is_noise(&name, "") {
                continue;
            }
            let program = shown.clone().or_else(|| {
                let all = programs(Path::new(home.as_ref()?), 3);
                let rate = |p: &PathBuf| {
                    (
                        kinship(&short, p),
                        std::cmp::Reverse(p.components().count()),
                        std::fs::metadata(p).map_or(0, |m| m.len()),
                    )
                };
                // Tools for the terminal come with at most a windowed helper.
                let least = if home.as_ref()?.to_lowercase().contains(r"\winget\packages\") { 99 } else { 0 };
                let only = all.len() == 1 && least == 0;
                all.into_iter().filter(|p| only || kinship(&short, p) > least).max_by_key(rate)
            });
            let Some(program) = program.map(|p| p.to_string_lossy().into_owned()) else { continue };
            if list.iter().any(|f| f.program.eq_ignore_ascii_case(&program)) {
                continue;
            }
            if let Some(item) = item(&program) {
                list.push(Found { name: short, id: format!("file:{program}"), program, item });
            }
        }
    }
}

/// Writes the list of apps, their icons, and the list of settings for the shell to load.
pub fn prepare() -> Result<()> {
    // Taken first, so that anything that changes from here on is noticed.
    let sign = signature();
    let side = art::FULL;
    let mut list = Vec::new();
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            let mut n = 0;
            if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let name =
                item.GetDisplayName(SIGDN_NORMALDISPLAY).map(take).unwrap_or_default().replace(['\t', '\n'], " ");
            let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(take).unwrap_or_default();
            if !name.is_empty() && !id.is_empty() && !is_noise(&name, &id) {
                list.push((name, id, item));
            }
        }
    }
    list.sort_by_cached_key(|(n, _, _)| n.to_lowercase());
    list.dedup_by(|a, b| a.0 == b.0);
    let mut list: Vec<Found> = list
        .into_iter()
        .map(|(name, id, item)| Found { program: text(&item, &PKEY_Link_TargetParsingPath), name, id, item })
        .collect();
    // It also takes its time to forget what was removed.
    list.retain(|f| !gone(&f.program));
    // Windows' own list leaves out some shortcuts, and every app whose shortcut is damaged or missing.
    for f in shortcuts().into_iter().chain(steam()).chain(epic()).chain(registered()) {
        let same = |a: &Found| {
            plain(&a.name) == plain(&f.name) || (!f.program.is_empty() && a.program.eq_ignore_ascii_case(&f.program))
        };
        if !list.iter().any(same) && !is_noise(&f.name, &f.id) {
            list.push(f);
        }
    }
    installed(&mut list);
    unpacked(&mut list);
    list.sort_by_cached_key(|f| f.name.to_lowercase());
    let (mut table, mut icons) = (String::new(), Vec::new());
    for f in &list {
        table += &format!("{}\t{}\t{}\n", f.name, f.id, f.program);
        icons.extend(icon(&f.item, side).map_or(vec![0; (side * side * 4) as usize], |i| bytes(&i.px)));
    }
    // Icons first: the list is what the shell looks for. The signature last: without it all of this is done again.
    let all = [
        ("icons.bin", icons),
        ("apps.tsv", table.into_bytes()),
        ("settings.tsv", settings().into_bytes()),
        ("apps.sig", sign.to_string().into_bytes()),
    ];
    for (name, bytes) in all {
        crate::helper::keep(name, &bytes).map_err(|_| Error::from_thread())?;
    }
    Ok(())
}

/// Folders that hold games, one folder each.
fn shelves() -> Vec<PathBuf> {
    let user = std::env::var("USERPROFILE").unwrap_or_default();
    let drives = ('C'..='Z').map(|l| PathBuf::from(format!(r"{l}:\Games")));
    drives.chain([PathBuf::from(user).join("Games")]).filter(|d| d.is_dir()).collect()
}

/// Games that were only unpacked and never installed.
fn unpacked(list: &mut Vec<Found>) {
    for dir in shelves().iter().flat_map(std::fs::read_dir).flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())
    {
        let inside = dir.to_string_lossy().to_lowercase() + "\\";
        let label = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if list.iter().any(|f| f.program.to_lowercase().starts_with(&inside) || plain(&f.name) == plain(&label)) {
            continue;
        }
        let rate = |p: &PathBuf| {
            (kinship(&label, p), std::cmp::Reverse(p.components().count()), std::fs::metadata(p).map_or(0, |m| m.len()))
        };
        let Some(program) = programs(&dir, 3).into_iter().filter(|p| kinship(&label, p) >= 50).max_by_key(rate) else {
            continue;
        };
        // The folder may carry the name of where it came from.
        let stem = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let name = if label.contains(['.', '_']) { stem } else { label };
        let program = program.to_string_lossy().into_owned();
        if list.iter().any(|f| plain(&f.name) == plain(&name)) {
            continue;
        }
        if let Some(item) = item(&program) {
            list.push(Found { name, id: format!("file:{program}"), program, item });
        }
    }
}

// ---- Windows' settings ------------------------------------------------------------------------------

/// The text between a pair of tags, wherever it occurs.
fn tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (from, to) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some((body, after)) = rest.split_once(&from).and_then(|(_, r)| r.split_once(&to)) {
        out.push(body);
        rest = after;
    }
    out
}

/// Text that Windows keeps in its language files.
fn spoken(name: &str) -> String {
    let mut b = [0u16; 2048];
    if unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut b, None) }.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).replace(['\t', '\n', '\r'], " ")
}

struct Setting {
    title: String,
    page: String,
    /// The place on the page; empty for the page itself.
    spot: String,
    words: String,
}

/// Every setting that Windows' own search knows, from the list that Windows ships for it, and every task of
/// the Control Panel. One line each: title, where it is, what opens it, and other words for it.
fn settings() -> String {
    let dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"ImmersiveControlPanel\Settings");
    let newest = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .max_by_key(String::len)
        .unwrap_or_default();
    let mut power = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut power) };
    let battery = power.BatteryFlag & 128 == 0;
    let touch = unsafe { GetSystemMetrics(SM_DIGITIZER) } != 0;
    let pad =
        Key::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad\Status").is_some();
    let recall = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("CoreAIPlatform.00").exists();
    // Pages for hardware this PC does not have.
    let absent = |page: &str, spot: &str| {
        (!battery && (spot.ends_with("_DC") || spot.contains("Battery") || page.contains("BatterySaver")))
            || (!touch
                && (page == "SettingsPageDevicesTouch"
                    || page == "SettingsPageDevicesPen"
                    || spot.contains("TouchKeyboard")))
            || (!pad && page.contains("Touchpad"))
            || (!recall && page == "SettingsPageA9")
    };
    let mut all: Vec<Setting> = Vec::new();
    // The same setting is listed once for every way Windows may be asked to word it.
    let mut group: Option<(String, usize)> = None;
    for one in newest.split("<SearchableContent").skip(1) {
        let head = one.split('>').next().unwrap_or_default();
        let Some(path) = tags(one, "Path").into_iter().next() else { continue };
        let node = |kind: &str| {
            path.split(&format!("<Node Type=\"{kind}\">")).skip(1).filter_map(|r| r.split('<').next()).last()
        };
        let Some(page) = node("Page").or_else(|| tags(path, "PageID").first().copied()) else { continue };
        let spot = node("Setting")
            .or_else(|| node("Group"))
            .or_else(|| tags(path, "SettingID").first().copied())
            .or_else(|| tags(path, "GroupID").first().copied())
            .unwrap_or_default();
        let title = tags(one, "Description").first().map(|t| spoken(t)).unwrap_or_default();
        if title.is_empty() || absent(page, spot) {
            continue;
        }
        let words = tags(one, "HighKeywords").first().map(|t| spoken(t)).unwrap_or_default().to_lowercase();
        let file = tags(one, "Filename").first().copied().unwrap_or_default();
        let base =
            file.rsplit_once('-').filter(|(_, n)| n.len() < 3 && n.parse::<u32>().is_ok()).map_or(file, |(b, _)| b);
        if !head.trim().is_empty() {
            if let Some((_, i)) = group.as_ref().filter(|g| g.0 == base) {
                let s = &mut all[*i];
                let other = if title.len() < s.title.len() { std::mem::replace(&mut s.title, title) } else { title };
                s.words += &format!(";{};{words}", other.to_lowercase());
                continue;
            }
            group = Some((base.into(), all.len()));
        }
        all.push(Setting { title, page: page.into(), spot: spot.into(), words });
    }
    // A page is named after what it is about: "Sound settings" is Sound.
    for s in all.iter_mut().filter(|s| s.spot.is_empty()) {
        if let Some(t) = s.title.strip_suffix(" settings").or(s.title.strip_suffix(" Settings")).filter(|t| t.len() > 2)
        {
            s.title = t.into();
        }
    }
    let mut pages = std::collections::HashMap::new();
    for s in all.iter().filter(|s| s.spot.is_empty()) {
        pages
            .entry(s.page.clone())
            .and_modify(|t: &mut String| {
                if s.title.len() < t.len() {
                    *t = s.title.clone()
                }
            })
            .or_insert(s.title.clone());
    }
    all.sort_by_key(|s| !s.spot.is_empty());
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for s in &all {
        if seen.insert(plain(&s.title)) {
            let place =
                if s.spot.is_empty() { "Settings" } else { pages.get(&s.page).map_or("Settings", String::as_str) };
            let bar = if s.spot.is_empty() { "" } else { "|" };
            out += &format!("{}\t{place}\tsettings:{}{bar}{}\t{}\n", s.title, s.page, s.spot, s.words);
        }
    }
    for (name, id) in tasks() {
        if seen.insert(plain(&name)) {
            out += &format!("{name}\tControl Panel\t{id}\t\n");
        }
    }
    out
}

/// The tasks of the Control Panel, as Windows words them.
fn tasks() -> Vec<(String, String)> {
    each_task(|_| true).into_iter().map(|t| (t.0, t.1)).collect()
}

/// The one with this id, for opening it: Windows does not take the id itself.
pub fn task(id: &str) -> Option<IShellItem> {
    each_task(|i| i == id).pop().map(|t| t.2)
}

fn each_task(want: impl Fn(&str) -> bool) -> Vec<(String, String, IShellItem)> {
    let read = || -> Result<Vec<(String, String, IShellItem)>> {
        let mut out = Vec::new();
        unsafe {
            let folder: IShellItem =
                SHCreateItemFromParsingName(w!("shell:::{ED7BA470-8E54-465E-825C-99712043E01C}"), None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                let mut n = 0;
                if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    return Ok(out);
                }
                let Some(i) = one[0].take() else { return Ok(out) };
                if let (Ok(name), Ok(id)) =
                    (i.GetDisplayName(SIGDN_NORMALDISPLAY), i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING))
                {
                    let (name, id) = (take(name).replace(['\t', '\n'], " "), take(id));
                    if want(&id) {
                        out.push((name, id, i));
                    }
                }
            }
        }
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_deleted_programs_are_gone() {
        assert!(gone(r"C:\no\such\program.exe"));
        assert!(!gone(&std::env::current_exe().unwrap().to_string_lossy()));
        // File Explorer, a Steam game, an app that keeps its program to itself.
        for p in ["::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}", "steam://rungameid/1", ""] {
            assert!(!gone(p), "{p}");
        }
    }

    #[test]
    fn names_lose_their_versions() {
        for (long, short) in [
            ("HxD Hex Editor 2.5", "HxD Hex Editor"),
            ("7-Zip 26.06 (x64 edition)", "7-Zip"),
            ("Wireshark 5.0.1 x64", "Wireshark"),
            ("Windhawk v1.7.3", "Windhawk"),
            ("TEKKEN 8", "TEKKEN 8"),
            ("Ollama version 0.40.25", "Ollama"),
        ] {
            assert_eq!(bare(long), short);
        }
    }

    #[test]
    fn shop_files_are_read() {
        assert_eq!(
            field("\t\t\"path\"\t\t\"C:\\\\Program Files\\\\Steam\"", "path").as_deref(),
            Some(r"C:\Program Files\Steam")
        );
        assert_eq!(field("\"name\"  \"Portal\"", "appid"), None);
    }

    #[test]
    fn spelling_does_not_make_two_apps_of_one() {
        assert_eq!(plain("Blitz Premium"), plain("BlitzPremium"));
        assert_ne!(plain("Visual Studio Code"), plain("Visual Studio Code - Insiders"));
    }
}
