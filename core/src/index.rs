//! Finds any file by name. Each drive has one index file in the cache, and nothing of it is in memory
//! while search is shut.
//!
//! A helper process reads a drive once. From then on Windows' change journal says in which folders
//! something changed, and only those are read again: by the helper about once an hour, and by the shell
//! when search opens, for what is newer than the file. None of this needs a service or an administrator.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::HSTRING;

const MAGIC: u64 = u64::from_le_bytes(*b"GRAPHIX4");
/// Every name in the index starts with one of these; no name on a drive can contain them.
const FILE: u8 = 1;
const FOLDER: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Head {
    magic: u64,
    journal: u64,
    /// How far the journal had been read.
    usn: i64,
    dirs: u32,
    names: u32,
    /// Names before this one are in folders people keep things in; the rest belong to programs.
    own: u32,
    /// The names inside the user's own folder.
    home: [u32; 2],
    files: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Dir {
    id: u64,
    parent: u32,
    /// Where its own name is, in the list of its parent.
    name: u32,
    /// Where the list of what is in it starts. It ends where the next folder's starts.
    start: u32,
    depth: u32,
}

/// Folders that programs keep for themselves. What is in them is found too, but only after everything else.
fn machinery(name: &str, depth: u32, top: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let system = [
        "windows",
        "windows.old",
        "program files",
        "program files (x86)",
        "programdata",
        "msys64",
        "perflogs",
        "recovery",
        "config.msi",
        "onedrivetemp",
        "drivers",
    ];
    let any = [
        "appdata",
        "node_modules",
        "target",
        "winsxs",
        "__pycache__",
        "site-packages",
        "dist-packages",
        "library",
        "scoop",
        "curseforge",
    ];
    n.starts_with(['.', '$']) || any.contains(&n.as_str()) || (depth == 1 && system.contains(&n.as_str()))
        // The insides of a game, as opposed to its folder.
        || (depth == 3 && top.eq_ignore_ascii_case("games"))
}

fn entries(names: &[u8]) -> impl Iterator<Item = (usize, u8, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let kind = *names.get(at)?;
        let len = names[at + 1..].iter().position(|b| *b < 0x20).unwrap_or(names.len() - at - 1);
        let one = (at, kind, &names[at + 1..at + 1 + len]);
        at += 1 + len;
        Some(one)
    })
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(path: &str, access: u32) -> Option<Handle> {
    let long = if path.len() > 200 { format!(r"\\?\{path}") } else { path.into() };
    unsafe {
        CreateFileW(
            &HSTRING::from(long),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .ok()
    .map(Handle)
}

// ---- What changed on a drive ------------------------------------------------------------------------

struct Journal {
    drive: Handle,
    id: u64,
    next: i64,
}

impl Journal {
    fn open(letter: char) -> Option<Journal> {
        let drive = open(&format!(r"{letter}:\"), FILE_READ_ATTRIBUTES.0)?;
        let mut j = Journal { drive, id: 0, next: 0 };
        j.look()?;
        Some(j)
    }

    /// Reads where the journal ends now.
    fn look(&mut self) -> Option<i64> {
        const FSCTL_QUERY_USN_JOURNAL: u32 = 0x900f4;
        let mut out = [0u64; 10];
        let mut n = 0;
        unsafe {
            DeviceIoControl(
                self.drive.0,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some(out.as_mut_ptr().cast()),
                80,
                Some(&mut n),
                None,
            )
        }
        .ok()?;
        (self.id, self.next) = (out[0], out[2] as i64);
        Some(self.next)
    }

    /// The folders in which something was made, renamed or deleted since `from`, and where that leaves us.
    /// `None` when the journal does not reach back that far.
    fn since(&self, from: i64) -> Option<(HashSet<u64>, i64)> {
        // The form of the call that is open to everyone. It leaves the names out, which are not needed.
        const FSCTL_READ_UNPRIVILEGED_USN_JOURNAL: u32 = 0x903ab;
        const REASONS: u32 = 0x100 | 0x200 | 0x1000 | 0x2000 | 0x10000 | 0x100000;
        #[repr(C)]
        struct Ask {
            start: i64,
            reasons: u32,
            on_close: u32,
            timeout: u64,
            wait: u64,
            id: u64,
            versions: [u16; 2],
        }
        let mut found = HashSet::new();
        let mut buf = vec![0u64; 8 << 10];
        let mut at = from;
        loop {
            let ask =
                Ask { start: at, reasons: REASONS, on_close: 0, timeout: 0, wait: 0, id: self.id, versions: [2, 2] };
            let mut n = 0;
            unsafe {
                DeviceIoControl(
                    self.drive.0,
                    FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                    Some((&raw const ask).cast()),
                    size_of::<Ask>() as u32,
                    Some(buf.as_mut_ptr().cast()),
                    (buf.len() * 8) as u32,
                    Some(&mut n),
                    None,
                )
            }
            .ok()?;
            let next = buf[0] as i64;
            // Records are a multiple of 8 bytes long; the folder's number is the third word of each.
            let mut p = 1;
            while p + 3 <= n as usize / 8 {
                found.insert(buf[p + 2]);
                p += (buf[p] as u32 as usize / 8).max(1);
            }
            if n <= 8 || next <= at {
                return Some((found, next));
            }
            at = next;
        }
    }
}

/// What is in a folder: the names, and the number and name of each folder that can be entered.
#[derive(Default)]
struct Listing {
    names: Vec<u8>,
    kids: Vec<(u64, String)>,
}

thread_local! {
    static ROOM: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn list(path: &str) -> Listing {
    let mut out = Listing::default();
    let Some(h) = open(path, FILE_LIST_DIRECTORY.0) else { return out };
    let root = path.len() <= 3;
    ROOM.with_borrow_mut(|buf| unsafe {
        buf.resize(8 << 10, 0);
        while GetFileInformationByHandleEx(h.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32).is_ok() {
            let mut at = 0;
            loop {
                let e = buf.as_ptr().cast::<u8>().add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = String::from_utf16_lossy(std::slice::from_raw_parts((&raw const (*e).FileName).cast(), (*e).FileNameLength as usize / 2));
                let folder = (*e).FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                // A link to a folder elsewhere is listed but not entered. Folders of cloud drives are no links.
                let link = (*e).FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && (*e).EaSize & 0x20000000 != 0;
                let hide = name == "." || name == ".." || name.bytes().any(|b| b < 0x20) || (root && (name.eq_ignore_ascii_case("$recycle.bin") || name == "System Volume Information"))
                    // Windows' store of its own parts: a million files under names nobody types.
                    || (name.eq_ignore_ascii_case("winsxs") && path.len() < 12);
                if !hide {
                    out.names.push(if folder { FOLDER } else { FILE });
                    out.names.extend(name.as_bytes());
                    if folder && !link {
                        out.kids.push(((*e).FileId as u64, name));
                    }
                }
                if (*e).NextEntryOffset == 0 {
                    break;
                }
                at += (*e).NextEntryOffset as usize;
            }
        }
    });
    out
}

fn inside(path: &str, name: &str) -> String {
    format!("{}\\{name}", path.trim_end_matches('\\'))
}

// ---- Making the index: only ever in the helper process ----------------------------------------------

struct Node<'a> {
    parent: u64,
    name: Cow<'a, str>,
    names: Cow<'a, [u8]>,
}

struct Tree<'a> {
    letter: char,
    root: u64,
    nodes: HashMap<u64, Node<'a>>,
}

impl<'a> Tree<'a> {
    fn new(letter: char) -> Option<Tree<'a>> {
        let h = open(&format!(r"{letter}:\"), FILE_READ_ATTRIBUTES.0)?;
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(h.0, &mut i) }.ok()?;
        Some(Tree { letter, root: (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64, nodes: HashMap::new() })
    }

    fn of(map: &'a Map, letter: char) -> Tree<'a> {
        let dirs = map.dirs();
        let mut nodes = HashMap::with_capacity(dirs.len() + 1024);
        for (i, d) in dirs.iter().enumerate() {
            let name = if i == 0 { "".into() } else { String::from_utf8_lossy(map.name_at(d.name).1) };
            nodes.insert(d.id, Node { parent: dirs[d.parent as usize].id, name, names: Cow::Borrowed(map.list(i)) });
        }
        Tree { letter, root: dirs[0].id, nodes }
    }

    fn path(&self, mut id: u64) -> Option<String> {
        let mut parts = Vec::new();
        while id != self.root {
            let n = self.nodes.get(&id)?;
            parts.push(n.name.as_ref());
            id = n.parent;
            if parts.len() > 512 {
                return None;
            }
        }
        parts.reverse();
        Some(format!("{}:\\{}", self.letter, parts.join("\\")))
    }

    /// Reads these folders and everything below them.
    fn walk(&mut self, from: Vec<(u64, String)>) {
        struct Work {
            todo: Vec<(u64, String)>,
            busy: usize,
        }
        let threads =
            std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8).min(from.len().max(1) * 8);
        let work = Mutex::new(Work { todo: from, busy: 0 });
        let more = Condvar::new();
        let read = || {
            let mut out = Vec::new();
            loop {
                let (id, path) = {
                    let mut w = work.lock().unwrap();
                    loop {
                        if let Some(one) = w.todo.pop() {
                            w.busy += 1;
                            break one;
                        }
                        if w.busy == 0 {
                            more.notify_all();
                            return out;
                        }
                        w = more.wait(w).unwrap();
                    }
                };
                let l = list(&path);
                let mut w = work.lock().unwrap();
                w.busy -= 1;
                w.todo.extend(l.kids.iter().map(|(k, name)| (*k, inside(&path, name))));
                drop(w);
                more.notify_all();
                out.push((id, l));
            }
        };
        let done: Vec<_> = std::thread::scope(|s| {
            (0..threads)
                .map(|_| s.spawn(read))
                .collect::<Vec<_>>()
                .into_iter()
                .flat_map(|t| t.join().unwrap())
                .collect()
        });
        for (id, l) in done {
            for (kid, name) in l.kids {
                let n =
                    self.nodes.entry(kid).or_insert(Node { parent: id, name: "".into(), names: Cow::Borrowed(&[]) });
                (n.parent, n.name) = (id, name.into());
            }
            self.nodes.entry(id).or_insert(Node { parent: 0, name: "".into(), names: Cow::Borrowed(&[]) }).names =
                l.names.into();
        }
    }

    /// Reads the folders in which something changed.
    fn refresh(&mut self, changed: &HashSet<u64>) {
        let read: Vec<(u64, Listing)> = changed
            .iter()
            .filter(|id| self.nodes.contains_key(id))
            .filter_map(|id| Some((*id, list(&self.path(*id)?))))
            .collect();
        let again: HashSet<u64> = read.iter().map(|r| r.0).collect();
        // A folder that nobody claims below was deleted.
        for (id, n) in &mut self.nodes {
            if *id != self.root && again.contains(&n.parent) {
                n.parent = 0;
            }
        }
        let mut new = Vec::new();
        for (id, l) in read {
            for (kid, name) in l.kids {
                if !self.nodes.contains_key(&kid) {
                    new.push(kid);
                }
                let n =
                    self.nodes.entry(kid).or_insert(Node { parent: id, name: "".into(), names: Cow::Borrowed(&[]) });
                (n.parent, n.name) = (id, name.into());
            }
            if let Some(n) = self.nodes.get_mut(&id) {
                n.names = l.names.into();
            }
        }
        let new: Vec<_> = new.into_iter().filter_map(|id| Some((id, self.path(id)?))).collect();
        if !new.is_empty() {
            self.walk(new);
        }
    }

    fn write(&self, journal: u64, usn: i64, home: &str, to: &Path) -> std::io::Result<Head> {
        let mut kids: HashMap<u64, Vec<u64>> = HashMap::new();
        for (id, n) in &self.nodes {
            if *id != self.root {
                kids.entry(n.parent).or_default().push(*id);
            }
        }
        let mut dirs: Vec<Dir> = Vec::with_capacity(self.nodes.len());
        let mut names: Vec<u8> = Vec::new();
        let mut head = Head { magic: MAGIC, journal, usn, ..Default::default() };
        let (mut own, mut rest) = (vec![(self.root, 0u32, 0u32, 0u32, String::new())], Vec::new());
        let mut house = None;
        let home: Vec<String> = home.split('\\').skip(1).map(str::to_lowercase).collect();
        loop {
            let first = own.is_empty();
            let Some((id, parent, name, depth, top)) = own.pop().or_else(|| rest.pop()) else { break };
            if first && head.own == 0 {
                head.own = names.len() as u32;
            }
            let (me, start) = (dirs.len() as u32, names.len() as u32);
            dirs.push(Dir { id, parent, name, start, depth });
            let n = &self.nodes[&id];
            names.extend(n.names.iter());
            let below: HashMap<&[u8], u64> =
                kids.remove(&id).unwrap_or_default().into_iter().map(|k| (self.nodes[&k].name.as_bytes(), k)).collect();
            for (at, kind, name) in entries(&n.names) {
                let Some(kid) = (kind == FOLDER).then(|| below.get(name)).flatten() else {
                    head.files += (kind == FILE) as u32;
                    continue;
                };
                let text = String::from_utf8_lossy(name);
                let top = if depth == 0 { text.to_string() } else { top.clone() };
                let deep = head.own > 0 || first || machinery(&text, depth + 1, &top);
                let item = (*kid, me, start + at as u32, depth + 1, top);
                if deep {
                    rest.push(item);
                } else {
                    own.push(item);
                }
            }
            // The user's folder is met on the way down: Users, then the name.
            if house.is_none()
                && depth as usize == home.len()
                && self
                    .path(id)
                    .is_some_and(|p| p.to_lowercase().split('\\').skip(1).eq(home.iter().map(String::as_str)))
            {
                house = Some(dirs.len() - 1);
            }
        }
        if head.own == 0 {
            head.own = names.len() as u32;
        }
        if let Some(h) = house {
            let end = dirs[h + 1..]
                .iter()
                .find(|d| d.depth <= dirs[h].depth || d.start >= head.own)
                .map_or(names.len() as u32, |d| d.start);
            head.home = [dirs[h].start, end];
        }
        (head.dirs, head.names) = (dirs.len() as u32, names.len() as u32);
        let mut order: Vec<u32> = (0..dirs.len() as u32).collect();
        order.sort_unstable_by_key(|i| dirs[*i as usize].id);
        use std::io::Write;
        let mut f = std::fs::File::create(to)?;
        f.write_all(raw(std::slice::from_ref(&head)))?;
        f.write_all(raw(&dirs))?;
        f.write_all(raw(&order))?;
        f.write_all(&names)?;
        f.sync_all()?;
        Ok(head)
    }
}

/// The bytes of plain numbers.
fn raw<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
}

// ---- Reading it -------------------------------------------------------------------------------------

struct Map {
    base: *const u8,
    len: usize,
    head: Head,
}

impl Drop for Map {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.base as *mut _ }) };
    }
}

