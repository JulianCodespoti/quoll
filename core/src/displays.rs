//! The monitors: which there are, how each is set, and setting them.
//!
//! Windows takes a second or two for a change, so it is made by a helper process (`session`). When the picture may stay
//! dark after it, that process also takes it back by itself unless someone says within a few seconds that all is well;
//! it does so even when the shell is gone. Until then nothing is written down, so that a restart brings the old settings too.

use crate::gfx::Rect;
use crate::hub::{self, Note, Value, Values};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::{BOOL, PCWSTR};

const NONE: u32 = u32::MAX;
const ACTIVE: u32 = 1;
/// How long a change waits for an answer before it is taken back.
pub const TRIAL: u64 = 15;
/// The steps Windows offers for the size of text and windows.
const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

// ---- what there is ----

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mode {
    pub w: i32,
    pub h: i32,
    pub rates: Vec<f64>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Display {
    /// The same for the same monitor on the same socket, also after a restart.
    pub id: String,
    pub name: String,
    pub link: &'static str,
    /// Made up by a program, for streaming.
    pub made_up: bool,
    pub on: bool,
    pub x: i32,
    pub y: i32,
    /// As it lies on the desk without being turned.
    pub w: i32,
    pub h: i32,
    pub hz: f64,
    /// Quarter turns.
    pub turn: i32,
    /// The size it is built for.
    pub best: (i32, i32),
    pub modes: Vec<Mode>,
    pub scale: Option<u32>,
    pub scales: Vec<u32>,
    pub advised: u32,
    pub hdr: Option<bool>,
    pub bits: u32,
    /// How bright white is while HDR is on, in nits.
    pub white: Option<u32>,
    /// Whether Windows brings the colours of every program in line with the monitor, where it can.
    pub wide: Option<bool>,
    /// Its wallpaper.
    pub picture: String,
    /// It shows the same as this one.
    pub twin: Option<String>,
    /// Windows' name for its picture, such as `\\.\DISPLAY1`.
    pub view: String,
}

struct Lit {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

fn query(what: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Lit, String> {
    // Between asking for the size and asking for the list, a monitor may come or go.
    for _ in 0..3 {
        let (mut p, mut m) = (0, 0);
        unsafe {
            GetDisplayConfigBufferSizes(what, &mut p, &mut m).ok().map_err(|e| e.to_string())?;
            let (mut paths, mut modes) = (
                vec![DISPLAYCONFIG_PATH_INFO::default(); p as usize],
                vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize],
            );
            if QueryDisplayConfig(what, &mut p, paths.as_mut_ptr(), &mut m, modes.as_mut_ptr(), None) == ERROR_SUCCESS {
                paths.truncate(p as usize);
                modes.truncate(m as usize);
                return Ok(Lit { paths, modes });
            }
        }
    }
    Err("Windows does not say which monitors there are".into())
}

fn header<T>(kind: i32, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
        size: size_of::<T>() as u32,
        adapterId: adapter,
        id,
    }
}

fn words(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

fn target(p: &DISPLAYCONFIG_PATH_INFO) -> DISPLAYCONFIG_TARGET_DEVICE_NAME {
    let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(2, p.targetInfo.adapterId, p.targetInfo.id),
        ..Default::default()
    };
    unsafe { DisplayConfigGetDeviceInfo(&mut t.header) };
    t
}

fn id(t: &DISPLAYCONFIG_TARGET_DEVICE_NAME) -> String {
    short(&words(&t.monitorDevicePath))
}

/// The middle of Windows' long name: the model, and the socket it is on.
pub fn short(path: &str) -> String {
    let mut parts = path.split('#').skip(1);
    match (parts.next(), parts.next()) {
        (Some(model), Some(place)) => format!("{model}#{place}"),
        _ => path.into(),
    }
}

fn link(t: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> &'static str {
    match t.0 {
        5 => "HDMI",
        10 | 11 => "DisplayPort",
        18 => "USB-C",
        4 => "DVI",
        0 => "VGA",
        15 => "Miracast",
        16 | 17 => "Virtual",
        6 | i32::MIN => "Built in",
        _ => "",
    }
}

fn view(p: &DISPLAYCONFIG_PATH_INFO) -> String {
    let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(1, p.sourceInfo.adapterId, p.sourceInfo.id),
        ..Default::default()
    };
    unsafe { DisplayConfigGetDeviceInfo(&mut s.header) };
    words(&s.viewGdiDeviceName)
}

fn hertz(r: DISPLAYCONFIG_RATIONAL) -> f64 {
    r.Numerator as f64 / r.Denominator.max(1) as f64
}

/// Windows lists 59.94 as 59. Films and television have such rates a thousandth below the whole ones.
fn rate(whole: u32) -> f64 {
    match whole {
        23 | 29 | 47 | 59 | 71 | 119 | 143 | 239 => (whole + 1) as f64 * 1000.0 / 1001.0,
        n => n as f64,
    }
}

fn current(view: &str) -> Option<(i32, i32)> {
    let wide: Vec<u16> = view.encode_utf16().chain([0]).collect();
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe {
        EnumDisplaySettingsExW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m, ENUM_DISPLAY_SETTINGS_FLAGS(0))
    }
    .as_bool()
    .then_some((m.dmPelsWidth as i32, m.dmPelsHeight as i32))
}

/// Every size a monitor takes, the largest first, with its rates.
fn modes(view: &str, turned: bool) -> Vec<Mode> {
    let wide: Vec<u16> = view.encode_utf16().chain([0]).collect();
    let mut out: Vec<Mode> = Vec::new();
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    for n in 0.. {
        if !unsafe {
            EnumDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(n),
                &mut m,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
        }
        .as_bool()
        {
            break;
        }
        // Colours of 32 bits, and no half pictures.
        if m.dmBitsPerPel != 32 || unsafe { m.Anonymous2.dmDisplayFlags } & 2 != 0 {
            continue;
        }
        let (w, h) = (m.dmPelsWidth as i32, m.dmPelsHeight as i32);
        let (w, h) = if turned { (h, w) } else { (w, h) };
        let hz = rate(m.dmDisplayFrequency);
        let i = out.iter().position(|o| (o.w, o.h) == (w, h)).unwrap_or_else(|| {
            out.push(Mode { w, h, rates: Vec::new() });
            out.len() - 1
        });
        if !out[i].rates.contains(&hz) {
            out[i].rates.push(hz);
        }
    }
    out.iter_mut().for_each(|m| m.rates.sort_by(f64::total_cmp));
    out.sort_by_key(|m| (-m.w * m.h, -m.w));
    out
}

