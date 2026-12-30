//! Tileshell, a desktop shell. `tileshellw.exe` is the same program without a console, for `live`.
//!
//!   tileshell live                       run on the desktop
//!   tileshell widget <name> [options]    draw one widget and its panel, enlarged, to shots/<name>.png
//!   tileshell preview [options]          draw the whole screen to a PNG
//!   tileshell check                      load every widget and report problems
//!   tileshell send <command> [--pid n]   search, quit, a widget's name, or wm "<window command>"
//!   tileshell find <words>               what search shows for these words, and how long it takes
//!   tileshell state                      list the monitors and windows as the running shell sees them
//!   tileshell feel                       how evenly sliders, pages and panels are drawn, off screen
//!   tileshell config                     the settings in force: files, bars, shortcuts and commands
//!   tileshell autostart on|off           start with Windows, or no longer
//!   tileshell restore                    give windows, taskbar and desktop back to Windows
//!
//! Nothing but `live` ever appears on screen.
//!
//! For `widget`, any number of steps in order: --click clicks the capsule, --press <text or icon>
//! clicks that part of it or of its panel, --wait <seconds> lets time pass.
//! For all: --config <dir>, --out <png>, --view <search|widget>, --query <text>, --wallpaper <file>,
//! --scale <n>

mod act;
mod admin;
mod agents;
mod app;
mod apps;
mod art;
mod audio;
mod bench;
mod board;
mod calc;
mod clips;
mod desk;
mod displays;
mod dock;
mod emoji;
mod folder;
mod games;
mod gfx;
mod glass;
mod glide;
mod hands;
mod headset;
mod helper;
mod hub;
mod icons;
mod index;
mod json;
mod keys;
mod media;
mod motion;
mod notices;
mod pages;
mod rights;
mod ring;
mod script;
mod search;
mod session;
mod shots;
mod sources;
mod stage;
mod text;
mod tile;
mod timers;
mod tray;
mod ui;
mod when;
mod wifi;
mod win;
mod wm;
mod wnd;

use app::{App, Mode};

#[global_allocator]
static MEMORY: pages::Pages = pages::Pages;

const HELP: &str = "\
tileshell live                      run on the desktop
tileshell widget <name> [steps]     draw a widget or appearance, enlarged, to shots/<name>.png
tileshell preview                   draw the whole screen to shots/preview.png
tileshell check                     load every widget and report problems
tileshell send <command>            tell the running shell: search, quit, a widget's name, or
                                   a window command such as: wm focus left
tileshell find <words>              what search shows for these words, and how long it takes
tileshell state                     list monitors and windows as the running shell sees them
tileshell feel                      how evenly sliders, pages and panels are drawn (off screen)
tileshell config                    the settings in force: files, bars, shortcuts and commands
tileshell autostart on|off          start with Windows, or no longer
tileshell admin on|off              run as administrator, so that no window is out of reach, or no longer; after an update, on again
tileshell restore                   give windows, taskbar and desktop back to Windows

Steps for `widget`, in any number and order:
  --press <text or icon>   click that part of the widget or its panel
  --click                  click the capsule
  --drag <text> <x,y>      take that part of a board in the hand and move it so far; --drop also lets go
  --wait <seconds>         let time pass
  --during <ms>            draw the panel this long after the last step, while it still moves

Options: --out <png>  --wallpaper <file>  --scale <n>  --config <dir> (only that folder, without your own settings)
For `preview`: --view <search, dock or widget>  --query <text>  --hover <0 to 1, along the dock>
               --menu <app on the dock>  --game (as if a game were in front)";
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, SendMessageW, WM_COPYDATA,
};
use windows::core::PCWSTR;

/// Without a console, problems go to a file beside the cache.
fn log_errors() {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle};
    unsafe {
        if GetStdHandle(STD_ERROR_HANDLE).is_ok_and(|h| !h.is_invalid())
            && std::io::IsTerminal::is_terminal(&std::io::stderr())
        {
            return;
        }
        let log = helper::cache().join("log.txt");
        // The one before may say why a shell ended.
        let begin = || {
            let _ = std::fs::rename(&log, helper::cache().join("log-before.txt"));
            std::fs::File::create(&log)
        };
        if let Ok(f) = rights::as_user(begin).flatten() {
            let _ = SetStdHandle(STD_ERROR_HANDLE, HANDLE(f.into_raw_handle()));
        }
    }
}