impl Map {
    fn open(path: &Path) -> Option<Map> {
        let len = std::fs::metadata(path).ok()?.len() as usize;
        if len < size_of::<Head>() {
            return None;
        }
        unsafe {
            let f = Handle(
                CreateFileW(
                    &HSTRING::from(path),
                    FILE_GENERIC_READ.0,
                    FILE_SHARE_READ | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
                .ok()?,
            );
            let m = Handle(CreateFileMappingW(f.0, None, PAGE_READONLY, 0, 0, None).ok()?);
            let base = MapViewOfFile(m.0, FILE_MAP_READ, 0, 0, 0).Value as *const u8;
            if base.is_null() {
                return None;
            }
            let map = Map { base, len, head: *(base as *const Head) };
            let h = &map.head;
            let whole = size_of::<Head>() + h.dirs as usize * (size_of::<Dir>() + 4) + h.names as usize;
            (h.magic == MAGIC && whole == len && h.dirs > 0 && h.own <= h.names).then_some(map)
        }
    }

    /// Asks Windows to read all of it now, so that the first question need not wait for the disk.
    fn warm(&self) {
        let r = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: self.base as *mut _, NumberOfBytes: self.len };
        let _ = unsafe { PrefetchVirtualMemory(GetCurrentProcess(), &[r], 0) };
    }