/// What Windows knows about the size of things on a monitor: the smallest, present and largest step from its own advice.
/// It uses these two questions itself but does not describe them.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Steps {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    least: i32,
    now: i32,
    most: i32,
}

#[repr(C)]
struct SetStep {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    step: i32,
}

fn steps(adapter: LUID, source: u32) -> Option<Steps> {
    let mut s = Steps { header: header::<Steps>(-3, adapter, source), ..Default::default() };
    (unsafe { DisplayConfigGetDeviceInfo(&mut s.header) } == 0).then_some(s)
}

/// What a monitor can do with colours. Newer versions of Windows tell HDR from other wide colours.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Colors {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    bits: u32,
    encoding: i32,
    depth: u32,
    mode: i32,
}

#[repr(C)]
struct SetColors {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    on: u32,
}

#[repr(C)]
struct SetWhite {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    level: u32,
    last: u8,
}

/// Whether HDR is on, if there is any, the bits of a colour, and whether colours are managed, if they can be.
fn colors(adapter: LUID, target: u32) -> (Option<bool>, u32, Option<bool>) {
    let mut c = Colors { header: header::<Colors>(15, adapter, target), ..Default::default() };
    if unsafe { DisplayConfigGetDeviceInfo(&mut c.header) } == 0 {
        let pair = |has: u32, on: u32| (c.bits & 1 << has != 0).then_some(c.bits & 1 << on != 0);
        return (pair(4, 5), c.depth, pair(6, 7));
    }
    let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(9, adapter, target),
        ..Default::default()
    };
    if unsafe { DisplayConfigGetDeviceInfo(&mut c.header) } != 0 {
        return (None, 0, None);
    }
    let bits = unsafe { c.Anonymous.value };
    ((bits & 1 != 0).then_some(bits & 2 != 0), c.bitsPerColorChannel, None)
}

fn set_hdr(adapter: LUID, target: u32, on: bool) {
    let new = SetColors { header: header::<SetColors>(16, adapter, target), on: on as u32 };
    if unsafe { DisplayConfigSetDeviceInfo(&new.header) } != 0 {
        let old = SetColors { header: header::<SetColors>(10, adapter, target), on: on as u32 };
        unsafe { DisplayConfigSetDeviceInfo(&old.header) };
    }
}

fn source_mode(l: &Lit, p: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_SOURCE_MODE> {
    let m = l.modes.get(unsafe { p.sourceInfo.Anonymous.modeInfoIdx } as usize)?;
    (m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE).then_some(unsafe { m.Anonymous.sourceMode })
}

/// Every monitor that is connected, from left to right, those that are off last.
pub fn read() -> Vec<Display> {
    let Ok(l) = query(QDC_ALL_PATHS) else { return Vec::new() };
    let mut out: Vec<Display> = Vec::new();
    let mut seen: Vec<(LUID, u32)> = Vec::new();
    let mut views: Vec<((LUID, u32), String)> = Vec::new();
    // The path in use, if any, comes before the ways a monitor might also be driven.
    let mut order: Vec<&DISPLAYCONFIG_PATH_INFO> =
        l.paths.iter().filter(|p| p.flags & ACTIVE != 0 || p.targetInfo.targetAvailable.as_bool()).collect();
    order.sort_by_key(|p| p.flags & ACTIVE == 0);
    for p in order {
        let at = (p.targetInfo.adapterId, p.targetInfo.id);
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        let t = target(p);
        let mut d = Display {
            id: id(&t),
            name: words(&t.monitorFriendlyDeviceName),
            link: link(t.outputTechnology),
            ..Default::default()
        };
        // One that a program made up hangs on a card that is not in the PC, and says it had a cable.
        let mut card = DISPLAYCONFIG_ADAPTER_NAME {
            header: header::<DISPLAYCONFIG_ADAPTER_NAME>(4, at.0, 0),
            ..Default::default()
        };
        unsafe { DisplayConfigGetDeviceInfo(&mut card.header) };
        if words(&card.adapterDevicePath).to_uppercase().contains("ROOT#") {
            d.link = "Virtual";
        }
        d.made_up = d.link == "Virtual";
        let mut best = DISPLAYCONFIG_TARGET_PREFERRED_MODE {
            header: header::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>(3, at.0, at.1),
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut best.header) } == 0 {
            d.best = (best.width as i32, best.height as i32);
            d.hz = hertz(best.targetMode.targetVideoSignalInfo.vSyncFreq);
        }
        (d.w, d.h) = d.best;
        if let Some(s) = source_mode(&l, p).filter(|_| p.flags & ACTIVE != 0) {
            d.on = true;
            d.turn = (p.targetInfo.rotation.0 - 1).clamp(0, 3);
            d.view = view(p);
            // Of a turned one some drivers name the size before it is turned, others the one after. The desktop's own is certain.
            let (w, h) = current(&d.view).unwrap_or((s.width as i32, s.height as i32));
            (d.x, d.y, d.w, d.h) = (s.position.x, s.position.y, w, h);
            if d.turn % 2 == 1 {
                (d.w, d.h) = (h, w);
            }
            d.hz = hertz(p.targetInfo.refreshRate);
            d.modes = modes(&d.view, d.turn % 2 == 1);
            let source = (p.sourceInfo.adapterId, p.sourceInfo.id);
            d.twin = views.iter().find(|v| v.0 == source).map(|v| v.1.clone());
            views.push((source, d.id.clone()));
            if let Some(s) = steps(source.0, source.1) {
                let own = s.least.unsigned_abs() as usize;
                let last = (own as i32 + s.most).clamp(0, SCALES.len() as i32 - 1) as usize;
                d.scales = SCALES[..=last].to_vec();
                d.advised = SCALES.get(own).copied().unwrap_or(100);
                d.scale = SCALES.get((own as i32 + s.now.clamp(s.least, s.most)).max(0) as usize).copied();
            }
            (d.hdr, d.bits, d.wide) = colors(at.0, at.1);
            if d.hdr == Some(true) {
                let mut w = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                    header: header::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(11, at.0, at.1),
                    ..Default::default()
                };
                if unsafe { DisplayConfigGetDeviceInfo(&mut w.header) } == 0 {
                    d.white = Some(w.SDRWhiteLevel * 80 / 1000);
                }
            }
        }
        out.push(d);
    }
    // Two of one model on one kind of socket still need names that differ.
    for i in 1..out.len() {
        while out[..i].iter().any(|d| d.id == out[i].id) {
            out[i].id.push('+');
        }
    }
    out.sort_by_key(|d| (!d.on, d.x, d.y));
    out
}

