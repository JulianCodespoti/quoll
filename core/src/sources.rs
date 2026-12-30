//! Every kind of live data a widget can read. To add one, add a line to `make`.

use crate::hub::{Feed, Note, Value, Values, post};
use crate::{agents, audio, headset, json, media, shots, wifi};
use mlua::Table;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetSystemTimes, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

pub fn make(kind: &str, args: Option<Table>) -> Result<(String, Feed), String> {
    let text = |k: &str| args.as_ref().and_then(|t| t.get::<Option<String>>(k).ok().flatten());
    let need = |k: &str| text(k).ok_or(format!("source.{kind} needs {k} = \"...\""));
    let every = |default: f64, least: f64| {
        let s = args.as_ref().and_then(|t| t.get::<Option<f64>>("every").ok().flatten()).unwrap_or(default);
        Duration::from_secs_f64(s.max(least))
    };
    let poll = |f: Box<dyn FnMut() -> (Values, Duration)>| Feed::Poll(f);
    let work = |every: Duration, job: Arc<dyn Fn() -> Values + Send + Sync>| Feed::Work { every, job, busy: false };
    Ok(match kind {
        "clock" => {
            let seconds = args.as_ref().is_some_and(|t| t.get::<bool>("seconds").unwrap_or(false));
            (format!("clock {seconds}"), poll(Box::new(move || clock(seconds))))
        }
        "cpu" => {
            let (gap, mut last) = (every(2.0, 1.0), (0, 0));
            ("cpu".into(), poll(Box::new(move || (cpu(&mut last), gap))))
        }
        "gpu" => {
            let (gap, mut last) = (every(2.0, 1.0), None);
            ("gpu".into(), poll(Box::new(move || (gpu(&mut last), gap))))
        }
        "memory" => {
            let gap = every(4.0, 1.0);
            ("memory".into(), poll(Box::new(move || (memory(), gap))))
        }
        "battery" => ("battery".into(), poll(Box::new(|| (battery(), Duration::from_secs(20))))),
        "uptime" => (
            "uptime".into(),
            poll(Box::new(|| {
                (vec![("seconds", ((unsafe { GetTickCount64() } / 1000) as f64).into())], Duration::from_secs(60))
            })),
        ),
        "graphics" => {
            let gap = every(5.0, 2.0);
            ("graphics".into(), poll(Box::new(move || (temperature(), gap))))
        }
        "disk" => {
            let drive = text("drive").unwrap_or("C:".into());
            (format!("disk {drive}"), poll(Box::new(move || (disk(&drive), Duration::from_secs(60)))))
        }
        "process" => {
            let (name, gap, mut held) = (need("name")?, every(10.0, 2.0), None);
            (format!("process {name}"), poll(Box::new(move || (process(&name, &mut held), gap))))
        }
        "ping" => {
            let host = need("host")?;
            (format!("ping {host}"), work(every(60.0, 5.0), Arc::new(move || ping(&host))))
        }
        "command" => {
            let line = need("line")?;
            (format!("command {line}"), work(every(60.0, 2.0), Arc::new(move || command(&line))))
        }
        "http" => {
            let url = need("url")?;
            (format!("http {url}"), work(every(600.0, 10.0), Arc::new(move || http(&url))))
        }
        "file" => {
            let path = need("path")?;
            (
                format!("file {path}"),
                work(
                    every(2.0, 1.0),
                    Arc::new(move || {
                        let text = std::fs::read_to_string(&path).ok();
                        // One that its program keeps for itself is there all the same.
                        vec![
                            ("exists", std::path::Path::new(&path).exists().into()),
                            ("json", text.as_deref().and_then(json::parse).unwrap_or(Value::Nil)),
                            ("text", text.map_or(Value::Nil, Value::Text)),
                        ]
                    }),
                ),
            )
        }
        "network" => {
            let gap = args.as_ref().and_then(|t| t.get::<Option<f64>>("every").ok().flatten());
            match gap {
                None => ("network".into(), Feed::Event { start: network_events, started: false }),
                Some(_) => {
                    let (gap, mut last) = (every(2.0, 1.0), None);
                    ("network rates".into(), poll(Box::new(move || (network(Some(&mut last)), gap))))
                }
            }
        }
        "audio" => ("audio".into(), Feed::Event { start: audio::start, started: false }),
        "media" => ("media".into(), Feed::Event { start: media::start, started: false }),
        "bluetooth" => ("bluetooth".into(), Feed::Event { start: media::start_bluetooth, started: false }),
        "wifi" => ("wifi".into(), Feed::Event { start: wifi::start, started: false }),
        "agents" => ("agents".into(), Feed::Event { start: agents::start, started: false }),
        "screenshots" => ("screenshots".into(), Feed::Event { start: shots::start, started: false }),
        "notices" => ("notices".into(), Feed::Event { start: crate::notices::start, started: false }),
        "displays" => ("displays".into(), Feed::Event { start: crate::displays::start, started: false }),
        "headset" => {
            // An open panel asks more often than the bar, and at once.
            let gap = every(120.0, 5.0);
            (format!("headset {}", gap.as_secs()), work(gap, Arc::new(headset::read)))
        }
        // Read only while a panel shows them.
        "mixer" => ("mixer".into(), work(every(2.0, 1.0), Arc::new(audio::mixer))),
        "bluetooth_devices" => ("bluetooth_devices".into(), work(every(5.0, 2.0), Arc::new(media::bluetooth_devices))),
        "timers" => ("timers".into(), Feed::Event { start: || {}, started: false }),
        // The shell itself fills these in.
        "workspaces" | "tray" | "game" => (kind.into(), Feed::Event { start: || {}, started: false }),
        _ => return Err(format!("unknown source \"{kind}\"")),
    })
}