    fn part<T: Copy>(&self, at: usize, n: usize) -> &[T] {
        assert!(at + n * size_of::<T>() <= self.len && (self.base as usize + at).is_multiple_of(align_of::<T>()));
        unsafe { std::slice::from_raw_parts(self.base.add(at).cast(), n) }
    }

    fn dirs(&self) -> &[Dir] {
        self.part(size_of::<Head>(), self.head.dirs as usize)
    }

    fn names(&self) -> &[u8] {
        self.part(size_of::<Head>() + self.head.dirs as usize * (size_of::<Dir>() + 4), self.head.names as usize)
    }

    fn find(&self, id: u64) -> Option<u32> {
        let order: &[u32] =
            self.part(size_of::<Head>() + self.head.dirs as usize * size_of::<Dir>(), self.head.dirs as usize);
        let dirs = self.dirs();
        order.binary_search_by_key(&id, |i| dirs[*i as usize].id).ok().map(|i| order[i])
    }

    fn list(&self, dir: usize) -> &[u8] {
        let dirs = self.dirs();
        &self.names()[dirs[dir].start as usize..dirs.get(dir + 1).map_or(self.head.names, |d| d.start) as usize]
    }

    fn name_at(&self, at: u32) -> (u8, &[u8]) {
        entries(&self.names()[at as usize..]).next().map_or((FILE, &[]), |e| (e.1, e.2))
    }
}

/// A folder: one in the index, or one that is newer than it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Old(u32),
    New(u32),
}