// ---- setting them ----

/// How one monitor is to be.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Want {
    pub id: String,
    pub on: bool,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub hz: f64,
    pub turn: i32,
    pub twin: Option<String>,
    pub scale: Option<u32>,
    pub hdr: Option<bool>,
}

impl Want {
    /// The room it takes on the desktop.
    pub fn area(&self) -> Rect {
        if self.turn % 2 == 1 {
            Rect::new(self.x, self.y, self.h, self.w)
        } else {
            Rect::new(self.x, self.y, self.w, self.h)
        }
    }

    fn of(d: &Display) -> Want {
        Want {
            id: d.id.clone(),
            on: d.on,
            x: d.x,
            y: d.y,
            w: d.w,
            h: d.h,
            hz: d.hz,
            turn: d.turn,
            twin: d.twin.clone(),
            scale: d.scale,
            hdr: d.hdr,
        }
    }
}

/// All of them in one line, for the helper and for the file of saved arrangements.
pub fn write(list: &[Want]) -> String {
    let one = |w: &Want| {
        let or = |v: Option<String>| v.unwrap_or("-".into());
        format!(
            "{},{},{},{},{},{},{:.3},{},{},{},{}",
            w.id,
            w.on as u8,
            w.x,
            w.y,
            w.w,
            w.h,
            w.hz,
            w.turn,
            or(w.twin.clone()),
            or(w.scale.map(|s| s.to_string())),
            or(w.hdr.map(|h| (h as u8).to_string()))
        )
    };
    list.iter().map(one).collect::<Vec<_>>().join(";")
}

pub fn parse(line: &str) -> Option<Vec<Want>> {
    let one = |t: &str| {
        let f: Vec<&str> = t.split(',').collect();
        let n = |i: usize| f[i].parse::<i32>().ok();
        let maybe = |i: usize| Some(f[i]).filter(|v| *v != "-");
        (f.len() == 11).then_some(())?;
        Some(Want {
            id: f[0].into(),
            on: f[1] == "1",
            x: n(2)?,
            y: n(3)?,
            w: n(4)?,
            h: n(5)?,
            hz: f[6].parse().ok()?,
            turn: n(7)?.rem_euclid(4),
            twin: maybe(8).map(String::from),
            scale: maybe(9).and_then(|v| v.parse().ok()),
            hdr: maybe(10).map(|v| v == "1"),
        })
    };
    line.trim().split(';').map(one).collect()
}

/// Whether the mouse can get from one to the other: they share a piece of an edge.
fn touch(a: Rect, b: Rect) -> bool {
    let (across, down) = (a.right().min(b.right()) - a.x.max(b.x), a.bottom().min(b.bottom()) - a.y.max(b.y));
    (across == 0 && down > 0) || (down == 0 && across > 0)
}

fn over(a: Rect, b: Rect) -> bool {
    a.right().min(b.right()) > a.x.max(b.x) && a.bottom().min(b.bottom()) > a.y.max(b.y)
}

/// Where a monitor comes to lie when it is let go at `m`: beside one of the others, with nothing between and nothing over
/// another, as near as can be. Edges and middles that are within `grip` of each other are brought into line.
pub fn land(others: &[Rect], m: Rect, grip: i32) -> Rect {
    if others.is_empty() {
        return Rect { x: 0, y: 0, ..m };
    }
    // Along the shared edge: in line if it nearly is, and never so far off that the mouse would hardly find the way.
    let along = |at: i32, size: i32, from: i32, room: i32| {
        let lap = (size.min(room) / 8).max(1);
        let near = [from, from + room - size, from + (room - size) / 2]
            .into_iter()
            .min_by_key(|t| (t - at).abs())
            .filter(|t| (t - at).abs() <= grip);
        near.unwrap_or(at.clamp(from - size + lap, from + room - lap))
    };
    let far = |r: &Rect| (r.x - m.x) as i64 * (r.x - m.x) as i64 + (r.y - m.y) as i64 * (r.y - m.y) as i64;
    let beside = others.iter().flat_map(|o| {
        let (x, y) = (along(m.x, m.w, o.x, o.w), along(m.y, m.h, o.y, o.h));
        [
            Rect { x: o.x - m.w, y, ..m },
            Rect { x: o.right(), y, ..m },
            Rect { x, y: o.y - m.h, ..m },
            Rect { x, y: o.bottom(), ..m },
        ]
    });
    // What lies in the way may leave no place there; then in line with whoever is in the way.
    let mut free: Vec<Rect> = beside.collect();
    let blocked: Vec<Rect> = free.iter().filter(|r| others.iter().any(|o| over(**r, *o))).copied().collect();
    for r in blocked {
        for o in others.iter().filter(|o| over(r, **o)) {
            free.extend([
                Rect { x: o.x - r.w, ..r },
                Rect { x: o.right(), ..r },
                Rect { y: o.y - r.h, ..r },
                Rect { y: o.bottom(), ..r },
            ]);
        }
    }
    free.retain(|r| !others.iter().any(|o| over(*r, *o)) && others.iter().any(|o| touch(*r, *o)));
    free.into_iter().min_by_key(far).unwrap_or_else(|| {
        let last = others.iter().max_by_key(|o| o.right()).unwrap();
        Rect { x: last.right(), y: last.y, ..m }
    })
}

/// Puts all of them together again after one was moved or got another size. The first stays where it is.
pub fn gather(list: &[Rect]) -> Vec<Rect> {
    let mut out: Vec<Option<Rect>> = vec![None; list.len()];
    if let Some(f) = list.first() {
        out[0] = Some(*f);
    }
    loop {
        let placed: Vec<Rect> = out.iter().flatten().copied().collect();
        let waiting: Vec<usize> = (0..list.len()).filter(|i| out[*i].is_none()).collect();
        // Whoever still fits as it is comes before those that have to move.
        let fits = |i: &usize| placed.iter().any(|p| touch(*p, list[*i])) && !placed.iter().any(|p| over(*p, list[*i]));
        let mid = |r: &Rect| ((r.x + r.w / 2) as i64, (r.y + r.h / 2) as i64);
        let near = |i: &usize| {
            placed.iter().map(|p| (mid(p).0 - mid(&list[*i]).0).abs() + (mid(p).1 - mid(&list[*i]).1).abs()).min()
        };
        match waiting.iter().find(|i| fits(i)).copied() {
            Some(i) => out[i] = Some(list[i]),
            None => match waiting.into_iter().min_by_key(near) {
                Some(i) => out[i] = Some(land(&placed, list[i], 0)),
                None => return placed,
            },
        }
    }
}

