//! What Windows knows about a running shell: memory, processor time, wake-ups and GPU use.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};
use windows::core::{HSTRING, PCWSTR, PWSTR};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, buffer: *mut c_void, length: u32, needed: *mut u32) -> i32;
}

pub struct Shell {
    process: HANDLE,
    job: HANDLE,
    pub pid: u32,
    pub created_ms: f64,
}

#[derive(Default)]
pub struct Memory {
    pub private: f64,
    pub working_set: f64,
    pub private_ws: f64,
    pub peak_private: f64,
}

pub struct Usage {
    pub at: Instant,
    pub cpu_ms: f64,
    pub switches: u64,
    pub children: u32,
    pub children_cpu_ms: f64,
    pub system_busy: u64,
    pub system_total: u64,
}

fn filetime(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Processor cycles per millisecond of processor time.
fn cycles_per_ms() -> f64 {
    static RATE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *RATE.get_or_init(|| unsafe {
        let mut a = 0;
        let mut b = 0;
        let start = Instant::now();
        QueryThreadCycleTime(GetCurrentThread(), &mut a).unwrap();
        while start.elapsed() < Duration::from_millis(200) {
            std::hint::spin_loop();
        }
        QueryThreadCycleTime(GetCurrentThread(), &mut b).unwrap();
        (b - a) as f64 / (start.elapsed().as_secs_f64() * 1000.0)
    })
}

impl Shell {
    /// With `apart`, the shell runs on a hidden desktop of its own: it cannot show anything to the
    /// user, and it finds no taskbar to change.
    pub fn launch(exe: &Path, args: &[String], apart: bool) -> windows::core::Result<Shell> {
        cycles_per_ms();
        let mut line = format!("\"{}\"", exe.display());
        for a in args {
            line.push_str(&format!(" \"{a}\""));
        }
        let mut wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
        unsafe {
            let job = CreateJobObjectW(None, None)?;
            let mut desktop: Vec<u16> = "TileshellBench\0".encode_utf16().collect();
            let mut si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
            if apart {
                // Kept open for as long as the benchmark runs.
                CreateDesktopW(PCWSTR(desktop.as_ptr()), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)?;
                si.lpDesktop = PWSTR(desktop.as_mut_ptr());
            }
            let mut pi = PROCESS_INFORMATION::default();
            CreateProcessW(
                None,
                Some(PWSTR(wide.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                None,
                None,
                &si,
                &mut pi,
            )?;
            AssignProcessToJobObject(job, pi.hProcess)?;
            // The clock starts when the first instruction may run, not when the process was prepared.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
            ResumeThread(pi.hThread);
            let _ = CloseHandle(pi.hThread);
            Ok(Shell { process: pi.hProcess, job, pid: pi.dwProcessId, created_ms: now.as_secs_f64() * 1000.0 })
        }
    }

    pub fn pids(&self) -> Vec<u32> {
        let mut parents = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![self.pid] };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snap, &mut e).is_ok();
            while more {
                parents.insert(e.th32ProcessID, e.th32ParentProcessID);
                more = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        let mut found = vec![self.pid];
        let mut i = 0;
        while i < found.len() {
            found.extend(
                parents
                    .iter()
                    .filter(|(p, up)| **up == found[i] && !found.contains(p))
                    .map(|(p, _)| *p)
                    .collect::<Vec<_>>(),
            );
            i += 1;
        }
        found
    }

    pub fn memory(&self) -> Memory {
        let mb = |b: usize| b as f64 / 1048576.0;
        let mut m = Memory::default();
        for pid in self.pids() {
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
                let mut c = PROCESS_MEMORY_COUNTERS_EX2 {
                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
                    ..Default::default()
                };
                if K32GetProcessMemoryInfo(h, &mut c as *mut _ as *mut _, c.cb).as_bool() {
                    m.private += mb(c.PrivateUsage);
                    m.working_set += mb(c.WorkingSetSize);
                    m.private_ws += mb(c.PrivateWorkingSetSize);
                    m.peak_private += mb(c.PeakPagefileUsage);
                }
                let _ = CloseHandle(h);
            }
        }
        m
    }

    /// Processor time of the whole tree, living and gone, in milliseconds.
    pub fn tree_cpu_ms(&self) -> f64 {
        let mut living = 0.0;
        for pid in self.pids() {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut cycles = 0;
                    let _ = QueryProcessCycleTime(h, &mut cycles);
                    living += cycles as f64 / cycles_per_ms();
                    let _ = CloseHandle(h);
                }
            }
        }
        living
    }

    /// Context switches of every thread the shell owns.
    fn switches(&self) -> u64 {
        let mut buf = vec![0u8; 4 << 20];
        let mut needed = 0;
        while unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr().cast(), buf.len() as u32, &mut needed) } < 0 {
            buf.resize(needed as usize + (1 << 20), 0);
        }
        let u32_at = |o: usize| u32::from_le_bytes(buf[o..o + 4].try_into().unwrap());
        let mut at = 0;
        loop {
            // SYSTEM_PROCESS_INFORMATION: threads at 4, id at 80; SYSTEM_THREAD_INFORMATION from 256, 80 bytes each.
            if u32_at(at + 80) == self.pid {
                return (0..u32_at(at + 4) as usize).map(|i| u32_at(at + 256 + i * 80 + 64) as u64).sum();
            }
            let next = u32_at(at) as usize;
            if next == 0 {
                return 0;
            }
            at += next;
        }
    }

    pub fn usage(&self) -> Usage {
        unsafe {
            let mut cycles = 0;
            QueryProcessCycleTime(self.process, &mut cycles).unwrap();
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            QueryInformationJobObject(
                Some(self.job),
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut _,
                size_of_val(&info) as u32,
                None,
            )
            .unwrap();
            let (mut c, mut e, mut k, mut u) = Default::default();
            GetProcessTimes(self.process, &mut c, &mut e, &mut k, &mut u).unwrap();
            let own = filetime(k) + filetime(u);
            let (mut idle, mut kernel, mut user) = Default::default();
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).unwrap();
            let total = filetime(kernel) + filetime(user);
            Usage {
                at: Instant::now(),
                cpu_ms: cycles as f64 / cycles_per_ms(),
                switches: self.switches(),
                children: info.TotalProcesses - 1,
                children_cpu_ms: ((info.TotalUserTime + info.TotalKernelTime) as f64 - own as f64) / 1e4,
                system_busy: total - filetime(idle),
                system_total: total,
            }
        }
    }

    pub fn kill(&self) {
        let _ = unsafe { TerminateJobObject(self.job, 1) };
    }

    pub fn wait_or_kill(&self) {
        if unsafe { WaitForSingleObject(self.process, 5000) } != WAIT_OBJECT_0 {
            eprintln!("  had to be killed");
            self.kill();
        }
    }
}