/// The index of one drive while search is open, with what happened since it was written.
pub struct Drive {
    letter: char,
    map: Map,
    journal: Option<Journal>,
    at: i64,
    /// Folders whose list in the index is out of date.
    stale: HashSet<u32>,
    names: Vec<u8>,
    /// Which folder each stretch of `names` belongs to, by where it starts.
    lists: Vec<(u32, Place)>,
    /// Folders of the index that now have another name or place.
    moved: HashMap<u32, (Place, String)>,
    new: Vec<(Place, String)>,
    known: HashMap<u64, u32>,
}

impl Drive {
    fn open(letter: char) -> Option<Drive> {
        let map = Map::open(&newest(letter)?)?;
        let journal = Journal::open(letter).filter(|j| j.id == map.head.journal);
        let at = map.head.usn;
        map.warm();
        let mut d = Drive {
            letter,
            map,
            journal,
            at,
            stale: HashSet::new(),
            names: Vec::new(),
            lists: Vec::new(),
            moved: HashMap::new(),
            new: Vec::new(),
            known: HashMap::new(),
        };
        d.catch_up();
        Some(d)
    }

    /// Reads again what changed since last time. Costs microseconds when nothing did.
    fn catch_up(&mut self) {
        let Some(j) = &mut self.journal else { return };
        if j.look().is_none_or(|next| next <= self.at) {
            return;
        }
        let Some((changed, at)) = j.since(self.at) else { return };
        self.at = at;
        // Folders that programs keep for themselves can wait for the helper.
        let own = |i: &u32| self.map.dirs()[*i as usize].start < self.map.head.own;
        let mut todo: Vec<Place> = changed
            .iter()
            .filter_map(|id| {
                self.known.get(id).map(|n| Place::New(*n)).or_else(|| self.map.find(*id).filter(own).map(Place::Old))
            })
            .collect();
        // Enough for anything done by hand; a freshly unpacked game is left to the helper.
        for _ in 0..4000 {
            let Some(place) = todo.pop() else { break };
            let Some(path) = self.path(place) else { continue };
            let l = list(&path);
            // What was read before is blanked out rather than moved.
            if let Some(i) = self.lists.iter().position(|l| l.1 == place) {
                let end = self.lists.get(i + 1).map_or(self.names.len(), |l| l.0 as usize);
                self.names[self.lists[i].0 as usize..end].fill(FILE);
            }
            if let Place::Old(i) = place {
                self.stale.insert(i);
            }
            self.lists.push((self.names.len() as u32, place));
            self.names.extend(l.names);
            // "C:\\" holds folders of the first level.
            let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
            let (depth, top) = (parts.len() as u32, parts.get(1).copied().unwrap_or_default());
            for (id, name) in l.kids {
                if let Some(i) = self.map.find(id) {
                    let d = self.map.dirs()[i as usize];
                    if place != Place::Old(d.parent)
                        || self.map.name_at(d.name).1 != name.as_bytes()
                        || self.moved.contains_key(&i)
                    {
                        self.moved.insert(i, (place, name));
                    }
                } else if let Some(n) = self.known.get(&id) {
                    self.new[*n as usize] = (place, name);
                } else if !machinery(&name, depth, top) {
                    self.known.insert(id, self.new.len() as u32);
                    todo.push(Place::New(self.new.len() as u32));
                    self.new.push((place, name));
                }
            }
        }
    }

    fn path(&self, mut at: Place) -> Option<String> {
        let mut parts: Vec<Cow<str>> = Vec::new();
        while at != Place::Old(0) {
            let (up, name) = match at {
                Place::New(n) => (self.new[n as usize].0, self.new[n as usize].1.as_str().into()),
                Place::Old(i) => match self.moved.get(&i) {
                    Some((up, name)) => (*up, name.as_str().into()),
                    None => (
                        Place::Old(self.map.dirs()[i as usize].parent),
                        String::from_utf8_lossy(self.map.name_at(self.map.dirs()[i as usize].name).1),
                    ),
                },
            };
            parts.push(name);
            at = up;
            if parts.len() > 512 {
                return None;
            }
        }
        parts.reverse();
        Some(format!("{}:\\{}", self.letter, parts.join("\\")))
    }

    /// The best names in one stretch, best first. `new` for what is not in the index yet.
    fn best(&self, q: &Query, range: std::ops::Range<usize>, new: bool) -> Vec<(i32, Place, u32)> {
        // Of a kind of file there are hundreds with nothing between them but their age, which is looked at later.
        let keep = if q.kind() { 400 } else { 48 };
        let names = if new { &self.names[..] } else { self.map.names() };
        let part = &names[range.clone()];
        let dirs = self.map.dirs();
        let mut top: BinaryHeap<Reverse<(i32, u32)>> = BinaryHeap::with_capacity(keep + 1);
        let mut seen = HashSet::new();
        let mut low = Vec::new();
        let held = std::cell::RefCell::new((None, String::new()));
        // The name itself must hold one of the two longest words; the folders may hold the rest.
        for (n, word) in q.words.iter().enumerate().take(2) {
            let mut last = usize::MAX;
            let mut look = |at: usize| {
                let start = part[..at + 1].iter().rposition(|b| *b < 0x20).unwrap_or(0);
                if start == last {
                    return;
                }
                last = start;
                let end = part[start + 1..].iter().position(|b| *b < 0x20).map_or(part.len(), |l| start + 1 + l);
                let (name, folder) = (&part[start + 1..end], part[start] == FOLDER);
                let at = (range.start + start) as u32;
                // Files of one folder follow each other, so its path is worth keeping.
                let whole = |word: &str| {
                    let owner = self.owner(at, new);
                    let mut held = held.borrow_mut();
                    if held.0 != Some(owner) {
                        *held = (Some(owner), self.path(owner).unwrap_or_default().to_lowercase());
                    }
                    held.1.contains(word)
                };
                let Some(mut score) = q.rate(name, folder, &mut low, whole) else { return };
                if !new {
                    let i = dirs.partition_point(|d| d.start <= at) - 1;
                    if !self.stale.is_empty() && self.stale.contains(&(i as u32)) {
                        return;
                    }
                    score -= 8 * dirs[i].depth.min(12) as i32;
                    score += if (self.map.head.home[0]..self.map.head.home[1]).contains(&at) { 60 } else { 0 };
                } else {
                    // Newer than the index: probably what was just made.
                    score += 40;
                }
                // Another word of the question may have found it before.
                if (top.len() < keep || (score, at) > top.peek().unwrap().0) && (q.words.len() == 1 || seen.insert(at))
                {
                    top.push(Reverse((score, at)));
                    if top.len() > keep {
                        top.pop();
                    }
                }
            };
            if q.plain[n] {
                scan(part, word.as_bytes(), &mut look);
            } else {
                entries(part).filter(|e| !e.2.is_empty()).for_each(|e| look(e.0));
            }
        }
        let mut out: Vec<_> = top.into_iter().map(|Reverse((s, at))| (s, self.owner(at, new), at)).collect();
        out.sort_by_key(|o| Reverse(o.0));
        out
    }