/// Makes the list one that Windows takes: together, without gaps, and the main one at the corner where all counting begins.
pub fn tidy(list: &mut [Want]) {
    // The one at the corner is the main one; when it is off, or shows another's picture, the next takes its place.
    let own = |w: &Want| w.on && w.twin.is_none();
    let mut order: Vec<usize> = (0..list.len()).filter(|i| own(&list[*i])).collect();
    order.sort_by_key(|i| (list[*i].x.abs() + list[*i].y.abs(), *i));
    let areas: Vec<Rect> = order.iter().map(|i| list[*i].area()).collect();
    let placed = gather(&areas);
    let Some(corner) = placed.first().copied() else { return };
    for (i, r) in order.into_iter().zip(placed) {
        (list[i].x, list[i].y) = (r.x - corner.x, r.y - corner.y);
    }
    for i in 0..list.len() {
        if let Some(t) = list[i].twin.clone() {
            match list.iter().find(|w| w.id == t && own(w)).cloned() {
                Some(t) => (list[i].x, list[i].y, list[i].w, list[i].h, list[i].turn) = (t.x, t.y, t.w, t.h, t.turn),
                None => list[i].on = false,
            }
        }
    }
}

fn refused(code: i32) -> String {
    match code as u32 {
        5 => "Windows does not allow it just now".into(),
        31 | 50 | 87 | 1610 => "The graphics card cannot show it like that".into(),
        n => format!("Windows refused ({n})"),
    }
}

/// The list in Windows' own terms.
fn plan(list: &mut [Want]) -> Result<Lit, String> {
    if !list.iter().any(|w| w.on) {
        return Err("One monitor has to stay on".into());
    }
    let l = query(QDC_ALL_PATHS)?;
    let names: HashMap<(u32, i32, u32), String> = l
        .paths
        .iter()
        .filter(|p| p.flags & ACTIVE != 0 || p.targetInfo.targetAvailable.as_bool())
        .map(|p| (key(p.targetInfo.adapterId, p.targetInfo.id), p))
        .collect::<HashMap<_, _>>()
        .into_iter()
        .map(|(k, p)| (k, id(&target(p))))
        .collect();
    let to =
        |p: &DISPLAYCONFIG_PATH_INFO, w: &Want| names.get(&key(p.targetInfo.adapterId, p.targetInfo.id)) == Some(&w.id);
    let now = |w: &Want| l.paths.iter().find(|p| p.flags & ACTIVE != 0 && to(p, w));
    let before = read();
    let mut used: Vec<(u32, i32, u32)> = Vec::new();
    // What is in use by one that stays on is not for others.
    let held: Vec<(u32, i32, u32)> = list
        .iter()
        .filter(|w| w.on && w.twin.is_none())
        .filter_map(now)
        .map(|p| key(p.sourceInfo.adapterId, p.sourceInfo.id))
        .collect();
    let (mut paths, mut modes): (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) = Default::default();
    let mut owner: HashMap<String, (DISPLAYCONFIG_PATH_SOURCE_INFO, u32)> = HashMap::new();
    list.sort_by_key(|w| (w.twin.is_some(), w.x.abs() + w.y.abs()));
    for w in list.iter().filter(|w| w.on) {
        let was = before.iter().find(|d| d.id == w.id && d.on);
        let mut p = match &w.twin {
            Some(t) => {
                let (s, _) = owner.get(t).ok_or("There is nothing to show twice")?;
                let same = |p: &&DISPLAYCONFIG_PATH_INFO| {
                    to(p, w) && key(p.sourceInfo.adapterId, p.sourceInfo.id) == key(s.adapterId, s.id)
                };
                *l.paths
                    .iter()
                    .find(same)
                    .ok_or("These two hang on different graphics cards, so they cannot show the same")?
            }
            None => {
                let own = now(w).filter(|p| !used.contains(&key(p.sourceInfo.adapterId, p.sourceInfo.id)));
                let free = |p: &&DISPLAYCONFIG_PATH_INFO| {
                    to(p, w) && {
                        let k = key(p.sourceInfo.adapterId, p.sourceInfo.id);
                        !used.contains(&k) && !held.contains(&k)
                    }
                };
                *own.or_else(|| l.paths.iter().find(free))
                    .ok_or(format!("{} is not connected", w.id.split('#').next().unwrap_or("It")))?
            }
        };
        let source = key(p.sourceInfo.adapterId, p.sourceInfo.id);
        p.flags |= ACTIVE;
        let at = match w.twin.as_ref().and_then(|t| owner.get(t)) {
            Some((_, at)) => *at,
            None => {
                used.push(source);
                let r = w.area();
                let mut m = DISPLAYCONFIG_MODE_INFO {
                    infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                    id: p.sourceInfo.id,
                    adapterId: p.sourceInfo.adapterId,
                    ..Default::default()
                };
                m.Anonymous.sourceMode = DISPLAYCONFIG_SOURCE_MODE {
                    width: r.w as u32,
                    height: r.h as u32,
                    pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                    position: POINTL { x: r.x, y: r.y },
                };
                modes.push(m);
                modes.len() as u32 - 1
            }
        };
        p.sourceInfo.Anonymous.modeInfoIdx = at;
        owner.insert(w.id.clone(), (p.sourceInfo, at));
        // One that stays as it is keeps its signal, so that it does not even flicker.
        let signal = l.modes.get(unsafe { p.targetInfo.Anonymous.modeInfoIdx } as usize).copied();
        let same = was.is_some_and(|d| {
            (d.w, d.h, d.turn) == (w.w, w.h, w.turn) && (d.hz - w.hz).abs() < 0.02 && d.twin == w.twin
        });
        match signal.filter(|m| same && m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET) {
            Some(m) => {
                modes.push(m);
                p.targetInfo.Anonymous.modeInfoIdx = modes.len() as u32 - 1;
            }
            None => {
                p.targetInfo.Anonymous.modeInfoIdx = NONE;
                p.targetInfo.rotation = DISPLAYCONFIG_ROTATION(w.turn + 1);
                p.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
                // A rate is only taken together with this.
                p.targetInfo.scanLineOrdering = if w.hz > 0.0 {
                    DISPLAYCONFIG_SCANLINE_ORDERING_PROGRESSIVE
                } else {
                    DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED
                };
                p.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
                    Numerator: (w.hz * 1000.0).round() as u32,
                    Denominator: if w.hz > 0.0 { 1000 } else { 0 },
                };
            }
        }
        paths.push(p);
    }
    Ok(Lit { paths, modes })
}