fn clock(seconds: bool) -> (Values, Duration) {
    let t = unsafe { GetLocalTime() };
    let days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut v: Values = vec![
        ("hour", (t.wHour as f64).into()),
        ("minute", (t.wMinute as f64).into()),
        ("day", (t.wDay as f64).into()),
        ("month", (t.wMonth as f64).into()),
        ("year", (t.wYear as f64).into()),
        ("weekday", (t.wDayOfWeek as f64).into()),
        ("day_name", days[t.wDayOfWeek as usize].into()),
        ("month_name", months[t.wMonth as usize - 1].into()),
        ("time", format!("{:02}:{:02}", t.wHour, t.wMinute).into()),
    ];
    v.push(("unix", (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as f64).into()));
    let past = t.wMilliseconds as u64;
    if seconds {
        v.push(("second", (t.wSecond as f64).into()));
        return (v, Duration::from_millis(1002 - past));
    }
    (v, Duration::from_millis(60_002 - t.wSecond as u64 * 1000 - past))
}

fn filetime(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

fn cpu(last: &mut (u64, u64)) -> Values {
    let (mut idle, mut kernel, mut user) = Default::default();
    if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
        return vec![];
    }
    let now = (filetime(idle), filetime(kernel) + filetime(user));
    let (i, t) = (now.0 - last.0, now.1 - last.1);
    let first = last.1 == 0;
    *last = now;
    if first || t == 0 {
        return vec![("percent", 0.0.into())];
    }
    vec![("percent", (100.0 * (t - i) as f64 / t as f64).round().into())]
}

fn memory() -> Values {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() {
        return vec![];
    }
    let gb = |b: u64| (b as f64 / 1073741824.0 * 10.0).round() / 10.0;
    vec![
        ("percent", (m.dwMemoryLoad as f64).into()),
        ("used_gb", gb(m.ullTotalPhys - m.ullAvailPhys).into()),
        ("total_gb", gb(m.ullTotalPhys).into()),
    ]
}

/// One engine of the graphics card and its busy time at the last look.
struct Engine {
    node: u32,
    busy: i64,
    at: Instant,
    load: f64,
}

struct GpuState {
    card: LUID,
    engines: Vec<Engine>,
    turn: usize,
}