    fn owner(&self, at: u32, new: bool) -> Place {
        match new {
            true => self.lists[self.lists.partition_point(|l| l.0 <= at) - 1].1,
            false => Place::Old(self.map.dirs().partition_point(|d| d.start <= at) as u32 - 1),
        }
    }

    /// Looks at the files themselves: some may be gone, and what was used lately matters more.
    fn check(&self, q: &Query, found: Vec<(i32, Place, u32)>, new: bool, out: &mut Vec<(i32, bool, String)>) {
        let now = SystemTime::now();
        for (score, place, at) in found {
            let name = if new {
                entries(&self.names[at as usize..]).next().map_or(&[][..], |e| e.2)
            } else {
                self.map.name_at(at).1
            };
            let Some(path) = self.path(place).map(|p| inside(&p, &String::from_utf8_lossy(name))) else { continue };
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            let days = m.modified().ok().and_then(|t| now.duration_since(t).ok()).map_or(9999, |d| d.as_secs() / 86400);
            let recent = [(1, 70), (7, 45), (31, 25), (365, 8)].iter().find(|(d, _)| days < *d).map_or(0, |r| r.1);
            // "pdf" is for the one that has just come in.
            let recent = if q.kind() { 400 - days.min(400) as i32 } else { recent };
            out.push((score + recent, m.is_dir(), path));
        }
    }
}

pub struct Query {
    text: String,
    words: Vec<String>,
    /// Whether the case of a word can be ignored byte by byte.
    plain: Vec<bool>,
}

impl Query {
    pub fn new(text: &str) -> Query {
        let text = text.trim().to_lowercase();
        let mut words: Vec<String> = text.split_whitespace().take(6).map(String::from).collect();
        words.sort_by_key(|w| Reverse(w.len()));
        words.dedup();
        let plain = words
            .iter()
            .map(|w| w.is_ascii() || w.chars().all(|c| c.is_ascii() || c.to_uppercase().eq(std::iter::once(c))))
            .collect();
        Query { text, words, plain }
    }

    /// Whether it asks for a kind of file rather than for a name: "pdf".
    fn kind(&self) -> bool {
        [
            "pdf", "doc", "docx", "odt", "xls", "xlsx", "csv", "ppt", "pptx", "epub", "png", "jpg", "jpeg", "gif",
            "webp", "svg", "mp4", "mkv", "mov", "mp3", "wav", "flac", "zip", "7z", "rar", "iso", "stl", "3mf", "blend",
        ]
        .contains(&self.text.as_str())
    }

    /// How well a name answers. `low` is scratch space; `path` says whether the
    /// folder's path holds a word, and is asked only when the name alone is not enough.
    fn rate(&self, name: &[u8], folder: bool, low: &mut Vec<u8>, path: impl Fn(&str) -> bool) -> Option<i32> {
        low.clear();
        if name.is_ascii() {
            low.extend(name.iter().map(u8::to_ascii_lowercase));
        } else {
            low.extend(String::from_utf8_lossy(name).to_lowercase().bytes());
        }
        let same = low.len() == name.len();
        let begins = |i: usize| {
            i == 0
                || !(low[i - 1].is_ascii_alphanumeric() || low[i - 1] >= 0x80)
                || (same && name[i - 1].is_ascii_lowercase() && name[i].is_ascii_uppercase())
                || low[i - 1].is_ascii_digit() != low[i].is_ascii_digit()
        };
        let place = |w: &[u8]| {
            let mut found = None;
            for i in 0..(low.len() + 1).saturating_sub(w.len()) {
                if low[i..].starts_with(w) {
                    if begins(i) {
                        return Some((i, true));
                    }
                    found = found.or(Some((i, false)));
                }
            }
            found
        };
        let q = self.text.as_bytes();
        let dot = if folder { None } else { low.iter().rposition(|b| *b == b'.').filter(|d| *d > 0) };
        let (stem, kind) = dot.map_or((&low[..], &[][..]), |d| (&low[..d], &low[d + 1..]));
        let code = [
            &b"json"[..],
            b"toml",
            b"yaml",
            b"yml",
            b"xml",
            b"html",
            b"h",
            b"hpp",
            b"cpp",
            b"cs",
            b"js",
            b"mjs",
            b"ts",
            b"glsl",
            b"inl",
            b"java",
            b"class",
        ]
        .contains(&kind);
        let mut score = if &low[..] == q || (stem == q && !code) {
            1000
        } else if kind == q {
            // "pdf" asks for those, not for what has the letters in its name. What each is called says nothing then.
            if self.kind() {
                return Some(900);
            }
            830
        } else if stem == q {
            830
        } else {
            match place(q) {
                Some((0, _)) => 800,
                Some((_, true)) => 650,
                // Two letters in the middle of a word mean nothing.
                Some(_) if q.len() > 2 => 400,
                _ if self.words.len() < 2 => return None,
                _ => {
                    let found: Vec<_> = self.words.iter().map(|w| place(w.as_bytes())).collect();
                    if found.iter().all(|f| f.is_some()) {
                        if found.iter().all(|f| f.unwrap().1) { 600 } else { 450 }
                    } else {
                        if found.iter().all(|f| f.is_none()) {
                            return None;
                        }
                        let there = |(w, f): (&String, &Option<(usize, bool)>)| f.is_some() || path(w);
                        if !self.words.iter().zip(&found).all(there) {
                            return None;
                        }
                        if found.iter().flatten().any(|f| f.1) { 350 } else { 200 }
                    }
                }
            }
        };
        score += match kind {
            b"lnk" => return None,
            _ if folder => 50,
            b"pdf" | b"doc" | b"docx" | b"odt" | b"rtf" | b"xls" | b"xlsx" | b"csv" | b"ppt" | b"pptx" | b"txt"
            | b"md" | b"epub" | b"pages" => 60,
            b"png" | b"jpg" | b"jpeg" | b"gif" | b"webp" | b"svg" | b"heic" | b"psd" | b"mp4" | b"mkv" | b"mov"
            | b"avi" | b"webm" | b"mp3" | b"wav" | b"flac" | b"m4a" | b"zip" | b"7z" | b"rar" | b"iso" => 40,
            b"exe" | b"msi" | b"bat" | b"ps1" | b"blend" | b"stl" | b"3mf" => 30,
            b"dll" | b"obj" | b"o" | b"pdb" | b"meta" | b"map" | b"lock" | b"tmp" | b"pyc" | b"d" | b"res"
            | b"rmeta" | b"rlib" | b"lib" | b"uasset" | b"dat" | b"bin" | b"pak" | b"log" | b"mui" | b"cat"
            | b"mum" | b"manifest" => -100,
            _ if code => -40,
            _ => 0,
        };
        Some(score - low.len().saturating_sub(q.len()).min(40) as i32)
    }
}