/// Asks Windows to do it, or with `SDC_VALIDATE` only whether it could.
fn ask(l: &Lit, what: SET_DISPLAY_CONFIG_FLAGS) -> Result<(), String> {
    match unsafe {
        SetDisplayConfig(Some(&l.paths), Some(&l.modes), what | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES)
    } {
        0 => Ok(()),
        n => Err(refused(n)),
    }
}

/// Sets all of them. With `keep` it also holds after a restart. What is on trial has to be written down even if nothing changes any more.
fn set(list: &[Want], keep: bool, tried: bool) -> Result<(), String> {
    let mut list = list.to_vec();
    tidy(&mut list);
    let before: Vec<Want> = read().iter().map(Want::of).collect();
    let still = |w: &Want| {
        before.iter().any(|b| {
            b.on == w.on
                && (!w.on || (b.area(), b.turn, &b.twin) == (w.area(), w.turn, &w.twin) && (b.hz - w.hz).abs() < 0.02)
                && b.id == w.id
        })
    };
    // Colours and scale alone need no new signal.
    if tried || !list.iter().all(still) {
        let l = plan(&mut list)?;
        ask(&l, SDC_VALIDATE)?;
        ask(&l, if keep { SDC_APPLY | SDC_SAVE_TO_DATABASE } else { SDC_APPLY })?;
    }
    // Sizes and colours are asked for anew: a monitor that has just come on has a way of its own.
    let Ok(l) = query(QDC_ONLY_ACTIVE_PATHS) else { return Ok(()) };
    for p in &l.paths {
        let own = id(&target(p));
        let Some(w) = list.iter().find(|w| w.id == own) else { continue };
        if let (Some(want), Some(s), None) = (w.scale, steps(p.sourceInfo.adapterId, p.sourceInfo.id), &w.twin) {
            let step = SCALES.iter().position(|v| *v == want).map(|i| i as i32 - s.least.abs());
            if let Some(step) = step.filter(|n| *n != s.now && (s.least..=s.most).contains(n)) {
                let new = SetStep { header: header::<SetStep>(-4, p.sourceInfo.adapterId, p.sourceInfo.id), step };
                unsafe { DisplayConfigSetDeviceInfo(&new.header) };
            }
        }
        if let Some(want) =
            w.hdr.filter(|h| colors(p.targetInfo.adapterId, p.targetInfo.id).0.is_some_and(|now| now != *h))
        {
            set_hdr(p.targetInfo.adapterId, p.targetInfo.id, want);
        }
    }
    Ok(())
}

fn key(a: LUID, n: u32) -> (u32, i32, u32) {
    (a.LowPart, a.HighPart, n)
}

/// Runs in the helper: `displays <seconds> <arrangement>`. Says on its output what became of it. With seconds, it then waits
/// for `keep`, `back` or another `set`, and goes back by itself when none comes.
pub fn session(seconds: u64, line: &str) -> i32 {
    let say = |s: &str| {
        println!("{s}");
        let _ = std::io::stdout().flush();
    };
    let Some(mut list) = parse(line) else {
        say("failed What was asked for makes no sense");
        return 1;
    };
    let before: Vec<Want> = read().iter().map(Want::of).collect();
    if let Err(e) = set(&list, seconds == 0, false) {
        say(&format!("failed {e}"));
        return 1;
    }
    say("done");
    if seconds == 0 {
        return 0;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(l);
        }
    });
    let mut end = Instant::now() + Duration::from_secs(seconds);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let told = match rx.recv_timeout(left) {
            Ok(l) => l,
            Err(e) => {
                // The shell may have gone; the time still runs.
                if e == std::sync::mpsc::RecvTimeoutError::Disconnected {
                    std::thread::sleep(left);
                }
                "back".into()
            }
        };
        match told.split_once(' ').unwrap_or((&told, "")) {
            ("keep", _) => {
                let done = set(&list, true, true);
                say(&done.map_or_else(|e| format!("failed {e}"), |()| "kept".into()));
                return 0;
            }
            ("set", l) => {
                let Some(new) = parse(l) else { continue };
                match set(&new, false, false) {
                    Ok(()) => {
                        list = new;
                        say("done");
                    }
                    Err(e) => say(&format!("failed {e}")),
                }
                end = Instant::now() + Duration::from_secs(seconds);
            }
            _ => {
                let done = set(&before, false, false);
                say(&done.map_or_else(|e| format!("failed {e}"), |()| "back".into()));
                return 0;
            }
        }
    }
}

/// Leaves only the monitors with this in their name on. Does nothing when none of them is on itself: the screen never goes dark
/// altogether.
pub fn only(keep: &str) -> Result<(), String> {
    let (all, keep) = (read(), keep.to_lowercase());
    let stays = |d: &Display| d.name.to_lowercase().contains(&keep);
    if !all.iter().any(|d| d.on && stays(d)) {
        return Err(format!("no monitor called \"{keep}\" is on; nothing was changed"));
    }
    let list: Vec<Want> = all.iter().map(|d| Want { on: d.on && stays(d), ..Want::of(d) }).collect();
    set(&list, true, false)
}

/// Every real monitor on, each where and how it was when they were last on together.
pub fn all() -> Result<(), String> {
    let all = read();
    let ids: Vec<String> = all.iter().filter(|d| d.on || !d.made_up).map(|d| d.id.clone()).collect();
    let was = recall(&ids).unwrap_or_default();
    let list: Vec<Want> = all
        .iter()
        .map(|d| was.iter().find(|w| w.id == d.id).cloned().unwrap_or(Want { on: ids.contains(&d.id), ..Want::of(d) }))
        .collect();
    set(&list, true, false)
}

// ---- for the shell ----