/// Graphics load as the graphics kernel counts it. A question about one engine takes 0.2 ms and a card
/// has over a dozen, so the main engine is read every time and one of the others in turn; an engine
/// found busy is then followed until it rests.
fn gpu(state: &mut Option<GpuState>) -> Values {
    fn ask(card: LUID, kind: D3DKMT_QUERYSTATISTICS_TYPE, node: u32) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
        unsafe {
            let mut q = D3DKMT_QUERYSTATISTICS { Type: kind, AdapterLuid: card, ..std::mem::zeroed() };
            q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: node };
            (D3DKMTQueryStatistics(&q) == STATUS_SUCCESS).then(|| std::ptr::read_volatile(&q).QueryResult)
        }
    }
    let busy = |card: LUID, node: u32| {
        ask(card, D3DKMT_QUERYSTATISTICS_NODE, node).map(|r| unsafe { r.NodeInformation.GlobalInformation.RunningTime })
    };
    let Some(s) = state else {
        let mut list = [D3DKMT_ADAPTERINFO::default(); 16];
        let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: list.as_mut_ptr() };
        let _ = unsafe { D3DKMTEnumAdapters2(&mut e) };
        let mut best: Option<(LUID, i64)> = None;
        for a in &list[..(e.NumAdapters as usize).min(16)] {
            // The card that has worked the most is the one doing the work.
            if let Some(t) = busy(a.AdapterLuid, 0).filter(|t| best.is_none_or(|b| *t > b.1)) {
                best = Some((a.AdapterLuid, t));
            }
            let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter }) };
        }
        let Some((card, first)) = best else { return vec![] };
        let count =
            ask(card, D3DKMT_QUERYSTATISTICS_ADAPTER, 0).map_or(1, |r| unsafe { r.AdapterInformation.NodeCount });
        let at = Instant::now();
        let mut engines = vec![Engine { node: 0, busy: first, at, load: 0.0 }];
        engines.extend((1..count.min(64)).map(|node| Engine { node, busy: -1, at, load: 0.0 }));
        *state = Some(GpuState { card, engines, turn: 0 });
        return vec![("percent", 0.0.into())];
    };
    if s.engines.len() > 1 {
        s.turn = s.turn % (s.engines.len() - 1) + 1;
    }
    let (card, turn) = (s.card, s.turn);
    for (i, e) in s.engines.iter_mut().enumerate() {
        if i == 0 || i == turn || e.load > 0.02 {
            let Some(now) = busy(card, e.node) else { continue };
            e.load = if e.busy < 0 { 0.0 } else { (now - e.busy) as f64 * 100.0 / e.at.elapsed().as_nanos() as f64 };
            (e.busy, e.at) = (now, Instant::now());
        }
    }
    let most = s.engines.iter().map(|e| e.load).fold(0.0, f64::max);
    vec![("percent", (most * 100.0).clamp(0.0, 100.0).round().into())]
}

/// How warm the graphics card is, as Task Manager reads it.
fn temperature() -> Values {
    unsafe {
        let mut list = [D3DKMT_ADAPTERINFO::default(); 16];
        let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: list.as_mut_ptr() };
        let _ = D3DKMTEnumAdapters2(&mut e);
        let mut warmest = 0;
        for a in &list[..(e.NumAdapters as usize).min(16)] {
            let mut p = D3DKMT_ADAPTER_PERFDATA::default();
            let mut q = D3DKMT_QUERYADAPTERINFO {
                hAdapter: a.hAdapter,
                Type: KMTQAITYPE_ADAPTERPERFDATA,
                pPrivateDriverData: &mut p as *mut _ as *mut _,
                PrivateDriverDataSize: size_of_val(&p) as u32,
            };
            if D3DKMTQueryAdapterInfo(&mut q) == STATUS_SUCCESS {
                warmest = warmest.max(p.Temperature);
            }
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        }
        // It counts in tenths of a degree.
        vec![("temperature", if warmest > 0 { (warmest as f64 / 10.0).round().into() } else { Value::Nil })]
    }
}

fn battery() -> Values {
    let mut s = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut s) };
    let present = s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100;
    vec![
        ("present", present.into()),
        ("percent", if present { (s.BatteryLifePercent as f64).into() } else { Value::Nil }),
        ("charging", (s.ACLineStatus == 1).into()),
    ]
}

fn disk(drive: &str) -> Values {
    let (mut free, mut total) = (0, 0);
    let root = HSTRING::from(format!("{}\\", drive.trim_end_matches('\\')));
    if unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.is_err() || total == 0 {
        return vec![];
    }
    let gb = |b: u64| (b as f64 / 1073741824.0).round();
    vec![
        ("free_gb", gb(free).into()),
        ("total_gb", gb(total).into()),
        ("used_gb", gb(total - free).into()),
        ("percent", (100.0 * (total - free) as f64 / total as f64).round().into()),
    ]
}

/// The processes that these started from their own program, such as a worker, which would outlive them.
pub fn kin(pids: &[u32]) -> Vec<u32> {
    let mut all = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                all.push((e.th32ProcessID, e.th32ParentProcessID, e.szExeFile[..len].to_vec()));
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }
    let of = |pid: u32| all.iter().find(|p| p.0 == pid);
    let own =
        |p: &&(u32, u32, Vec<u16>)| pids.contains(&p.1) && !pids.contains(&p.0) && of(p.1).is_some_and(|q| q.2 == p.2);
    all.iter().filter(own).map(|p| p.0).collect()
}