/// Calls `hit` wherever `word`, in lower case, occurs in any case. Compares 16 places at a time.
pub fn scan(text: &[u8], word: &[u8], hit: &mut impl FnMut(usize)) {
    use std::arch::x86_64::*;
    let n = word.len();
    if n == 0 || text.len() < n {
        return;
    }
    let same = |i: usize| text[i..i + n].eq_ignore_ascii_case(word);
    let last = text.len() - n;
    let mut i = 0;
    // Every x64 processor has these instructions, and the reads end before the text does.
    unsafe {
        let low = _mm_set1_epi8(0x20);
        let (a, b) = (_mm_set1_epi8((word[0] | 0x20) as i8), _mm_set1_epi8((word[n - 1] | 0x20) as i8));
        while i + 16 <= last + 1 {
            let x = _mm_or_si128(_mm_loadu_si128(text.as_ptr().add(i).cast()), low);
            let y = _mm_or_si128(_mm_loadu_si128(text.as_ptr().add(i + n - 1).cast()), low);
            let mut m = _mm_movemask_epi8(_mm_and_si128(_mm_cmpeq_epi8(x, a), _mm_cmpeq_epi8(y, b)));
            while m != 0 {
                let at = i + m.trailing_zeros() as usize;
                if same(at) {
                    hit(at);
                }
                m &= m - 1;
            }
            i += 16;
        }
    }
    (i..=last).filter(|i| same(*i)).for_each(hit);
}

// ---- What the rest of the shell uses ----------------------------------------------------------------

fn letters() -> Vec<char> {
    let all = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| all >> i & 1 == 1)
        .map(|i| (b'A' + i) as char)
        .filter(|l| unsafe { GetDriveTypeW(&HSTRING::from(format!(r"{l}:\"))) } == 3)
        .collect()
}

/// The files of a drive, oldest first. A new one gets a new name, as the shell may be reading the old one.
fn files(letter: char) -> Vec<PathBuf> {
    let start = format!("files-{letter}-");
    let mut all: Vec<PathBuf> = std::fs::read_dir(crate::helper::cache())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "idx")
                && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&start))
        })
        .collect();
    all.sort();
    all
}

fn newest(letter: char) -> Option<PathBuf> {
    files(letter).pop()
}

pub fn open_all() -> Vec<Drive> {
    letters().into_iter().filter_map(Drive::open).collect()
}

/// The files and folders that answer best, best first. `strict` leaves out those that only happen to hold
/// the words, for when apps or settings have answered already.
fn look(drives: &mut [Drive], text: &str, limit: usize, strict: bool) -> Vec<(bool, String)> {
    let q = Query::new(text);
    let mut out = Vec::new();
    if q.words.is_empty() {
        return Vec::new();
    }
    for d in drives.iter_mut() {
        d.catch_up();
        d.check(&q, d.best(&q, 0..d.map.head.own as usize, false), false, &mut out);
        d.check(&q, d.best(&q, 0..d.names.len(), true), true, &mut out);
    }
    out.sort_by_key(|o| Reverse(o.0));
    if strict {
        out.retain(|o| o.0 > 560);
    }
    // What programs keep for themselves only fills the space that is left, or stands in when there is nothing else.
    if out.len() < limit && (!strict || out.is_empty()) {
        let mut rest = Vec::new();
        for d in drives.iter() {
            // Only what is really called that.
            let good = d
                .best(&q, d.map.head.own as usize..d.map.head.names as usize, false)
                .into_iter()
                .filter(|b| b.0 > 480)
                .collect();
            d.check(&q, good, false, &mut rest);
        }
        rest.sort_by_key(|o| Reverse(o.0));
        out.extend(rest);
    }
    let mut seen = HashSet::new();
    out.retain(|o| seen.insert(o.2.clone()));
    out.into_iter().take(limit).map(|(_, d, p)| (d, p)).collect()
}

/// What someone who types it is after: a name, the folders it is in as far as they were typed, and whether it is a folder.
pub struct Ask {
    pub name: String,
    pub above: Vec<String>,
    pub folder: bool,
}

