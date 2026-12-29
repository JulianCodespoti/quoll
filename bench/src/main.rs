//! Runs a shell through one scripted scenario and records what it costs.
//!
//!   bench run [--runs N] [--idle SECONDS] [--check]      measure, write bench/results/run.json
//!   bench check                                         fail when a budget is exceeded
//!   bench windowless <in> <out>                         copy a program so that it opens no console
//!   bench windows [--rounds N] [--screen NAME]          how windows move on the desktop in use, while nobody is there
//!   bench soak [--actions N] [--seed N]                 random actions there; every window and the keyboard where they belong
//!   bench live [--runs N] [--idle SECONDS]              memory and idle work of the whole shell
//!
//! The shell runs in windows outside the visible desktop and reports `BENCH <metric> <value>` lines.

mod game;
mod moves;
mod probe;
mod soak;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

type Samples = BTreeMap<String, Vec<f64>>;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Stat {
    n: usize,
    /// The low end, for metrics where more is better.
    #[serde(default)]
    p05: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

#[derive(Serialize, Deserialize)]
struct Report {
    target: String,
    runs: usize,
    idle_seconds: u64,
    refresh_hz: f64,
    metrics: BTreeMap<String, Stat>,
}

fn stat(values: &[f64]) -> Stat {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    let round = |x: f64| (x * 1000.0).round() / 1000.0 + 0.0;
    Stat { n: v.len(), p05: round(at(0.05)), p50: round(at(0.5)), p95: round(at(0.95)), max: round(at(1.0)) }
}

/// The scenario in windows outside the visible desktop. `bench live`, `windows` and `game` keep files of their own.
const RUN: &str = "run";

struct Target {
    exe: PathBuf,
    args: Vec<String>,
    log: PathBuf,
}

fn target(root: &Path) -> Target {
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let log = root.join(".runtime/bench.log");
    let _ = std::fs::create_dir_all(root.join(".runtime"));
    let args = vec!["bench".into(), "--config".into(), text(&root.join("shell")), "--log".into(), text(&log)];
    Target { exe: root.join("tileshellw.exe"), args, log }
}

/// `BENCH metric values...` lines, from plain text or from a JSON log's `msg`.
fn lines(log: &Path) -> Vec<(String, Vec<f64>)> {
    let text = std::fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let body = l.split_once("BENCH ")?.1;
            let body = body.split('"').next().unwrap_or(body);
            let mut parts = body.split_whitespace();
            let name = parts.next()?.to_string();
            Some((name, parts.filter_map(|p| p.parse().ok()).collect()))
        })
        .collect()
}

