//! Things a widget or a search result can do.

use crate::gfx::Rect;
use crate::rights::Start;
use crate::{agents, audio, displays, hands, helper, hub, keys, media, shots, tray, wifi};
use mlua::{FromLua, Lua, Table};
use std::cell::RefCell;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

thread_local! {
    /// Requests for the app itself, taken after the script returns.
    static ASKED: RefCell<Vec<Ask>> = const { RefCell::new(Vec::new()) };
}

pub enum Ask {
    /// Opens or closes a widget's panel, on one of its pages.
    Toggle(String, String),
    /// Shows the volume for a moment.
    Level,
    /// Writes the name of every monitor on it for a moment.
    Names,
    /// Ends the shell, or starts it anew.
    End(bool),
    /// Opens search with some text.
    Search(String),
    /// Starts an app by its name in the app list.
    Launch(String),
    /// A window command, as `wm` takes them.
    Wm(String),
    /// Brings forward the window of a program that was used last.
    Front(String),
    /// Opens the menu of the app this window belongs to, at the pointer.
    Menu(f64),
    /// Asks all apps but these to close.
    CloseApps(Vec<String>),
    /// Something to do with a notification: what, and its number.
    Notice(String, f64),
    /// Something to do with an app on the dock: what, and its key.
    App(String, String),
    /// Ends the program behind an icon in the tray: how, and the icon.
    Quit(&'static str, String),
}

fn ask(a: Ask) {
    ASKED.with_borrow_mut(|v| v.push(a));
}

pub fn asked() -> Vec<Ask> {
    ASKED.with_borrow_mut(std::mem::take)
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let g = lua.globals();
    let t = lua.create_table()?;
    t.set(
        "open",
        lua.create_function(|_, target: String| {
            helper::open(&target);
            Ok(())
        })?,
    )?;
    t.set(
        "run",
        lua.create_function(|_, line: String| {
            run(&line);
            Ok(())
        })?,
    )?;
    t.set(
        "copy",
        lua.create_function(|_, text: String| {
            copy(&text);
            Ok(())
        })?,
    )?;
    t.set(
        "set_volume",
        lua.create_function(|_, v: f64| {
            audio::set_volume(v);
            Ok(())
        })?,
    )?;
    t.set(
        "show_volume",
        lua.create_function(|_, ()| {
            ask(Ask::Level);
            Ok(())
        })?,
    )?;
    t.set(
        "step_volume",
        lua.create_function(|_, v: f64| {
            audio::step_volume(v);
            Ok(())
        })?,
    )?;
    t.set(
        "toggle_mute",
        lua.create_function(|_, ()| {
            audio::toggle_mute(true);
            Ok(())
        })?,
    )?;
    t.set(
        "toggle_mic",
        lua.create_function(|_, ()| {
            audio::toggle_mute(false);
            Ok(())
        })?,
    )?;
    t.set(
        "media",
        lua.create_function(|_, what: String| {
            media::control(&what);
            Ok(())
        })?,
    )?;
    t.set(
        "bluetooth",
        lua.create_function(|_, on: bool| {
            media::set_bluetooth(on);
            Ok(())
        })?,
    )?;
    t.set(
        "lock",
        lua.create_function(|_, ()| {
            let _ = unsafe { LockWorkStation() };
            Ok(())
        })?,
    )?;
    t.set("power", lua.create_function(|_, what: String| power(&what).map_err(mlua::Error::runtime))?)?;
    t.set(
        "wifi",
        lua.create_function(|_, on: bool| {
            hub::assume("wifi", vec![("on", on.into())]);
            hands::give("wifi", move || wifi::set(on));
            Ok(())
        })?,
    )?;
    t.set(
        "wifi_scan",
        lua.create_function(|_, ()| {
            hands::give("scan", wifi::scan);
            Ok(())
        })?,
    )?;
    t.set(
        "wifi_join",
        lua.create_function(|_, name: String| {
            hands::give("join", move || wifi::join(&name));
            Ok(())
        })?,
    )?;
    t.set(
        "wifi_leave",
        lua.create_function(|_, ()| {
            hands::give("join", wifi::leave);
            Ok(())
        })?,
    )?;
    t.set(
        "use_output",
        lua.create_function(|_, id: String| {
            audio::use_output(&id);
            Ok(())
        })?,
    )?;
    t.set(
        "set_app_volume",
        lua.create_function(|_, (id, v): (u32, f64)| {
            audio::set_app_volume(id, v);
            Ok(())
        })?,
    )?;
    t.set(
        "tray",
        lua.create_function(|_, (id, what): (String, Option<String>)| {
            let how = match what.as_deref() {
                None | Some("menu") => None,
                Some("quit") => Some("Quit"),
                Some("restart") => Some("Restart"),
                Some("force") => Some("Force quit"),
                Some(w) => return Err(mlua::Error::runtime(format!("tray {w:?}: use menu, quit, restart or force"))),
            };
            if let Some(how) = how {
                ask(Ask::Quit(how, id));
                return Ok(());
            }
            // Its menu or window wants the keyboard.
            let owner = id
                .split(':')
                .next()
                .and_then(|w| w.parse::<u32>().ok())
                .map_or(String::new(), |w| crate::wnd::program(w as crate::tile::Key));
            crate::helper::opens(&owner);
            tray::click(&id, what.as_deref() == Some("menu"));
            Ok(())
        })?,
    )?;
    t.set(
        "wallpaper",
        lua.create_function(|_, files: mlua::Variadic<String>| {
            helper::set_wallpapers(&files);
            Ok(())
        })?,
    )?;
    t.set(
        "screenshot",
        lua.create_function(|_, (what, path): (String, String)| {
            match what.as_str() {
                "copy" => shots::copy(&path),
                "delete" => shots::delete(&path),
                _ => return Err(mlua::Error::runtime(format!("screenshot {what:?}: use copy or delete"))),
            }
            Ok(())
        })?,
    )?;
    t.set(
        "agent",
        lua.create_function(|_, pane: Option<f64>| {
            match pane {
                Some(p) => {
                    agents::show(p);
                    ask(Ask::Front("tern.exe".into()));
                }
                None => agents::look(),
            }
            Ok(())
        })?,
    )?;
    t.set(
        "ask_agent",
        lua.create_function(|_, (words, folder, program): (String, Option<String>, Option<String>)| {
            agents::ask(words, folder.unwrap_or_default(), program.unwrap_or_default());
            Ok(())
        })?,
    )?;
    t.set(
        "app",
        lua.create_function(|_, (what, key): (String, String)| {
            ask(Ask::App(what, key));
            Ok(())
        })?,
    )?;
    t.set(
        "screens",
        lua.create_function(|_, (what, name): (String, Option<String>)| {
            helper::screens(std::iter::once(what).chain(name).collect(), String::new());
            Ok(())
        })?,
    )?;
    // The monitors: `set` with a list like the one of `source.displays` and whether to go back when nobody says to keep it.
    t.set(
        "display",
        lua.create_function(|lua, (what, a, b): (String, mlua::Value, mlua::Value)| display(lua, &what, a, b))?,
    )?;
    // The shell itself: `quit`, `restart`, `settings` to open the folder with the user's own files, and `admin on` or `off`.
    t.set(
        "shell",
        lua.create_function(|_, what: String| {
            match what.as_str() {
                "quit" | "restart" => ask(Ask::End(what == "restart")),
                "admin on" | "admin off" => helper::admin(what == "admin on"),
                "settings" => {
                    if let Some(h) = crate::script::home() {
                        let _ = std::fs::create_dir_all(&h);
                        helper::open(&h.to_string_lossy());
                    }
                }
                _ => {
                    return Err(mlua::Error::runtime(format!(
                        "shell {what:?}: use quit, restart, settings, admin on or admin off"
                    )));
                }
            }
            Ok(())
        })?,
    )?;
    // Asks every app but these to close, as its own cross does.
    t.set(
        "close_apps",
        lua.create_function(|_, keep: Option<Vec<String>>| {
            ask(Ask::CloseApps(keep.unwrap_or_default()));
            Ok(())
        })?,
    )?;
    // Runs a script without a window, and shows what it says at the end as a notification.
    t.set(
        "task",
        lua.create_function(|_, (title, line, busy): (String, String, Option<String>)| {
            Ok(task(title, line, busy.unwrap_or_default()))
        })?,
    )?;
    t.set(
        "window_menu",
        lua.create_function(|_, id: f64| {
            ask(Ask::Menu(id));
            Ok(())
        })?,
    )?;
    t.set(
        "notice",
        lua.create_function(|_, (what, id): (String, Option<f64>)| {
            ask(Ask::Notice(what, id.unwrap_or(0.0)));
            Ok(())
        })?,
    )?;
    t.set(
        "notify",
        lua.create_function(|_, (title, body): (String, Option<String>)| {
            crate::notices::say(&title, &body.unwrap_or_default());
            Ok(())
        })?,
    )?;
    t.set("keys", lua.create_function(|_, chord: String| press(&chord).map_err(mlua::Error::runtime))?)?;
    t.set(
        "toggle",
        lua.create_function(|_, (name, page): (String, Option<String>)| {
            ask(Ask::Toggle(name, page.unwrap_or_default()));
            Ok(())
        })?,
    )?;
    t.set(
        "search",
        lua.create_function(|_, text: String| {
            ask(Ask::Search(text));
            Ok(())
        })?,
    )?;
    t.set(
        "launch",
        lua.create_function(|_, name: String| {
            ask(Ask::Launch(name));
            Ok(())
        })?,
    )?;
    g.set("action", t)?;
    g.set(
        "wm",
        lua.create_function(|_, line: String| {
            ask(Ask::Wm(line));
            Ok(())
        })?,
    )?;
    Ok(())
}

fn display(lua: &Lua, what: &str, a: mlua::Value, b: mlua::Value) -> mlua::Result<mlua::Value> {
    let one = |t: Table| -> mlua::Result<displays::Want> {
        let n = |k: &str| t.get::<Option<f64>>(k).map(|v| v.unwrap_or(0.0).round() as i32);
        Ok(displays::Want {
            id: t.get("id")?,
            on: t.get::<Option<bool>>("on")?.unwrap_or(false),
            x: n("x")?,
            y: n("y")?,
            w: n("width")?,
            h: n("height")?,
            hz: t.get::<Option<f64>>("hz")?.unwrap_or(0.0),
            turn: n("turn")?.rem_euclid(4),
            twin: t.get("twin")?,
            scale: t.get("scale")?,
            hdr: t.get("hdr")?,
        })
    };
    let list = |v: mlua::Value| -> mlua::Result<Vec<displays::Want>> {
        Vec::<Table>::from_lua(v, lua)?.into_iter().map(one).collect()
    };
    // Lua keeps whole numbers apart from others.
    let number = |v: mlua::Value| Option::<f64>::from_lua(v, lua).map(|n| n.unwrap_or(0.0));
    match what {
        "set" => {
            let main = Vec::<Table>::from_lua(a.clone(), lua)?
                .iter()
                .position(|t| t.get::<Option<bool>>("main").ok().flatten() == Some(true));
            let mut l = list(a)?;
            // The place of the main one is where all counting begins.
            if let Some(m) = main.map(|m| l.remove(m)) {
                l.insert(0, m.clone());
                l.iter_mut().for_each(|w| (w.x, w.y) = (w.x - m.x, w.y - m.y));
            }
            displays::change(l, b.as_boolean() == Some(true))
        }
        // Where all would come to lie if the first of the list were let go where it says. By their ids.
        "land" => {
            let l = list(a)?;
            let Some((m, others)) = l.split_first() else { return Ok(mlua::Value::Nil) };
            let areas = displays::gather(&others.iter().map(displays::Want::area).collect::<Vec<Rect>>());
            let own = displays::land(&areas, m.area(), number(b)? as i32);
            let out = lua.create_table()?;
            for (w, r) in l.iter().zip(std::iter::once(own).chain(areas)) {
                let spot = lua.create_table()?;
                spot.set("x", r.x)?;
                spot.set("y", r.y)?;
                out.set(w.id.as_str(), spot)?;
            }
            return Ok(mlua::Value::Table(out));
        }
        // How these were when they were last on together, by their ids.
        "recall" => {
            let Some(l) = displays::recall(&Vec::<String>::from_lua(a, lua)?) else { return Ok(mlua::Value::Nil) };
            let out = lua.create_table()?;
            for w in l {
                out.set(w.id.clone(), displays::value(&w))?;
            }
            return Ok(mlua::Value::Table(out));
        }
        "keep" => displays::answer(true),
        "back" => displays::answer(false),
        "look" => displays::look(true),
        "names" => ask(Ask::Names),
        "save" => displays::save(None),
        "forget" => displays::save(Some((number(a)? as usize).wrapping_sub(1))),
        "light" | "contrast" | "white" | "wide" => {
            displays::turn_dial(what, &String::from_lua(a, lua)?, number(b)?.round().max(0.0) as u32)
        }
        _ => {
            return Err(mlua::Error::runtime(format!(
                "display {what:?}: use set, land, recall, keep, back, look, names, save, forget, light, contrast, white or wide"
            )));
        }
    }
    Ok(mlua::Value::Nil)
}

fn run(line: &str) {
    let _ = Start::shell(line).vars(crate::helper::environment()).go();
}

/// The last words of a script are what it has to say. False when the same one is still running.
fn task(title: String, line: String, busy: String) -> bool {
    static RUNNING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    {
        let mut r = RUNNING.lock().unwrap();
        if r.contains(&title) {
            crate::notices::say(&title, "This is still under way.");
            return false;
        }
        r.push(title.clone());
    }
    if !busy.is_empty() {
        crate::notices::say(&title, &busy);
    }
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        let c = Start::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &line])
            .vars(crate::helper::environment())
            .flags(CREATE_NO_WINDOW);
        let told = match crate::sources::output(c, std::time::Duration::from_secs(1800)) {
            Ok((out, code)) => {
                let last = out
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or(if code == 0 { "Done." } else { "It did not work." })
                    .to_string();
                if code == 0 { last } else { format!("Failed: {last}") }
            }
            Err(e) => format!("Failed: {e}"),
        };
        RUNNING.lock().unwrap().retain(|r| *r != title);
        crate::notices::say(&title, &told);
    });
    true
}