/// Without the line that agents and compilers write behind a file: "src/main.rs:12:5", "main.rs(12)".
pub fn without_line(text: &str) -> &str {
    let mut t = text.trim().trim_matches(['"', '`', '\'']);
    let number = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == ',');
    let file = |t: &str| t.len() > 2 && t.contains(['.', '/', '\\']);
    if let Some((a, _)) = t.strip_suffix(')').and_then(|r| r.rsplit_once('(')).filter(|(a, n)| number(n) && file(a)) {
        t = a;
    }
    while let Some((a, _)) = t.rsplit_once(':').filter(|(a, n)| (number(n) || n.is_empty()) && file(a)) {
        t = a;
    }
    t
}

pub fn ask(text: &str) -> Ask {
    let t = without_line(text);
    let folder = [" folder", " directory"]
        .iter()
        .find_map(|w| t.to_lowercase().strip_suffix(w).map(|r| r.trim().len()))
        .filter(|n| *n > 1);
    let t = folder.map_or(t, |n| t.get(..n).unwrap_or(t));
    let mut parts: Vec<String> =
        t.split(['/', '\\']).filter(|p| !p.is_empty() && *p != "." && *p != "..").map(String::from).collect();
    let name = if t.contains(['/', '\\']) {
        parts.pop().unwrap_or_default()
    } else {
        parts.clear();
        t.to_string()
    };
    Ask { name, above: parts, folder: folder.is_some() }
}

/// Files and folders for what was typed, best first.
pub fn find(drives: &mut [Drive], text: &str, limit: usize, strict: bool) -> Vec<(bool, String)> {
    let a = ask(text);
    if a.above.is_empty() && !a.folder {
        return look(drives, &a.name, limit, strict);
    }
    // The nearest of the folders say the most.
    let words = std::iter::once(&a.name).chain(a.above.iter().rev()).cloned().collect::<Vec<_>>().join(" ");
    let end = format!("\\{}", a.above.iter().chain([&a.name]).cloned().collect::<Vec<_>>().join("\\")).to_lowercase();
    let mut hits = look(drives, &words, 48, false);
    hits.retain(|(folder, p)| (*folder || !a.folder) && (a.above.is_empty() || p.to_lowercase().ends_with(&end)));
    if hits.is_empty() {
        return look(drives, text, limit, strict);
    }
    hits.truncate(limit);
    hits
}

/// Whether a file or folder is called exactly that, with or without its ending.
pub fn called(path: &str, name: &str) -> bool {
    let (own, name) = (path.rsplit('\\').next().unwrap_or_default().to_lowercase(), name.trim().to_lowercase());
    own == name || own.rsplit_once('.').is_some_and(|(stem, _)| stem == name)
}

/// What is called exactly that among the things programs keep for themselves.
pub fn by_name(drives: &[Drive], text: &str) -> Vec<(bool, String)> {
    let q = Query::new(text);
    let mut out = Vec::new();
    for d in drives {
        let good = d
            .best(&q, d.map.head.own as usize..d.map.head.names as usize, false)
            .into_iter()
            .filter(|b| b.0 > 480)
            .collect();
        d.check(&q, good, false, &mut out);
    }
    out.retain(|o| called(&o.2, text));
    // The name as it was typed goes ahead of one with an ending.
    out.sort_by_key(|o| (!o.2.to_lowercase().ends_with(&format!("\\{}", text.trim().to_lowercase())), Reverse(o.0)));
    out.into_iter().map(|(_, d, p)| (d, p)).collect()
}

/// Whether the helper should bring the index up to date.
pub fn stale() -> bool {
    letters().into_iter().any(|l| {
        let Some(file) = newest(l) else { return true };
        let age =
            std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        let mut head = [Head::default()];
        let bytes = unsafe { std::slice::from_raw_parts_mut(head.as_mut_ptr().cast::<u8>(), size_of::<Head>()) };
        use std::io::Read;
        if std::fs::File::open(&file).and_then(|mut f| f.read_exact(bytes)).is_err() || head[0].magic != MAGIC {
            return true;
        }
        match Journal::open(l) {
            // The journal holds the last 32 MB or more; a third of that is far from the edge.
            Some(j) => {
                j.id != head[0].journal
                    || j.next - head[0].usn > 10 << 20
                    || (age > Duration::from_secs(3600) && j.next != head[0].usn)
            }
            None => age > Duration::from_secs(24 * 3600),
        }
    })
}