fn wait_for(log: &Path, metric: &str, limit: Duration) -> Option<f64> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some((_, v)) = lines(log).into_iter().find(|(n, _)| n == metric) {
            return v.first().copied();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

fn invoke(exe: &Path, args: &[&str]) {
    let out = Command::new(exe).args(args).output();
    if !matches!(&out, Ok(o) if o.status.success()) {
        eprintln!("  command failed: {args:?} {out:?}");
    }
}

/// Frames delivered during each 160 ms height animation, against the display's refresh rate.
fn pacing(samples: &mut Samples, starts: &[f64], frames: &[f64], hz: f64) {
    const LENGTH: f64 = 160.0;
    let period = 1000.0 / hz;
    let ms: Vec<f64> = frames.iter().map(|f| f / 1e6).collect();
    for start in starts.iter().map(|s| s / 1e6) {
        let inside: Vec<f64> = ms.iter().copied().filter(|t| *t >= start && *t <= start + LENGTH).collect();
        if inside.len() < 2 {
            samples.entry("frames_delivered_pct".into()).or_default().push(0.0);
            continue;
        }
        let gaps: Vec<f64> = inside.windows(2).map(|w| w[1] - w[0]).collect();
        // Two frames inside one refresh reach the eye as one. Refreshes are not aligned to anything known
        // here, so such frames are told by how close they are; a fixed grid would also merge even ones
        // that happen to fall just beside its lines.
        let (mut seen, mut last) = (0, f64::MIN);
        for t in &inside {
            if t - last >= period / 2.0 {
                (seen, last) = (seen + 1, *t);
            }
        }
        let delivered = 100.0 * seen as f64 / (LENGTH / period).floor();
        samples.entry("frames_delivered_pct".into()).or_default().push(delivered.min(100.0));
        samples.entry("frame_worst_gap_ms".into()).or_default().push(gaps.iter().copied().fold(0.0, f64::max));
        samples.entry("frame_interval_ms".into()).or_default().extend(gaps);
    }
}

fn run_once(t: &Target, idle: u64, hz: f64, samples: &mut Samples) -> bool {
    let _ = std::fs::remove_file(&t.log);
    let mut put = |k: &str, v: f64| samples.entry(k.into()).or_default().push(v);
    let shell = match probe::Shell::launch(&t.exe, &t.args, false) {
        Ok(s) => s,
        Err(e) => panic!("cannot start {:?}: {e}", t.exe),
    };
    let first = wait_for(&t.log, "first_frame", Duration::from_secs(20));
    let ready = wait_for(&t.log, "search_ready", Duration::from_secs(20));
    let (Some(first), Some(ready)) = (first, ready) else {
        eprintln!("  the shell never became ready");
        shell.kill();
        return false;
    };
    put("start_first_frame_ms", first - shell.created_ms);
    put("start_search_ready_ms", ready - shell.created_ms);

    std::thread::sleep(Duration::from_secs(8));
    let m = shell.memory();
    put("mem_idle_private_mb", m.private);
    put("mem_idle_working_set_mb", m.working_set);
    put("mem_idle_private_ws_mb", m.private_ws);

    let a = shell.usage();
    let gpu = probe::Gpu::start(&shell.pids());
    std::thread::sleep(Duration::from_secs(idle));
    let b = shell.usage();
    let gpu = gpu.finish();
    let secs = b.at.duration_since(a.at).as_secs_f64();
    put("idle_cpu_ms_per_s", (b.cpu_ms - a.cpu_ms) / secs);
    put("idle_wakeups_per_s", (b.switches as f64 - a.switches as f64) / secs);
    put("idle_children_started", (b.children - a.children) as f64);
    put("idle_children_cpu_ms_per_s", (b.children_cpu_ms - a.children_cpu_ms).max(0.0) / secs);
    put("idle_gpu_pct", gpu.busy);
    put(
        "rest_of_pc_busy_pct",
        (b.system_busy - a.system_busy) as f64 / (b.system_total - a.system_total) as f64 * 100.0,
    );
    put("gpu_memory_mb", gpu.memory);

    // Address this very process: the user's own shell may be running too.
    let pid = shell.pid.to_string();
    let send = |what: &str| invoke(&t.exe, &["send", what, "--pid", &pid]);
    send("bench");
    let ok = wait_for(&t.log, "done", Duration::from_secs(120)).is_some();
    std::thread::sleep(Duration::from_secs(3));
    let m = shell.memory();
    put("mem_after_use_private_mb", m.private);
    put("mem_after_use_working_set_mb", m.working_set);
    put("mem_peak_private_mb", m.peak_private);
    let gpu = probe::Gpu::start(&shell.pids());
    std::thread::sleep(Duration::from_secs(1));
    put("gpu_memory_after_use_mb", gpu.finish().memory);
    send("quit");
    shell.wait_or_kill();

    let all = lines(&t.log);
    let named = |n: &str| all.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()).unwrap_or_default();
    pacing(samples, &named("anim_starts"), &named("frames"), hz);
    for (from, to) in [
        ("open_search", "open_search_ms"),
        ("open_controls", "open_controls_ms"),
        ("key_compute", "key_compute_ms"),
        ("key_frame", "key_to_frame_ms"),
        ("files_ready", "key_to_files_ms"),
    ] {
        let v: Vec<f64> =
            all.iter().filter(|(k, _)| k == from).filter_map(|(_, v)| v.first()).map(|ns| ns / 1e6).collect();
        if !v.is_empty() {
            samples.entry(to.into()).or_default().extend(v);
        }
    }
    ok
}

fn save(root: &Path, r: &Report) {
    let dir = root.join("bench/results");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{}.json", r.target)), serde_json::to_string_pretty(r).unwrap() + "\n").unwrap();
}