/// Says whether it is there now.
pub fn copy(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if !crate::clips::open() {
            return false;
        }
        let _ = EmptyClipboard();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(h);
            let _ = SetClipboardData(13, Some(HANDLE(h.0)));
        }
        let _ = CloseClipboard();
    }
    true
}

pub fn paste() -> Option<String> {
    unsafe {
        if !crate::clips::open() {
            return None;
        }
        let text = GetClipboardData(13).ok().and_then(|h| {
            let h = windows::Win32::Foundation::HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let len = (0..GlobalSize(h) / 2).take_while(|i| *p.add(*i) != 0).count();
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            let _ = GlobalUnlock(h);
            Some(s)
        });
        let _ = CloseClipboard();
        text
    }
}

/// Waits until a window has the keyboard, which takes a moment after ours has closed. For threads other than the main one.
fn reach(window: isize) -> bool {
    (0..40).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        crate::wnd::front() == window
    })
}

/// Pastes something copied earlier into a window. Without a window, it only goes to the clipboard.
pub fn paste_into(window: isize, clip: u64) {
    hands::give("paste", move || {
        if crate::clips::put(clip) && window != 0 && reach(window) {
            // Terminals know this chord too.
            let _ = press("shift+insert");
        }
    });
}

/// Types text into a window.
pub fn write_into(window: isize, text: String) {
    hands::give("paste", move || {
        if window == 0 || !reach(window) {
            copy(&text);
            return;
        }
        let key = |c: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wScan: c,
                    dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    dwExtraInfo: keys::OURS,
                    ..Default::default()
                },
            },
        };
        let list: Vec<INPUT> = text.encode_utf16().flat_map(|c| [key(c, false), key(c, true)]).collect();
        unsafe { SendInput(&list, size_of::<INPUT>() as i32) };
    });
}