pub struct Gpu {
    query: PDH_HQUERY,
    busy: Vec<PDH_HCOUNTER>,
    memory: Vec<PDH_HCOUNTER>,
}

pub struct GpuUse {
    pub busy: f64,
    pub memory: f64,
}

impl Gpu {
    /// Watches every GPU engine and memory segment the processes use.
    pub fn start(pids: &[u32]) -> Gpu {
        unsafe {
            let mut query = PDH_HQUERY::default();
            PdhOpenQueryW(None, 0, &mut query);
            let expand = |path: String| -> Vec<PDH_HCOUNTER> {
                let mut len = 1 << 20;
                let mut buf = vec![0u16; len as usize];
                if PdhExpandWildCardPathW(None, &HSTRING::from(path), Some(PWSTR(buf.as_mut_ptr())), &mut len, 0) != 0 {
                    return Vec::new();
                }
                buf[..len as usize]
                    .split(|c| *c == 0)
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| {
                        let mut c = PDH_HCOUNTER::default();
                        (PdhAddEnglishCounterW(query, &HSTRING::from_wide(s), 0, &mut c) == 0).then_some(c)
                    })
                    .collect()
            };
            let each = |f: &dyn Fn(u32) -> String| pids.iter().flat_map(|p| expand(f(*p))).collect::<Vec<_>>();
            let busy = each(&|p| format!("\\GPU Engine(pid_{p}_*)\\Utilization Percentage"));
            let mut memory = each(&|p| format!("\\GPU Process Memory(pid_{p}_*)\\Dedicated Usage"));
            memory.extend(each(&|p| format!("\\GPU Process Memory(pid_{p}_*)\\Shared Usage")));
            PdhCollectQueryData(query);
            Gpu { query, busy, memory }
        }
    }

    pub fn finish(self) -> GpuUse {
        unsafe {
            PdhCollectQueryData(self.query);
            let sum = |list: &[PDH_HCOUNTER]| {
                list.iter()
                    .map(|c| {
                        let mut v = PDH_FMT_COUNTERVALUE::default();
                        if PdhGetFormattedCounterValue(*c, PDH_FMT_DOUBLE, None, &mut v) == 0 {
                            v.Anonymous.doubleValue
                        } else {
                            0.0
                        }
                    })
                    .sum::<f64>()
            };
            let out = GpuUse { busy: sum(&self.busy), memory: sum(&self.memory) / 1048576.0 };
            PdhCloseQuery(self.query);
            out
        }
    }
}

pub fn refresh_rate() -> f64 {
    unsafe {
        let _ = DwmFlush();
        let start = Instant::now();
        for _ in 0..120 {
            let _ = DwmFlush();
        }
        120.0 / start.elapsed().as_secs_f64()
    }
}

/// Position and size of every monitor.
pub fn displays() -> Vec<(i32, i32, i32, i32)> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> windows::core::BOOL {
        unsafe {
            let r = *r;
            (*(out.0 as *mut Vec<(i32, i32, i32, i32)>)).push((r.left, r.top, r.right, r.bottom));
            true.into()
        }
    }
    let mut out = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut _ as isize)) };
    out
}