/// Whether a program runs. Listing every process takes milliseconds, so once found it is watched
/// through its handle, which takes microseconds.
fn process(name: &str, held: &mut Option<HANDLE>) -> Values {
    if let Some(h) = held {
        if unsafe { WaitForSingleObject(*h, 0) } == WAIT_TIMEOUT {
            return vec![("running", true.into())];
        }
        let _ = unsafe { CloseHandle(*h) };
        *held = None;
    }
    let mut found = false;
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                if char::decode_utf16(e.szExeFile[..len].iter().copied())
                    .map(|c| c.unwrap_or('?'))
                    .flat_map(char::to_lowercase)
                    .eq(name.chars().flat_map(char::to_lowercase))
                {
                    found = true;
                    *held = OpenProcess(PROCESS_SYNCHRONIZE, false, e.th32ProcessID).ok();
                    if held.is_some() {
                        break;
                    }
                }
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }
    vec![("running", found.into())]
}

fn ping(host: &str) -> Values {
    use std::net::{SocketAddr, ToSocketAddrs};
    let address = (host, 0)
        .to_socket_addrs()
        .ok()
        .and_then(|mut l| l.find_map(|a| if let SocketAddr::V4(a) = a { Some(*a.ip()) } else { None }));
    let mut time = None;
    if let Some(ip) = address {
        unsafe {
            if let Ok(h) = IcmpCreateFile() {
                let mut reply = [0u8; 128];
                let n = IcmpSendEcho(
                    h,
                    u32::from_ne_bytes(ip.octets()),
                    [0u8; 8].as_ptr().cast(),
                    8,
                    None,
                    reply.as_mut_ptr().cast(),
                    128,
                    1500,
                );
                let r = std::ptr::read_unaligned(reply.as_ptr() as *const ICMP_ECHO_REPLY);
                if n > 0 && r.Status == 0 {
                    time = Some(r.RoundTripTime as f64);
                }
                let _ = IcmpCloseHandle(h);
            }
        }
    }
    vec![("up", time.is_some().into()), ("ms", time.map_or(Value::Nil, Value::Num))]
}

/// Whether a program of this path runs, by its file name.
pub fn runs(program: &str) -> bool {
    let name = program.rsplit('\\').next().unwrap_or_default();
    matches!(process(name, &mut None).first(), Some((_, Value::Bool(true))))
}

/// Runs a program to its end, or to that of the time it is given. Returns what it wrote and its code.
pub fn output(mut c: Command, limit: Duration) -> std::io::Result<(String, i32)> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut out = child.stdout.take().unwrap();
    let read = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = std::io::Read::read_to_end(&mut out, &mut b);
        b
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > limit {
            child.kill()?;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    Ok((String::from_utf8_lossy(&read.join().unwrap_or_default()).trim_end().to_string(), status.code().unwrap_or(-1)))
}

fn command(line: &str) -> Values {
    let mut c = Command::new("cmd");
    c.raw_arg(format!("/d /s /c \"{line}\"")).creation_flags(CREATE_NO_WINDOW.0);
    match output(c, Duration::from_secs(15)) {
        Ok((out, code)) => vec![
            ("ok", (code == 0).into()),
            ("code", (code as f64).into()),
            ("json", json::parse(&out).unwrap_or(Value::Nil)),
            ("output", out.into()),
        ],
        Err(e) => vec![("ok", false.into()), ("output", e.to_string().into())],
    }
}