#[derive(Default)]
struct Known {
    list: Vec<Display>,
    /// Brightness and contrast, in percent, of those that can be asked over their cable.
    light: HashMap<String, (Option<u32>, Option<u32>)>,
    /// How those were that were on together, for every such company, the latest last. One that comes back finds its place again.
    was: Vec<Vec<Want>>,
    saved: Vec<Vec<Want>>,
    /// Until when a change is on trial, in seconds since 1970.
    trial: Option<f64>,
    error: String,
    loaded: bool,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// The helper that waits for an answer.
static SESSION: Mutex<Option<std::process::ChildStdin>> = Mutex::new(None);
const FILE: &str = "displays.tsv";

fn known<T>(f: impl FnOnce(&mut Known) -> T) -> T {
    let mut k = KNOWN.lock().unwrap();
    let k = k.get_or_insert_with(Known::default);
    if !std::mem::replace(&mut k.loaded, true) {
        for l in std::fs::read_to_string(crate::helper::cache().join(FILE)).unwrap_or_default().lines() {
            match l.split_once('\t') {
                Some(("was", v)) => k.was.extend(parse(v)),
                Some(("saved", v)) => k.saved.extend(parse(v)),
                _ => {}
            }
        }
    }
    f(k)
}

fn store(k: &Known) {
    let mut text: String = k.was.iter().map(|w| format!("was\t{}\n", write(w))).collect();
    k.saved.iter().for_each(|s| text += &format!("saved\t{}\n", write(s)));
    if !pretend() {
        let _ = crate::helper::keep(FILE, text.as_bytes());
    }
}

/// For trying the widget out: everything is shown as if it were done, and nothing is.
fn pretend() -> bool {
    std::env::var_os("TILESHELL_DISPLAYS").is_some()
}

fn maybe(v: Option<Value>) -> Value {
    v.unwrap_or(Value::Nil)
}

fn num(n: i32) -> Value {
    Value::Num(n as f64)
}

pub fn value(w: &Want) -> Value {
    Value::Map(vec![
        ("id".into(), w.id.as_str().into()),
        ("on".into(), w.on.into()),
        ("x".into(), num(w.x)),
        ("y".into(), num(w.y)),
        ("width".into(), num(w.w)),
        ("height".into(), num(w.h)),
        ("hz".into(), w.hz.into()),
        ("turn".into(), num(w.turn)),
        ("twin".into(), maybe(w.twin.as_deref().map(Value::from))),
        ("scale".into(), maybe(w.scale.map(|s| num(s as i32)))),
        ("hdr".into(), maybe(w.hdr.map(Value::Bool))),
    ])
}

fn values(k: &Known) -> Values {
    let list = k.list.iter().map(|d| {
        let light = k.light.get(&d.id).copied().unwrap_or_default();
        let modes = d
            .modes
            .iter()
            .map(|m| {
                Value::Map(vec![
                    ("width".into(), num(m.w)),
                    ("height".into(), num(m.h)),
                    ("rates".into(), Value::List(m.rates.iter().map(|r| Value::Num(*r)).collect())),
                ])
            })
            .collect();
        Value::Map(vec![
            ("id".into(), d.id.as_str().into()),
            ("name".into(), d.name.as_str().into()),
            ("link".into(), d.link.into()),
            ("virtual".into(), d.made_up.into()),
            ("on".into(), d.on.into()),
            ("main".into(), (d.on && d.twin.is_none() && (d.x, d.y) == (0, 0)).into()),
            ("x".into(), num(d.x)),
            ("y".into(), num(d.y)),
            ("width".into(), num(d.w)),
            ("height".into(), num(d.h)),
            ("hz".into(), d.hz.into()),
            ("turn".into(), num(d.turn)),
            ("best_width".into(), num(d.best.0)),
            ("best_height".into(), num(d.best.1)),
            ("modes".into(), Value::List(modes)),
            ("scale".into(), maybe(d.scale.map(|s| num(s as i32)))),
            ("scales".into(), Value::List(d.scales.iter().map(|s| num(*s as i32)).collect())),
            ("advised".into(), num(d.advised as i32)),
            ("hdr".into(), maybe(d.hdr.map(Value::Bool))),
            ("wide".into(), maybe(d.wide.map(Value::Bool))),
            ("picture".into(), if d.picture.is_empty() { Value::Nil } else { format!("wall:{}", d.picture).into() }),
            ("bits".into(), num(d.bits as i32)),
            ("white".into(), maybe(d.white.map(|w| num(w as i32)))),
            ("twin".into(), maybe(d.twin.as_deref().map(Value::from))),
            ("light".into(), maybe(light.0.map(|v| num(v as i32)))),
            ("contrast".into(), maybe(light.1.map(|v| num(v as i32)))),
        ])
    });
    let saved = k.saved.iter().map(|s| Value::List(s.iter().map(value).collect()));
    vec![
        ("list", Value::List(list.collect())),
        ("saved", Value::List(saved.collect())),
        ("trial", maybe(k.trial.map(Value::Num))),
        ("error", if k.error.is_empty() { Value::Nil } else { k.error.as_str().into() }),
    ]
}

fn tell() {
    hub::post(Note::Values("displays".into(), known(|k| values(k))));
}

pub fn start() {
    look_now(false);
}

/// Looks again, beside the main thread. `deep` also asks the monitors themselves for their brightness, which takes a while.
pub fn look(deep: bool) {
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || look_now(deep));
}

fn look_now(deep: bool) {
    // One after the other, so that the latest look is also the last to be told.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if !(pretend() && known(|k| !k.list.is_empty())) {
        let mut list = read();
        known(|k| {
            let old = k.was.clone();
            // While something is on trial it may be gone again in a moment.
            if k.trial.is_none() {
                note(&mut k.was, list.iter().filter(|d| d.on).map(Want::of).collect());
            }
            let right = list.iter().filter(|d| d.on).map(|d| Want::of(d).area().right()).max().unwrap_or(0);
            for d in list.iter_mut().filter(|d| !d.on) {
                match k.was.iter().rev().flatten().find(|w| w.id == d.id) {
                    Some(w) => {
                        (d.x, d.y, d.w, d.h, d.hz, d.turn, d.scale, d.hdr) =
                            (w.x, w.y, w.w, w.h, w.hz, w.turn, w.scale, w.hdr)
                    }
                    None => (d.x, d.y) = (right, 0),
                }
            }
            let walls = crate::helper::walls();
            list.iter_mut()
                .for_each(|d| d.picture = walls.iter().find(|w| w.3 == d.id).map(|w| w.2.clone()).unwrap_or_default());
            k.list = list;
            if k.was != old {
                store(k);
            }
        });
    }
    tell();
    if deep {
        let ask: Vec<(String, String)> =
            known(|k| k.list.iter().filter(|d| d.on && !d.made_up).map(|d| (d.id.clone(), d.view.clone())).collect());
        for (id, view) in ask {
            let light = (dial(&view, BRIGHTNESS, None), dial(&view, CONTRAST, None));
            known(|k| k.light.insert(id, light));
        }
        tell();
    }
}

const BRIGHTNESS: u8 = 0x10;
const CONTRAST: u8 = 0x12;