/// Finds the message window of a running shell.
fn running(wanted: Option<u32>) -> Option<HWND> {
    let mut h = HWND::default();
    loop {
        h = unsafe {
            FindWindowExW(
                Some(HWND_MESSAGE),
                Some(h),
                win::HOST_CLASS,
                if wanted.is_some() { PCWSTR::null() } else { win::LIVE },
            )
        }
        .ok()?;
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if wanted.is_none_or(|w| w == pid) {
            return Some(h);
        }
    }
}

fn send(h: HWND, text: &str) {
    let d = COPYDATASTRUCT { dwData: 0, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
    unsafe { SendMessageW(h, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&d as *const _ as isize))) };
}

/// Listens to the folders with settings. This comes before they are read: an edit in between would be missed for good.
fn listen(config: &Path) -> Vec<(PathBuf, folder::Watch)> {
    let dirs = std::iter::once(config.to_path_buf()).chain(script::home());
    dirs.filter_map(|dir| {
        let mut w = folder::Watch::new(&dir, true, None)?;
        w.listen();
        Some((dir, w))
    })
    .collect()
}

/// Tells the shell which config files were edited, without sleeping for a timer tick.
fn watch((dir, mut w): (PathBuf, folder::Watch)) {
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        while let Some(names) = w.wait(None) {
            // An editor may first truncate or rename the original out of the way. A complete
            // replacement never waits. Give an empty or missing file one chance to settle.
            let transient = names.iter().any(|f| {
                (f.ends_with(".lua") || f.eq_ignore_ascii_case(script::appearance::FILE))
                    && !dir.join(f).metadata().is_ok_and(|m| m.len() > 0)
            });
            let mut files = if transient {
                let mut files = names;
                if let Some(more) = w.wait(Some(Duration::from_millis(4))) {
                    files.extend(more);
                }
                w.gather(files, Duration::ZERO)
            } else {
                w.gather(names, Duration::ZERO)
            };
            files.retain(|f| {
                f.to_ascii_lowercase().ends_with(".lua") || f.eq_ignore_ascii_case(script::appearance::FILE)
            });
            if !files.is_empty() {
                hub::post(hub::Note::Edited(files));
            }
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = helper::main(&args) {
        std::process::exit(code);
    }
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return;
    }
    let config = option("--config").map(PathBuf::from).unwrap_or_else(|| {
        // Beside the program, or in the source tree it was built from.
        let exe = std::env::current_exe().unwrap_or_default();
        exe.ancestors()
            .skip(1)
            .map(|d| d.join("shell"))
            .find(|d| d.join("layout.lua").exists())
            .unwrap_or("shell".into())
    });
    let config = std::path::absolute(&config).unwrap_or(config);
    // The user's own settings lie apart, so that an update never touches them. A config that is named stands for itself.
    let home = std::env::var_os("TILESHELL_HOME").map(PathBuf::from).or_else(|| {
        option("--config")
            .is_none()
            .then(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Tileshell"))
    });
    script::set_home(home.clone().map(|h| std::path::absolute(&h).unwrap_or(h)));
    let scale = option("--scale").and_then(|s| s.parse().ok());
    let wall = option("--wallpaper")
        .map(|w| if Path::new(&w).exists() { w } else { config.join("assets").join(w).to_string_lossy().into_owned() });
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // COM without tying it to a thread, so audio and media callbacks need none of ours.
        let _ = CoIncrementMTAUsage();
    }
    let fail = |e: String| -> ! {
        eprintln!("{e}");
        std::process::exit(1)
    };
    let start = |mode| App::new(mode, &config, scale, wall.clone()).unwrap_or_else(|e| fail(e));
    match args.first().map(String::as_str) {
        Some("live") => {
            // Set to run as administrator, it is Windows that starts it.
            if wnd::on_stage()
                && rights::could_rise()
                && running(None).is_none()
                && admin::start(|| running(None).is_some())
            {
                return;
            }
            if running(None).is_some() && wnd::on_stage() {
                fail("the shell is already running".into());
            }
            log_errors();
            if let Some(h) = script::home() {
                let _ = std::fs::create_dir_all(h);
            }
            let folders = listen(&config);
            let mut app = start(Mode::Live);
            folders.into_iter().for_each(watch);
            app.run();
            // The guard starts the shell again after any end but one that was meant, and after a shutdown that was called off.
            std::process::exit(app.code as i32);
        }
        Some("feel") => bench::feel(&mut start(Mode::Away)),
        Some("bench") => {
            bench::open(Path::new(&option("--log").unwrap_or("bench.log".into())));
            let folders = listen(&config);
            let mut app = start(Mode::Away);
            folders.into_iter().for_each(watch);
            app.frame();
            bench::stamp("first_frame");
            app.set_query("settings");
            if !app.field.rows.is_empty() {
                bench::stamp("search_ready");
            }
            app.set_query("");
            app.run();
        }
        Some(mode @ ("preview" | "check" | "widget")) => {
            // One widget is drawn at twice the size, so details can be judged.
            let close = (mode == "widget").then(|| {
                args.get(1).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| fail("which widget?".into()))
            });
            let scale = scale.or(close.as_ref().map(|_| 2.0));
            let mut app = App::new(
                Mode::Memory,
                &config,
                scale,
                wall.clone().or_else(|| Some(config.join("assets/ribbons-right.jpg").to_string_lossy().into_owned())),
            )
            .unwrap_or_else(|e| fail(e));
            for _ in 0..200 {
                app.pump(Duration::from_millis(100));
                if !app.preparing() {
                    break;
                }
            }
            if let Some(name) = &close {
                if app.missing().contains(name) {
                    fail(format!("{name}: did not load"));
                }
                // Data from the network may take a moment to bring the widget up.
                for _ in 0..100 {
                    if name == "appearance" || app.visible(name) {
                        break;
                    }
                    app.pump(Duration::from_millis(100));
                }
                if name == "appearance" || !args.iter().any(|a| a == "--click") && app.has_panel(name) {
                    app.toggle_panel(name);
                }
                // The steps run in the order they were written.
                let mut steps = args.iter().skip(2);
                while let Some(step) = steps.next() {
                    match step.as_str() {
                        "--click" => app.click_widget(name),
                        "--press" => {
                            app.pump(Duration::from_millis(100));
                            let label = steps.next().cloned().unwrap_or_default();
                            if !app.press_label(name, &label) {
                                fail(format!("{name}: nothing to press at \"{label}\""));
                            }
                        }
                        "--drag" | "--drop" => {
                            app.pump(Duration::from_millis(100));
                            let label = steps.next().cloned().unwrap_or_default();
                            let by = steps
                                .next()
                                .and_then(|b| {
                                    b.split_once(',').map(|(x, y)| (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0)))
                                })
                                .unwrap_or_default();
                            if !app.drag_label(&label, by, step == "--drop") {
                                fail(format!("{name}: nothing to move at \"{label}\""));
                            }
                        }
                        "--wait" => {
                            app.pump(Duration::from_secs_f64(steps.next().and_then(|w| w.parse().ok()).unwrap_or(1.0)))
                        }
                        _ => {}
                    }
                }
            }
            if args.iter().any(|a| a == "--game") {
                app.pretend_game();
            }
            match option("--view").as_deref() {
                Some("search") => {
                    app.toggle_search();
                    app.set_query(&option("--query").unwrap_or_default());
                }
                Some("dock") => {}
                Some(name @ ("clipboard" | "emoji")) => {
                    app.command(name);
                    app.set_query(&option("--query").unwrap_or_default());
                }
                Some("news") => app.pretend_news(),
                Some(name) => {
                    app.toggle_panel(name);
                    if !app.panel_open() {
                        fail(format!("widget \"{name}\" has no panel, or is not in layout.lua"));
                    }
                }
                None => {}
            }
            if let Some(name) = option("--menu") {
                if !app.show_menu(&name) {
                    fail(format!("\"{name}\" is not on the dock"));
                }
            }
            if mode == "check" {
                // The panels' sources start here and have an answer by the second time.
                app.rehearse();
            }
            if option("--wait").is_none() && option("--during").is_none() {
                // Long enough for a second reading of the meters and for a slow ping or request.
                app.pump(Duration::from_millis(2600));
            }
            if mode != "check" {
                let out = PathBuf::from(
                    option("--out").unwrap_or(format!("shots/{}.png", close.as_deref().unwrap_or("preview"))),
                );
                let dock = (option("--view").as_deref() == Some("dock") || option("--menu").is_some())
                    .then(|| option("--hover").and_then(|h| h.parse().ok()).unwrap_or(0.0));
                let _ = std::fs::create_dir_all(out.parent().unwrap_or(Path::new(".")));
                let mut picture =
                    app.picture(dock, option("--during").and_then(|d| d.parse().ok())).unwrap_or_else(|e| fail(e));
                if let Some(name) = &close {
                    picture = app
                        .close_up(name, picture)
                        .unwrap_or_else(|| fail(format!("{name} is hidden: its view returned nil")));
                }
                let _ = helper::write_png(&out, &picture).map_err(|e| fail(e.to_string()));
                println!("saved {}", out.display());
            }
            let mut wrong: Vec<String> = app.missing().iter().map(|n| format!("{n}: did not load")).collect();
            wrong.extend(app.complaints().iter().map(|c| c.to_string()));
            if mode == "check" {
                wrong.extend(app.rehearse());
                hub::silence();
                wrong.extend(app.rehearse().iter().map(|w| format!("{w} (while its sources have no values)")));
            }
            wrong.sort();
            wrong.dedup();
            if !wrong.is_empty() {
                fail(format!("problems:\n{}", wrong.join("\n")));
            }
            println!("all widgets work");
        }
        Some("find") => {
            let script = script::Script::new(&config);
            // It names the launchers whose shortcuts are games.
            let _ = script.as_ref().map(|s| s.load_windows());
            let (commands, shortcuts) = script
                .as_ref()
                .map(|s| (s.load_commands().unwrap_or_default(), s.load_keys().map(|k| k.list).unwrap_or_default()))
                .unwrap_or_default();
            keys::set(
                Vec::new(),
                script.as_ref().ok().and_then(|s| s.load_keys().ok()).is_some_and(|k| k.alt_is_super),
            );
            let mut catalog = search::Catalog::load();
            catalog.settings = search::Settings::load();
            catalog.pins = script.as_ref().ok().and_then(|s| s.load_dock().ok()).map_or(Vec::new(), |d| {
                d.pinned.iter().filter_map(|n| catalog.named(n)).map(|n| catalog.apps[n].id.clone()).collect()
            });
            let mut drives = index::open_all();
            let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
            audio::look();
            let mut find = |text: &str| {
                let t = std::time::Instant::now();
                let mut rows = search::rows(text, &catalog, &commands, &shortcuts);
                let quick = t.elapsed();
                let files = index::find(
                    &mut drives,
                    text,
                    8,
                    rows.iter().any(|r| !matches!(r.act, search::Act::Web(_) | search::Act::Say(..))),
                );
                let files = if search::is_path(text) { Vec::new() } else { files };
                let files = search::with_names(&drives, text, files.clone()).unwrap_or(files);
                search::with_files(&mut rows, text, files);
                (rows, quick, t.elapsed() - quick)
            };
            if let Some(list) = option("--all") {
                // What is typed, and what has to come first, or with a minus what must not.
                let list = std::fs::read_to_string(&list).unwrap_or_else(|e| fail(format!("{list}: {e}")));
                let mut wrong = Vec::new();
                let asked = list.lines().filter_map(|l| l.split_once('\t'));
                let n = asked
                    .inspect(|(typed, first)| {
                        let got = find(typed).0.first().map(|r| r.title.clone()).unwrap_or_default();
                        let fine =
                            first.strip_prefix('-').map_or_else(|| got.starts_with(first), |bad| !got.starts_with(bad));
                        if !fine {
                            wrong.push(format!("{typed}: {got}, not {first}"));
                        }
                    })
                    .count();
                if !wrong.is_empty() {
                    fail(format!("{} of {n} searches have the wrong thing first\n{}", wrong.len(), wrong.join("\n")));
                }
                return println!("{n} searches have the right thing first");
            }
            let (rows, quick, took) = find(&args[1..].join(" "));
            for r in rows {
                println!(
                    "{:<13} {}{}",
                    r.section,
                    r.title,
                    if r.detail.is_empty() { String::new() } else { format!("  [{}]", r.detail) }
                );
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            eprintln!("apps and settings {:.2} ms; files {:.1} ms", ms(quick), ms(took));
        }
        Some("send") => {
            // Several words make one command, with or without quotes.
            let text = args[1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
            let pid = option("--pid").and_then(|p| p.parse().ok());
            send(running(pid).unwrap_or_else(|| fail("the shell is not running".into())), &text);
        }
        Some("config") => {
            let s = script::Script::new(&config).unwrap_or_else(|e| fail(e));
            print!("{}", s.report().unwrap_or_else(|e| fail(e)));
        }
        Some("admin") => match (args.get(1).map(String::as_str), args.get(2)) {
            // The copy that Windows has given permission to.
            (Some(what), Some(who)) => std::process::exit(admin::perform(what, who)),
            (Some(what @ ("on" | "off")), None) => {
                let on = what == "on";
                if !rights::could_rise() {
                    fail("start this from an ordinary terminal, by an account that Windows asks for permission".into());
                }
                let was = running(None);
                // Asked now, for afterwards the note of it may be gone.
                let from = admin::origin();
                // What lies in the other folder can only be taken away when nothing there runs.
                let end = || {
                    running(None).into_iter().for_each(|h| send(h, "quit"));
                    (0..100).any(|_| {
                        std::thread::sleep(Duration::from_millis(100));
                        running(None).is_none()
                    })
                };
                if !on && !admin::on() {
                    return println!("Tileshell does not run as administrator");
                }
                if !on && was.is_some() && !end() {
                    fail("the shell does not end".into());
                }
                let done = admin::request(what);
                if on && done.is_ok() {
                    let _ = wnd::autostart(&from, false);
                    if was.is_some() && !end() {
                        fail("the shell does not end".into());
                    }
                    if !admin::start(|| running(None).is_some()) {
                        // Better one with fewer rights than none.
                        helper::again(&from);
                        fail("Windows did not start the shell as administrator".into());
                    }
                } else if !on {
                    // It goes on as it was before.
                    if done.is_ok() {
                        let _ = wnd::autostart(&from, true);
                    }
                    if was.is_some() {
                        helper::again(&from);
                    }
                }
                match done {
                    Ok(()) if on => println!("Tileshell runs as administrator, and starts with Windows"),
                    Ok(()) => println!("Tileshell no longer runs as administrator"),
                    Err(e) => fail(e),
                }
            }
            _ => println!("{}", if admin::on() { "on" } else { "off" }),
        },
        Some("autostart") if admin::on() => {
            println!("As administrator, Tileshell always starts with Windows; \"tileshell admin off\" ends that")
        }
        Some("autostart") => match args.get(1).map(String::as_str) {
            Some(what @ ("on" | "off")) => {
                match wnd::autostart(&std::env::current_exe().unwrap_or_default(), what == "on") {
                    Ok(()) => {
                        println!("Tileshell {} with Windows", if what == "on" { "starts" } else { "no longer starts" })
                    }
                    Err(e) => fail(e.to_string()),
                }
            }
            _ => fail("autostart on, or autostart off".into()),
        },
        Some("state") => {
            let h = running(option("--pid").and_then(|p| p.parse().ok()))
                .unwrap_or_else(|| fail("the shell is not running".into()));
            let file = helper::cache().join(format!("state-{}.txt", std::process::id()));
            send(h, &format!("state {}", file.display()));
            for _ in 0..200 {
                if let Ok(t) = std::fs::read_to_string(&file) {
                    let _ = std::fs::remove_file(&file);
                    print!("{t}");
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            fail("the shell did not answer".into());
        }
        _ => {
            eprintln!("{HELP}");
            std::process::exit(2);
        }
    }
}