/// Brings every drive's index up to date, or makes it. Runs in the helper process.
pub fn update(rebuild: bool, say: bool) -> bool {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    letters().into_iter().all(|l| {
        let began = std::time::Instant::now();
        let old = newest(l).filter(|_| !rebuild).and_then(|p| Map::open(&p));
        let journal = Journal::open(l);
        let changes = old
            .as_ref()
            .zip(journal.as_ref())
            .filter(|(m, j)| j.id == m.head.journal)
            .and_then(|(m, j)| j.since(m.head.usn));
        let (mut how, mut at) = (String::from("read whole drive"), journal.as_ref().map_or(0, |j| j.next));
        let tree = match (&old, changes) {
            (Some(m), Some((changed, next))) => {
                let mut t = Tree::of(m, l);
                t.refresh(&changed);
                how = format!("{} folders had changed", changed.len());
                at = next;
                Some(t)
            }
            _ => Tree::new(l).map(|mut t| {
                t.walk(vec![(t.root, format!(r"{l}:\"))]);
                t
            }),
        };
        let Some(tree) = tree else { return false };
        let dir = crate::helper::cache();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let (temp, to) = (dir.join(format!("files-{l}.new")), dir.join(format!("files-{l}-{now:014}.idx")));
        let Ok(head) = tree.write(journal.as_ref().map_or(0, |j| j.id), at, &home, &temp) else { return false };
        if std::fs::rename(&temp, &to).is_err() {
            return false;
        }
        drop(tree);
        drop(old);
        for f in files(l).into_iter().filter(|f| *f != to) {
            let _ = std::fs::remove_file(f);
        }
        if say {
            let own = Map::open(&to).map_or(0, |m| m.dirs().partition_point(|d| d.start < m.head.own));
            println!(
                "{l}: {} files in {} folders ({own} of them yours), {how}, {:.0} ms, {:.1} MB on disk",
                head.files,
                head.dirs,
                began.elapsed().as_secs_f64() * 1000.0,
                std::fs::metadata(&to).map_or(0, |m| m.len()) as f64 / 1e6
            );
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanning_finds_every_place_in_any_case() {
        let text: Vec<u8> = b"\x01Factorio.zip\x02my FACTORIO saves\x01fact.txt\x01xfactorio".to_vec();
        let mut at = Vec::new();
        scan(&text, b"factorio", &mut |i| at.push(i));
        assert_eq!(at, [1, 17, 42]);
        for n in 0..40 {
            let mut t = vec![b'.'; n];
            t.extend(b"aB");
            let mut at = Vec::new();
            scan(&t, b"ab", &mut |i| at.push(i));
            assert_eq!(at, [n]);
        }
    }

    #[test]
    fn better_names_rate_higher() {
        let r = |q: &str, name: &str| {
            Query::new(q).rate(name.as_bytes(), false, &mut Vec::new(), |w| r"c:\users\me\tax 2024".contains(w))
        };
        assert!(r("report", "Report.pdf") > r("report", "report final.pdf"));
        assert!(r("report", "report final.pdf") > r("report", "my report.pdf"));
        assert!(r("report", "my report.pdf") > r("report", "myreport.pdf"));
        assert!(r("report", "MyReport.pdf") > r("report", "myreport.pdf"));
        assert!(r("report", "report.pdf") > r("report", "report.dll"));
        // Words in any order, and in the folder's name.
        assert!(r("final report", "report-final.pdf").is_some());
        assert!(r("2024 letter", "letter.docx").is_some());
        assert!(r("2025 letter", "letter.docx").is_none());
        assert!(r("cv", "CV Ada.pdf").is_some());
        assert!(r("cv", "abcvd.pdf").is_none());
        assert!(r("édi", "Éditeur.txt").is_some());
    }

    /// A folder on the real drive is read, changed in every way, and brought up to date.
    #[test]
    fn changes_are_followed() {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("tileshell-index-{}", std::process::id()));
        let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
        let make = |p: &str| {
            std::fs::create_dir_all(dir.join(p).parent().unwrap()).unwrap();
            std::fs::write(dir.join(p), "x").unwrap();
        };
        for p in ["a/one.txt", "a/deep/two.txt", "b/three.txt", "gone/four.txt"] {
            make(p);
        }
        let letter = dir.to_string_lossy().chars().next().unwrap();
        let mut t = Tree::new(letter).unwrap();
        let h = open(&dir.to_string_lossy(), FILE_READ_ATTRIBUTES.0).unwrap();
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(h.0, &mut i) }.unwrap();
        // The folder stands in for the root of a drive, one level down.
        let (root, top) = (t.root, (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64);
        let rest = dir.to_string_lossy()[3..].to_string();
        t.nodes.insert(
            root,
            Node { parent: 0, name: "".into(), names: Cow::Owned([&[FOLDER][..], rest.as_bytes()].concat()) },
        );
        t.nodes.insert(top, Node { parent: root, name: rest.clone().into(), names: Cow::Borrowed(&[]) });
        let journal = Journal::open(letter).unwrap();
        t.walk(vec![(top, dir.to_string_lossy().into())]);
        let file = dir.with_extension("idx");
        t.write(journal.id, journal.next, "", &file).unwrap();

        std::fs::rename(dir.join("a/deep"), dir.join("b/moved")).unwrap();
        std::fs::remove_dir_all(dir.join("gone")).unwrap();
        std::fs::rename(dir.join("a/one.txt"), dir.join("a/uno.txt")).unwrap();
        make("new/inner/five.txt");

        let map = Map::open(&file).unwrap();
        let mut d = Drive {
            letter,
            at: map.head.usn,
            map,
            journal: Some(journal),
            stale: HashSet::new(),
            names: Vec::new(),
            lists: Vec::new(),
            moved: HashMap::new(),
            new: Vec::new(),
            known: HashMap::new(),
        };
        let look = |d: &mut Drive, q: &str| -> Vec<String> {
            let mut found: Vec<String> = find(std::slice::from_mut(d), q, 50, false)
                .into_iter()
                .map(|f| f.1)
                .filter_map(|p| Some(p.strip_prefix(&*dir.to_string_lossy())?.to_string()))
                .collect();
            found.sort();
            found
        };
        let expect = |d: &mut Drive| {
            assert_eq!(look(d, "two"), [r"\b\moved\two.txt"]);
            assert_eq!(look(d, "uno"), [r"\a\uno.txt"]);
            assert_eq!(look(d, "five"), [r"\new\inner\five.txt"]);
            assert_eq!(look(d, "three"), [r"\b\three.txt"]);
            assert_eq!(look(d, "inner"), [r"\new\inner"]);
            assert!(look(d, "one").is_empty() && look(d, "four").is_empty() && look(d, "gone").is_empty());
        };
        expect(&mut d);
        // A change while search is open.
        make("new/six.txt");
        std::fs::remove_file(dir.join("b/three.txt")).unwrap();
        assert_eq!(look(&mut d, "six"), [r"\new\six.txt"]);
        assert!(look(&mut d, "three").is_empty());
        make("b/three.txt");

        // The helper arrives at the same answers.
        let map = Map::open(&file).unwrap();
        let mut j = Journal::open(letter).unwrap();
        let (changed, next) = j.since(map.head.usn).unwrap();
        let mut t = Tree::of(&map, letter);
        t.refresh(&changed.into_iter().filter(|c| *c != root).collect());
        let second = dir.with_extension("idx2");
        t.write(j.id, next, "", &second).unwrap();
        j.look();
        let map = Map::open(&second).unwrap();
        let mut d = Drive {
            letter,
            at: map.head.usn,
            map,
            journal: Some(j),
            stale: HashSet::new(),
            names: Vec::new(),
            lists: Vec::new(),
            moved: HashMap::new(),
            new: Vec::new(),
            known: HashMap::new(),
        };
        expect(&mut d);
        assert_eq!(look(&mut d, "six"), [r"\new\six.txt"]);
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_file(second);
    }
}