/// Reads one of a monitor's own settings in percent, or sets it. The question goes over the cable and takes 50 ms.
fn dial(view: &str, what: u8, to: Option<u32>) -> Option<u32> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe {
            let (view, found) = &mut *(out.0 as *mut (&str, Option<HMONITOR>));
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut i as *mut _ as *mut _).as_bool() && words(&i.szDevice) == **view {
                *found = Some(m);
            }
            true.into()
        }
    }
    let mut asked: (&str, Option<HMONITOR>) = (view, None);
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut asked as *mut _ as isize));
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(asked.1?, &mut n).ok()?;
        let mut list = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(asked.1?, &mut list).ok()?;
        let monitor = list.first()?.hPhysicalMonitor;
        let (mut now, mut most) = (0, 0);
        // A monitor may miss a question now and then.
        let known = (0..2)
            .any(|_| GetVCPFeatureAndVCPFeatureReply(monitor, what, None, &mut now, Some(&mut most)) != 0)
            && most > 0;
        if let Some(v) = to.filter(|_| known) {
            now = (v * most + 50) / 100;
            SetVCPFeature(monitor, what, now);
        }
        let _ = DestroyPhysicalMonitors(&list);
        known.then(|| (now * 100 + most / 2) / most)
    }
}

/// `light` or `contrast` of the monitor itself, `white` in nits while HDR is on, or `wide`, whether colours are managed.
pub fn turn_dial(what: &str, id: &str, v: u32) {
    let view = known(|k| {
        match what {
            "light" => k.light.entry(id.into()).or_default().0 = Some(v),
            "contrast" => k.light.entry(id.into()).or_default().1 = Some(v),
            "wide" => k.list.iter_mut().filter(|d| d.id == id).for_each(|d| d.wide = Some(v > 0)),
            _ => k.list.iter_mut().filter(|d| d.id == id).for_each(|d| d.white = Some(v)),
        }
        k.list.iter().find(|d| d.id == id).map(|d| d.view.clone())
    });
    hub::assume("displays", known(|k| values(k)));
    let Some(view) = view.filter(|_| !pretend()) else { return };
    let (what, id) = (what.to_string(), id.to_string());
    crate::hands::give(&format!("{what} {id}"), move || match what.as_str() {
        "light" => drop(dial(&view, BRIGHTNESS, Some(v))),
        "contrast" => drop(dial(&view, CONTRAST, Some(v))),
        "wide" => of_target(&id, |a, t| {
            let new = SetColors { header: header::<SetColors>(17, a, t), on: v };
            unsafe { DisplayConfigSetDeviceInfo(&new.header) };
        }),
        // The question Windows' own slider asks; it is not described either.
        _ => of_target(&id, |a, t| {
            let new = SetWhite { header: header::<SetWhite>(-18, a, t), level: v * 1000 / 80, last: 1 };
            unsafe { DisplayConfigSetDeviceInfo(&new.header) };
        }),
    });
}

fn of_target(own: &str, f: impl Fn(LUID, u32)) {
    let Ok(l) = query(QDC_ONLY_ACTIVE_PATHS) else { return };
    if let Some(p) = l.paths.iter().find(|p| id(&target(p)) == own) {
        f(p.targetInfo.adapterId, p.targetInfo.id);
    }
}

/// Sets all monitors, shown at once as if it were done. With `trial`, it is taken back unless `answer` says to keep it.
pub fn change(mut list: Vec<Want>, trial: bool) {
    tidy(&mut list);
    known(|k| {
        k.error.clear();
        for d in &mut k.list {
            if let Some(w) = list.iter().find(|w| w.id == d.id) {
                (d.on, d.x, d.y, d.w, d.h, d.hz, d.turn, d.twin, d.scale) =
                    (w.on, w.x, w.y, w.w, w.h, w.hz, w.turn, w.twin.clone(), w.scale.or(d.scale));
                d.hdr = d.hdr.and(w.hdr);
            }
        }
        if pretend() && trial {
            k.trial = Some(now() + TRIAL as f64);
        }
    });
    hub::assume("displays", known(|k| values(k)));
    if !pretend() {
        crate::hands::give("displays", move || run(&write(&list), trial));
    }
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as f64
}

fn run(line: &str, trial: bool) {
    let mut open = SESSION.lock().unwrap();
    // One on trial is told of the next change too, and going back undoes both.
    if let Some(s) = open.as_mut() {
        if writeln!(s, "set {line}").and_then(|_| s.flush()).is_ok() {
            return;
        }
    }
    let seconds = if trial { TRIAL } else { 0 };
    let child = crate::helper::me(&["displays", &seconds.to_string(), line])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else { return };
    *open = child.stdin.take().filter(|_| trial);
    let Some(out) = child.stdout.take() else { return };
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            known(|k| match l.split_once(' ').unwrap_or((&l, "")) {
                ("done", _) => k.trial = trial.then(|| now() + TRIAL as f64),
                ("failed", why) => k.error = why.into(),
                _ => k.trial = None,
            });
            look_now(false);
        }
        *SESSION.lock().unwrap() = None;
        known(|k| k.trial = None);
        // With this nothing is on trial any more, and what there is may be written down.
        look_now(true);
        let _ = child.wait();
    });
}

/// Whether what is on trial stays.
pub fn answer(keep: bool) {
    known(|k| k.trial = None);
    hub::assume("displays", known(|k| values(k)));
    if let Some(s) = SESSION.lock().unwrap().as_mut() {
        let _ = writeln!(s, "{}", if keep { "keep" } else { "back" }).and_then(|_| s.flush());
    }
}

/// Remembers how everything is set now, or forgets the `n`th that was remembered.
pub fn save(forget: Option<usize>) {
    known(|k| {
        match forget {
            Some(n) if n < k.saved.len() => drop(k.saved.remove(n)),
            Some(_) => {}
            None => {
                let new: Vec<Want> = k.list.iter().map(Want::of).collect();
                if !k.saved.contains(&new) {
                    k.saved.push(new);
                }
            }
        }
        store(k);
    });
    hub::assume("displays", known(|k| values(k)));
}

fn company(l: &[Want]) -> Vec<&str> {
    let mut v: Vec<&str> = l.iter().map(|w| w.id.as_str()).collect();
    v.sort();
    v
}

fn note(was: &mut Vec<Vec<Want>>, now: Vec<Want>) {
    if now.is_empty() || was.last() == Some(&now) {
        return;
    }
    was.retain(|w| company(w) != company(&now));
    was.push(now);
    if was.len() > 16 {
        was.remove(0);
    }
}

/// How exactly these were when they were last on together, and nobody else was.
pub fn recall(ids: &[String]) -> Option<Vec<Want>> {
    let mut ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    ids.sort();
    known(|k| k.was.iter().find(|w| company(w) == ids).cloned())
}