fn power(what: &str) -> Result<(), String> {
    let line = match what {
        "sleep" => {
            helper::sleep();
            return Ok(());
        }
        "restart" => "shutdown /r /t 0",
        "off" => "shutdown /s /t 0",
        "sign out" => "shutdown /l",
        _ => return Err(format!("power {what:?}: use sleep, restart, off or sign out")),
    };
    run(line);
    Ok(())
}

/// Presses a chord such as `win+shift+s`. Modifiers the user still holds from a shortcut are let go
/// for the moment, so that only the chord arrives.
fn press(chord: &str) -> Result<(), String> {
    // Terminals and nearly everything else know these two for copying and pasting. Explorer does not when files are meant.
    let explorer = || {
        crate::wnd::path(crate::wnd::pid(crate::wnd::front()))
            .is_some_and(|p| p.to_lowercase().ends_with(r"\explorer.exe"))
    };
    let chord = match chord {
        "shift+insert" if explorer() => "ctrl+v",
        "ctrl+insert" if explorer() => "ctrl+c",
        c => c,
    };
    let keys =
        chord.split('+').map(|k| key(k.trim()).ok_or(format!("unknown key {k:?}"))).collect::<Result<Vec<_>, _>>()?;
    let held: Vec<VIRTUAL_KEY> = [VK_LWIN, VK_RWIN, VK_LMENU, VK_RMENU, VK_LCONTROL, VK_RCONTROL, VK_LSHIFT, VK_RSHIFT]
        .into_iter()
        .filter(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
        .collect();
    let input = |vk: VIRTUAL_KEY, up: bool| {
        let extended = matches!(
            vk,
            VK_LEFT
                | VK_RIGHT
                | VK_UP
                | VK_DOWN
                | VK_LWIN
                | VK_RWIN
                | VK_RMENU
                | VK_RCONTROL
                | VK_HOME
                | VK_END
                | VK_PRIOR
                | VK_NEXT
                | VK_INSERT
                | VK_DELETE
                | VK_SNAPSHOT
        );
        let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }
            | if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: keys::OURS, ..Default::default() },
            },
        }
    };
    // A press of nothing around the modifiers keeps Start and menu bars shut.
    let nothing = [input(VIRTUAL_KEY(0xE8), false), input(VIRTUAL_KEY(0xE8), true)];
    let around: &[INPUT] = if held.is_empty() { &[] } else { &nothing };
    let mut list: Vec<INPUT> = around.to_vec();
    list.extend(held.iter().map(|k| input(*k, true)));
    list.extend(keys.iter().map(|k| input(*k, false)).chain(keys.iter().rev().map(|k| input(*k, true))));
    list.extend(held.iter().map(|k| input(*k, false)));
    list.extend_from_slice(around);
    unsafe { SendInput(&list, size_of::<INPUT>() as i32) };
    Ok(())
}

pub fn key(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name.to_ascii_lowercase().as_str() {
        "win" => VK_LWIN,
        "ctrl" => VK_CONTROL,
        "alt" => VK_MENU,
        "shift" => VK_SHIFT,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "enter" => VK_RETURN,
        "esc" => VK_ESCAPE,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "insert" => VK_INSERT,
        "delete" => VK_DELETE,
        "backspace" => VK_BACK,
        "print" => VK_SNAPSHOT,
        "minus" => VK_OEM_MINUS,
        "equal" => VK_OEM_PLUS,
        "comma" => VK_OEM_COMMA,
        "period" => VK_OEM_PERIOD,
        "slash" => VK_OEM_2,
        "grave" => VK_OEM_3,
        "volumeup" => VK_VOLUME_UP,
        "volumedown" => VK_VOLUME_DOWN,
        "volumemute" => VK_VOLUME_MUTE,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
            VIRTUAL_KEY(k.as_bytes()[0].to_ascii_uppercase() as u16)
        }
        k => VIRTUAL_KEY(k.strip_prefix('f')?.parse::<u16>().ok().filter(|n| (1..=24).contains(n))? + 0x6f),
    })
}