fn load(root: &Path, name: &str) -> Report {
    let p = root.join("bench/results").join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

/// What a game lost to the shell, from the blocks with and without it.
fn losses(m: &mut BTreeMap<String, Stat>) {
    let mid = |m: &BTreeMap<String, Stat>, k: &str| m.get(k).map(|s| s.p50);
    let mut put = Vec::new();
    for (name, metric, share) in [
        ("fps_lost_pct", "fps", true),
        ("fps_low_lost_pct", "fps_low_1pct", true),
        ("key_added_ms", "key_ms", false),
        ("mouse_added_ms", "mouse_ms", false),
    ] {
        if let (Some(a), Some(b)) = (mid(m, &format!("with_{metric}")), mid(m, &format!("without_{metric}"))) {
            put.push((name.to_string(), stat(&[if share { (b - a) / b * 100.0 } else { a - b }])));
        }
    }
    m.extend(put);
}

/// Metric -> [statistic, limit]. `min:` limits are floors.
fn check(root: &Path, r: &Report) -> bool {
    let text = std::fs::read_to_string(root.join("bench/budgets.json")).expect("bench/budgets.json");
    let budgets: BTreeMap<String, (String, f64)> = serde_json::from_str(&text).unwrap();
    // The whole shell with its window manager is measured apart, by `bench live`.
    let apart: Vec<(&str, Option<Report>)> = [("live_", "live"), ("windows_", "windows"), ("game_", "game")]
        .into_iter()
        .map(|(p, f)| (p, root.join(format!("bench/results/{f}.json")).exists().then(|| load(root, f))))
        .collect();
    let mut ok = true;
    for (metric, (which, limit)) in &budgets {
        let found = match apart.iter().find_map(|(p, l)| metric.strip_prefix(p).map(|m| (m, l))) {
            Some((m, l)) => l.as_ref().and_then(|l| l.metrics.get(m)),
            None => r.metrics.get(metric),
        };
        // What needs a screen nobody uses is not measured every time.
        if found.is_none() && apart.iter().any(|(p, l)| metric.starts_with(p) && l.is_none()) {
            println!("     {metric}: not measured here");
            continue;
        }
        let Some(s) = found else {
            println!("FAIL {metric}: not measured");
            ok = false;
            continue;
        };
        let (floor, which) = which.strip_prefix("min:").map_or((false, which.as_str()), |w| (true, w));
        let got = match which {
            "p05" => s.p05,
            "p50" => s.p50,
            "p95" => s.p95,
            _ => s.max,
        };
        let pass = if floor { got >= *limit } else { got <= *limit };
        ok &= pass;
        println!(
            "{} {metric:<28} {which:<4} {got:>9.3}  limit {}{limit}",
            if pass { "ok  " } else { "FAIL" },
            if floor { ">=" } else { "<=" }
        );
    }
    ok
}

/// Memory and idle work of the whole shell, with its window manager, on a hidden desktop.
fn whole(root: &Path, runs: usize, idle: u64) {
    let exe = root.join("tileshellw.exe");
    let args = vec!["live".to_string(), "--config".into(), root.join("shell").to_string_lossy().into_owned()];
    let mut samples = Samples::new();
    for _ in 0..runs {
        let shell = probe::Shell::launch(&exe, &args, true).unwrap_or_else(|e| panic!("cannot start {exe:?}: {e}"));
        std::thread::sleep(Duration::from_secs(25));
        let mut put = |k: &str, v: f64| samples.entry(k.into()).or_default().push(v);
        let (m, a, start) = (shell.memory(), shell.tree_cpu_ms(), Instant::now());
        std::thread::sleep(Duration::from_secs(idle));
        put("processes", shell.pids().len() as f64);
        put("private_mb", m.private);
        put("working_set_mb", m.working_set);
        put("idle_cpu_ms_per_s", (shell.tree_cpu_ms() - a) / start.elapsed().as_secs_f64());
        shell.kill();
        std::thread::sleep(Duration::from_secs(2));
    }
    let metrics: BTreeMap<String, Stat> = samples.iter().map(|(k, v)| (k.clone(), stat(v))).collect();
    for (k, s) in &metrics {
        println!("  {k:<20} p50 {:>9.3}  max {:>9.3}", s.p50, s.max);
    }
    save(root, &Report { target: "live".into(), runs, idle_seconds: idle, refresh_hz: 0.0, metrics });
}

fn main() {
    let root = std::env::current_dir().unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str, default: u64| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    match args.first().map(String::as_str) {
        Some("run") => {
            let (runs, idle) = (option("--runs", 5) as usize, option("--idle", 30));
            let hz = probe::refresh_rate();
            println!("display refresh {hz:.1} Hz, {runs} runs, {idle} s idle window");
            let mut all = Samples::new();
            let (mut round, mut spoiled) = (1, 0);
            while round <= runs {
                println!("round {round}/{runs}");
                let displays = probe::displays();
                let mut fresh = Samples::new();
                let done = run_once(&target(&root), idle, probe::refresh_rate(), &mut fresh);
                std::thread::sleep(Duration::from_secs(2));
                // A monitor that comes or goes makes the shell rebuild; such a round says nothing about it.
                let same = probe::displays() == displays;
                if !done || !same {
                    spoiled += 1;
                    println!(
                        "  round discarded: {}",
                        if same { "scenario did not finish" } else { "displays changed" }
                    );
                    if spoiled == 5 {
                        std::process::exit(1);
                    }
                    continue;
                }
                fresh.into_iter().for_each(|(k, v)| all.entry(k).or_default().extend(v));
                round += 1;
            }
            let metrics = all.iter().map(|(k, v)| (k.clone(), stat(v))).collect();
            let hz = (hz * 10.0).round() / 10.0;
            let r = Report { target: RUN.into(), runs, idle_seconds: idle, refresh_hz: hz, metrics };
            save(&root, &r);
            for (k, s) in &r.metrics {
                println!("  {k:<30} p50 {:>9.3}  p95 {:>9.3}  max {:>9.3}  n {}", s.p50, s.p95, s.max, s.n);
            }
            if args.iter().any(|a| a == "--check") {
                println!("\nbudgets");
                std::process::exit(!check(&root, &r) as i32);
            }
        }
        // A copy that opens no console: Windows decides that by one field in the file's header.
        Some("windowless") => {
            let mut exe = std::fs::read(&args[1]).unwrap();
            let header = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
            assert_eq!(&exe[header..header + 4], b"PE\0\0");
            exe[header + 0x5c] = 2;
            std::fs::write(&args[2], exe).unwrap();
        }
        Some("live") => whole(&root, option("--runs", 3) as usize, option("--idle", 30)),
        // Run it as a copy in a folder called games, for then the shell takes it for one.
        Some("game") => {
            let mut r = game::run(&root, option("--blocks", 4) as usize, option("--seconds", 12));
            losses(&mut r.metrics);
            for (k, s) in &r.metrics {
                println!(
                    "  {k:<24} p05 {:>9.3}  p50 {:>9.3}  p95 {:>9.3}  max {:>9.3}  n {}",
                    s.p05, s.p50, s.p95, s.max, s.n
                );
            }
            save(&root, &r);
        }
        Some("watch") => moves::watch(),
        // Whether the user is away; for scripts that want to use the desktop.
        Some("away") => std::process::exit((moves::idle() < option("--for", 300) as u32) as i32),
        Some("soak-host") => soak::host(args.get(1).map_or("0", |a| a)),
        Some("soak") => {
            std::process::exit((soak::run(&root, option("--actions", 1000) as usize, option("--seed", 1)) > 0) as i32)
        }
        Some("windows") => {
            let wanted = args.iter().position(|a| a == "--screen").and_then(|i| args.get(i + 1)).cloned();
            let r = moves::run(option("--rounds", 15) as usize, wanted);
            for (k, s) in &r.metrics {
                println!(
                    "  {k:<30} p05 {:>8.3}  p50 {:>8.3}  p95 {:>8.3}  max {:>8.3}  n {}",
                    s.p05, s.p50, s.p95, s.max, s.n
                );
            }
            if std::env::var("ONLY").is_err() {
                save(&root, &r);
            }
        }
        Some("check") => std::process::exit(!check(&root, &load(&root, RUN)) as i32),
        _ => {
            eprintln!(
                "usage: bench run [--runs N] [--idle S] [--check] | check | live | windows | game | soak | windowless <in> <out>"
            );
            std::process::exit(2);
        }
    }
}