pub fn http(url: &str) -> Values {
    struct Handle(*mut std::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    let get = || -> windows::core::Result<(u32, Vec<u8>)> {
        unsafe {
            let wide = HSTRING::from(url);
            let (mut host, mut path) = ([0u16; 256], [0u16; 2048]);
            let mut parts = URL_COMPONENTS {
                dwStructSize: size_of::<URL_COMPONENTS>() as u32,
                lpszHostName: PWSTR(host.as_mut_ptr()),
                dwHostNameLength: 256,
                lpszUrlPath: PWSTR(path.as_mut_ptr()),
                dwUrlPathLength: 2048,
                ..Default::default()
            };
            WinHttpCrackUrl(&wide, 0, &mut parts)?;
            let check = |h: *mut std::ffi::c_void| {
                if h.is_null() { Err(windows::core::Error::from_thread()) } else { Ok(Handle(h)) }
            };
            let session = check(WinHttpOpen(
                w!("Tileshell/1.0"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 8000, 8000, 8000, 15000)?;
            let link = check(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parts.nPort, 0))?;
            let flags = if parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let r = check(WinHttpOpenRequest(
                link.0,
                w!("GET"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            ))?;
            WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
            let (mut status, mut len) = (0u32, 4u32);
            WinHttpQueryHeaders(
                r.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut len,
                std::ptr::null_mut(),
            )?;
            let mut body = Vec::new();
            let mut chunk = [0u8; 16384];
            loop {
                let mut n = 0;
                WinHttpReadData(r.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut n)?;
                if n == 0 || body.len() > 4 << 20 {
                    return Ok((status, body));
                }
                body.extend_from_slice(&chunk[..n as usize]);
            }
        }
    };
    match get() {
        Ok((status, body)) => {
            let body = String::from_utf8_lossy(&body).into_owned();
            vec![
                ("ok", (200..300).contains(&status).into()),
                ("status", (status as f64).into()),
                ("json", json::parse(&body).unwrap_or(Value::Nil)),
                ("body", body.into()),
            ]
        }
        // Old values stay: a widget keeps its last answer while the network is away.
        Err(_) => vec![("ok", false.into())],
    }
}

type Rates = Option<(u64, u64, Instant)>;

/// The hardware adapter that carries traffic; VPN tunnels ride on top of it and are skipped.
fn network(rates: Option<&mut Rates>) -> Values {
    let (mut kind, mut name, mut bytes) = ("none", String::new(), (0, 0));
    let (mut tailscale, mut warp) = (false, false);
    unsafe {
        let mut size = 32 << 10;
        let mut buf: Vec<u64> = vec![0; size as usize / 8];
        let flags =
            GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut status =
            GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut size);
        if status == ERROR_BUFFER_OVERFLOW.0 {
            buf = vec![0; size as usize / 8 + 1];
            status = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut size);
        }
        let mut at = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        let mut best = u32::MAX;
        while status == 0 && !at.is_null() {
            let a = &*at;
            let found = match a.IfType {
                6 => "ethernet",
                71 => "wifi",
                _ => "",
            };
            // Tunnels are on while they have an address.
            if a.OperStatus.0 == 1 && !a.FirstUnicastAddress.is_null() {
                let about = format!(
                    "{} {}",
                    a.FriendlyName.to_string().unwrap_or_default(),
                    a.Description.to_string().unwrap_or_default()
                )
                .to_lowercase();
                tailscale |= about.contains("tailscale");
                warp |= about.contains("warp");
            }
            if a.OperStatus.0 == 1 && !found.is_empty() && !a.FirstGatewayAddress.is_null() && a.Ipv4Metric < best {
                best = a.Ipv4Metric;
                kind = found;
                name = a.FriendlyName.to_string().unwrap_or_default();
                if rates.is_some() {
                    let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
                    if GetIfEntry2(&mut row).is_ok() {
                        bytes = (row.InOctets, row.OutOctets);
                    }
                }
            }
            at = a.Next;
        }
    }
    let mut v: Values = vec![
        ("kind", kind.into()),
        ("name", name.into()),
        ("online", (kind != "none").into()),
        ("tailscale", tailscale.into()),
        ("warp", warp.into()),
    ];
    if let Some(last) = rates {
        let now = Instant::now();
        if let Some((down, up, at)) = last {
            let secs = (now - *at).as_secs_f64();
            v.push(("down", (bytes.0.saturating_sub(*down) as f64 / secs).round().into()));
            v.push(("up", (bytes.1.saturating_sub(*up) as f64 / secs).round().into()));
        }
        *last = Some((bytes.0, bytes.1, now));
    }
    v
}

fn network_events() {
    unsafe extern "system" fn changed(
        _: *const std::ffi::c_void,
        _: *const MIB_IPINTERFACE_ROW,
        _: MIB_NOTIFICATION_TYPE,
    ) {
        post(Note::Values("network".into(), network(None)));
    }
    let mut h = HANDLE::default();
    let _ = unsafe { NotifyIpInterfaceChange(AF_INET, Some(changed), None, 1, &mut h) };
}