/// The names and places of those that are on, for writing the one on each.
pub fn names() -> Vec<(Rect, String)> {
    known(|k| {
        k.list.iter().filter(|d| d.on && d.twin.is_none()).map(|d| (Want::of(d).area(), d.name.clone())).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dice(seed: &mut u64, n: i32) -> i32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 33) % n as u64) as i32
    }

    fn whole(list: &[Rect]) {
        for (i, a) in list.iter().enumerate() {
            assert!(
                !list.iter().enumerate().any(|(j, b)| i != j && over(*a, *b)),
                "{a:?} lies over another in {list:?}"
            );
        }
        let mut seen = vec![0];
        while let Some(n) =
            (0..list.len()).find(|n| !seen.contains(n) && seen.iter().any(|s| touch(list[*s], list[*n])))
        {
            seen.push(n);
        }
        assert_eq!(seen.len(), list.len(), "not all together: {list:?}");
    }

    #[test]
    fn wherever_one_is_let_go_all_stay_together() {
        let sizes = [(2560, 1440), (1440, 2560), (3840, 2160), (1920, 1080), (1280, 720), (5120, 1440)];
        let mut seed = 7;
        for _ in 0..40_000 {
            let n = 2 + dice(&mut seed, 4);
            let list: Vec<Rect> = (0..n)
                .map(|_| {
                    let s = sizes[dice(&mut seed, 6) as usize];
                    Rect::new(dice(&mut seed, 12000) - 6000, dice(&mut seed, 8000) - 4000, s.0, s.1)
                })
                .collect();
            let mut list = gather(&list);
            whole(&list);
            let m = dice(&mut seed, n) as usize;
            let mut others = list.clone();
            others.remove(m);
            let r = land(
                &gather(&others),
                Rect { x: dice(&mut seed, 9000) - 4500, y: dice(&mut seed, 9000) - 4500, ..list[m] },
                90,
            );
            others = gather(&others);
            others.push(r);
            whole(&others);
            // One that got another size.
            (list[m].w, list[m].h) = sizes[dice(&mut seed, 6) as usize];
            whole(&gather(&list));
        }
    }

    #[test]
    fn it_lands_where_it_is_held_and_in_line() {
        let desk = [Rect::new(0, 0, 2560, 1440)];
        let at = |x, y| land(&desk, Rect::new(x, y, 2560, 1440), 90);
        assert_eq!(at(2700, 60), Rect::new(2560, 0, 2560, 1440));
        assert_eq!(at(2500, 400), Rect::new(2560, 400, 2560, 1440));
        assert_eq!(at(-2400, -30), Rect::new(-2560, 0, 2560, 1440));
        assert_eq!(at(100, -1300), Rect::new(0, -1440, 2560, 1440).shift(100, 0));
        // Never only at a corner.
        assert_eq!(at(2560, 3000).y, 1440);
        assert_eq!(land(&[], Rect::new(500, 500, 10, 10), 9), Rect::new(0, 0, 10, 10));
    }

    #[test]
    fn the_main_one_is_at_the_corner_and_twins_share_their_place() {
        let w = |id: &str, on, x, twin: Option<&str>| Want {
            id: id.into(),
            on,
            x,
            w: 2560,
            h: 1440,
            hz: 60.0,
            twin: twin.map(String::from),
            ..Default::default()
        };
        let mut l = vec![
            w("a", false, 0, None),
            w("b", true, 2560, None),
            w("c", true, 5120, None),
            w("d", true, 0, Some("c")),
            w("e", true, 0, Some("a")),
        ];
        tidy(&mut l);
        assert_eq!(
            l.iter().map(|w| (w.on, w.x)).collect::<Vec<_>>(),
            [(false, 0), (true, 0), (true, 2560), (true, 2560), (false, 0)]
        );
    }

    #[test]
    fn an_arrangement_survives_being_written_down() {
        let l = vec![
            Want {
                id: "LEN67E1#5&2953e3a6&0&UID4357".into(),
                on: true,
                x: -2560,
                y: 12,
                w: 2560,
                h: 1440,
                hz: 239.97,
                turn: 1,
                twin: None,
                scale: Some(125),
                hdr: Some(true),
            },
            Want { id: "AUS27EF#1".into(), on: false, hz: 60.0, twin: Some("x".into()), ..Default::default() },
        ];
        assert_eq!(parse(&write(&l)), Some(l));
        assert_eq!(parse("rubbish"), None);
    }

    #[test]
    fn every_company_has_its_own_places() {
        let w = |id: &str, x| Want { id: id.into(), on: true, x, ..Default::default() };
        let mut was = Vec::new();
        note(&mut was, vec![w("a", -9), w("b", 0)]);
        note(&mut was, vec![w("a", 0)]);
        note(&mut was, vec![w("a", 0)]);
        note(&mut was, vec![w("b", 0), w("a", 9)]);
        assert_eq!(was, [vec![w("a", 0)], vec![w("b", 0), w("a", 9)]]);
    }

    #[test]
    fn this_pc_answers() {
        let l = read();
        assert!(
            l.iter().any(|d| d.on && (d.x, d.y) == (0, 0) && d.modes.iter().any(|m| (m.w, m.h) == (d.w, d.h))),
            "{l:#?}"
        );
    }

    /// Nothing is changed here: Windows is only asked whether it could.
    #[test]
    fn windows_takes_what_is_planned() {
        let all = read();
        let now: Vec<Want> = all.iter().map(Want::of).collect();
        let could = |f: &dyn Fn(&mut Vec<Want>)| {
            let mut l = now.clone();
            f(&mut l);
            tidy(&mut l);
            plan(&mut l).and_then(|p| ask(&p, SDC_VALIDATE)).map_err(|e| format!("{e}: {}", write(&l)))
        };
        could(&|_| {}).unwrap();
        for (i, d) in all.iter().enumerate() {
            could(&|l| l.iter_mut().enumerate().for_each(|(n, w)| w.on = n == i)).unwrap();
            could(&|l| l[i].on = true).unwrap();
            // The screen of a virtual machine hangs on no cable, and cannot be turned.
            if !d.link.is_empty() {
                could(&|l| (l[i].on, l[i].turn) = (true, 1)).unwrap();
            }
            could(&|l| (l[i].on, l[i].x, l[i].y) = (true, 100_000, 300)).unwrap();
            for m in &d.modes {
                could(&|l| (l[i].w, l[i].h, l[i].hz) = (m.w, m.h, *m.rates.last().unwrap())).unwrap();
            }
        }
        assert!(could(&|l| l.iter_mut().for_each(|w| w.on = false)).is_err());
    }
}
