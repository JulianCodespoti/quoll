//! Shortcuts. A keyboard hook on a thread of its own looks each key up in a sorted list, so a slow
//! moment in the shell never delays typing. The mouse is watched only while Super is held.

use crate::act;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells the main thread which shortcut was pressed.
pub const WM_CHORD: u32 = WM_APP + 3;
/// The mouse button that moves or sizes a window was released.
pub const LET_GO: usize = usize::MAX;
/// Super went down: a shortcut is likely to follow. And it went up again.
pub const READY: usize = usize::MAX - 1;
pub const REST: usize = usize::MAX - 2;
/// Set while the Windows key is down and nothing else has been pressed.
static ALONE: AtomicBool = AtomicBool::new(false);
/// Marks keys we press ourselves.
pub const OURS: usize = 0x67726170;

pub const SUPER: u32 = 1 << 16;
pub const ALT: u32 = 1 << 17;
pub const CTRL: u32 = 1 << 18;
pub const SHIFT: u32 = 1 << 19;
// The mouse, in the numbers no key uses.
const LEFT: u32 = 0x101;
const RIGHT: u32 = 0x102;
const MIDDLE: u32 = 0x103;
const WHEEL_UP: u32 = 0x104;
const WHEEL_DOWN: u32 = 0x105;

static TABLE: RwLock<Vec<(u32, u32)>> = RwLock::new(Vec::new());
static HOST: AtomicIsize = AtomicIsize::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
static MOUSE: AtomicIsize = AtomicIsize::new(0);
/// The mouse button whose release is ours too, as the message that announces it.
static HELD: AtomicU32 = AtomicU32::new(0);
/// When a shortcut's key last came down.
static LAST: AtomicU32 = AtomicU32::new(0);
/// Keys whose press we kept, so that their release is kept as well.
static KEPT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Whether Alt stands in for the Windows key.
static SWAPPED: AtomicBool = AtomicBool::new(false);
/// A game has the whole screen and the mouse.
static GAME: AtomicBool = AtomicBool::new(false);

pub fn alt_is_super() -> bool {
    SWAPPED.load(Relaxed)
}

/// While a game is in front, Super with a mouse button belongs to the game.
/// A game is in use, on the whole screen or not.
static PLAY: AtomicBool = AtomicBool::new(false);

/// Games have uses of their own for Alt and a letter, and closing one that way would be a shame. Workspaces, Tab, Escape and
/// everything with the Windows key still lead out of it.
pub fn play(on: bool) {
    PLAY.store(on, Relaxed);
}

fn for_the_game(vk: VIRTUAL_KEY, mods: u32) -> bool {
    let (alt, win) = if SWAPPED.load(Relaxed) { (SUPER, ALT) } else { (ALT, SUPER) };
    let way_out = matches!(vk, VK_TAB | VK_ESCAPE) || (VK_0.0..=VK_9.0).contains(&vk.0);
    PLAY.load(Relaxed) && mods & alt != 0 && mods & win == 0 && !way_out
}

pub fn game(on: bool) {
    GAME.store(on, Relaxed);
}

/// Reads a chord such as `super+shift+left`.
pub fn parse(chord: &str) -> Result<u32, String> {
    let mut code = 0;
    for part in chord.split('+').map(|p| p.trim().to_lowercase()) {
        code |= match part.as_str() {
            "super" => SUPER,
            "alt" => ALT,
            "ctrl" => CTRL,
            "shift" => SHIFT,
            "mouse1" => LEFT,
            "mouse2" => RIGHT,
            "mouse3" => MIDDLE,
            "wheelup" => WHEEL_UP,
            "wheeldown" => WHEEL_DOWN,
            k => act::key(k).ok_or(format!("unknown key \"{k}\" in \"{chord}\""))?.0 as u32,
        };
    }
    if code & 0xffff == 0 { Err(format!("\"{chord}\" has no key besides modifiers")) } else { Ok(code) }
}

/// Set in the number of a shortcut that goes on while its key is held. The others happen once: a window closed by a
/// key that is held a little too long must not take the next one along.
pub const GOES_ON: u32 = 1 << 20;

/// Replaces all shortcuts: pairs of a chord and the number to report.
pub fn set(mut list: Vec<(u32, u32)>, alt_is_super: bool) {
    list.sort();
    SWAPPED.store(alt_is_super, Relaxed);
    *TABLE.write().unwrap() = list;
}

pub fn start(host: HWND) {
    HOST.store(host.0 as isize, Relaxed);
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0) else {
            eprintln!("shortcuts: Windows refused the keyboard hook");
            return;
        };
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(hook);
        watch_mouse(false);
    });
}

pub fn stop() {
    let _ = unsafe { PostThreadMessageW(THREAD.load(Relaxed), WM_QUIT, WPARAM(0), LPARAM(0)) };
}

/// Windows' fine clock.
pub fn now() -> i64 {
    let mut t = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut t) };
    t
}

/// Milliseconds since a moment of that clock.
pub fn since(t: i64) -> f32 {
    let mut hz = 1;
    let _ = unsafe { QueryPerformanceFrequency(&mut hz) };
    (now() - t) as f32 * 1000.0 / hz as f32
}

fn held(vk: VIRTUAL_KEY) -> bool {
    (unsafe { GetAsyncKeyState(vk.0 as i32) }) < 0
}

/// On many keyboards the right Alt key is AltGr and writes characters: @ and € on a German one. Windows then presses a Ctrl key that
/// nobody has touched along with it, and marks that one.
static ALT_GR: AtomicBool = AtomicBool::new(false);
const UNTOUCHED_CTRL: u32 = 0x21d;

fn modifiers() -> u32 {
    let win = held(VK_LWIN) || held(VK_RWIN);
    chord(win, held(VK_MENU), held(VK_CONTROL), held(VK_SHIFT), ALT_GR.load(Relaxed))
}

fn chord(win: bool, alt: bool, ctrl: bool, shift: bool, alt_gr: bool) -> u32 {
    // What AltGr writes is no shortcut.
    let (alt, ctrl) = (alt && !alt_gr, ctrl && !alt_gr);
    let (sup, alt) = if SWAPPED.load(Relaxed) { (alt, win) } else { (win, alt) };
    [(sup, SUPER), (alt, ALT), (ctrl, CTRL), (shift, SHIFT)].iter().filter(|m| m.0).map(|m| m.1).sum()
}

fn find(code: u32) -> Option<u32> {
    look_up(code).map(|n| n & !GOES_ON)
}

/// Chords with the Windows key that Windows may keep. Any other that is not a shortcut of ours does nothing: Windows answers most of
/// them with something of its own, down to hiding every window.
static LEAVE: RwLock<Vec<u32>> = RwLock::new(Vec::new());

pub fn leave(list: Vec<u32>) {
    *LEAVE.write().unwrap() = list;
}

fn silent(vk: VIRTUAL_KEY, mods: u32) -> bool {
    let win = if SWAPPED.load(Relaxed) { ALT } else { SUPER };
    // Modifiers, and the keys for sound and media, go their own way.
    let plain = !matches!(vk.0, 0x10..=0x12 | 0x5b..=0x5c | 0xa0..=0xb7 | 0xe5..=0xff);
    plain && mods & win != 0 && !LEAVE.read().is_ok_and(|l| l.contains(&(vk.0 as u32 | mods)))
}

fn look_up(code: u32) -> Option<u32> {
    let t = TABLE.read().ok()?;
    t.binary_search_by_key(&code, |e| e.0).ok().map(|i| t[i].1)
}

fn tell(n: usize) {
    // The moment goes along, so that the shell knows how long it took to answer.
    let _ =
        unsafe { PostMessageW(Some(HWND(HOST.load(Relaxed) as *mut _)), WM_CHORD, WPARAM(n), LPARAM(now() as isize)) };
}

/// The Windows key was tapped on its own. Its release is replayed behind a key without a meaning, so that
/// the Start menu stays shut.
fn replay_release(vk: VIRTUAL_KEY) {
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } },
    };
    let nothing = VIRTUAL_KEY(0xE8);
    unsafe {
        SendInput(
            &[
                key(nothing, KEYBD_EVENT_FLAGS(0)),
                key(nothing, KEYEVENTF_KEYUP),
                key(vk, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
            ],
            size_of::<INPUT>() as i32,
        )
    };
}

/// Windows opens the Start menu, or a program its menu bar, when Win or Alt goes up with nothing
/// pressed in between. An unassigned key makes sure something was.
fn mask() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, dwExtraInfo: OURS, ..Default::default() },
        },
    };
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

/// Windows lets a program change the foreground only right after input. This is one that means nothing to anybody.
pub fn nudge() {
    let key = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xE8),
                dwFlags: KEYEVENTF_KEYUP,
                dwExtraInfo: OURS,
                ..Default::default()
            },
        },
    };
    unsafe { SendInput(&[key], size_of::<INPUT>() as i32) };
}

/// Where the pointer was when a button of a shortcut went down or up last. A quick hand is elsewhere by now.
static PLACE: AtomicU64 = AtomicU64::new(0);

pub fn place() -> (i32, i32) {
    let p = PLACE.load(Relaxed);
    ((p >> 32) as u32 as i32, p as u32 as i32)
}

fn watch_mouse(on: bool) {
    let now = MOUSE.load(Relaxed);
    unsafe {
        if on && now == 0 {
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0) {
                MOUSE.store(h.0 as isize, Relaxed);
            }
        } else if !on && now != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(now as *mut _));
            MOUSE.store(0, Relaxed);
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let next = || CallNextHookEx(None, code, wp, lp);
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        if code != HC_ACTION as i32 || k.dwExtraInfo == OURS || k.vkCode > 255 {
            return next();
        }
        let vk = VIRTUAL_KEY(k.vkCode as u16);
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if vk == VK_LCONTROL && k.scanCode == UNTOUCHED_CTRL {
            ALT_GR.store(down, Relaxed);
        }
        if matches!(vk, VK_LWIN | VK_RWIN) {
            // A held key repeats; only its first press starts a tap.
            if down && !held(vk) {
                ALONE.store(modifiers() == 0, Relaxed);
            } else if !down && ALONE.swap(false, Relaxed) {
                if let Some(n) = find(VK_LWIN.0 as u32) {
                    if !SWAPPED.load(Relaxed) && HELD.load(Relaxed) == 0 {
                        watch_mouse(false);
                    }
                    replay_release(vk);
                    tell(n as usize);
                    return LRESULT(1);
                }
            }
            // Its press alone means nothing yet.
            if SWAPPED.load(Relaxed) {
                return next();
            }
        } else if down {
            ALONE.store(false, Relaxed);
        }
        let is_super = if SWAPPED.load(Relaxed) {
            matches!(vk, VK_MENU | VK_LMENU | VK_RMENU) && !(vk == VK_RMENU && ALT_GR.load(Relaxed))
        } else {
            matches!(vk, VK_LWIN | VK_RWIN)
        };
        if is_super {
            // It repeats while it is held.
            if down != held(vk) && !GAME.load(Relaxed) {
                tell(if down { READY } else { REST });
            }
            if down {
                watch_mouse(true);
            } else if HELD.load(Relaxed) == 0 {
                watch_mouse(false);
            }
            return next();
        }
        let (word, bit) = (&KEPT[k.vkCode as usize / 64], 1u64 << (k.vkCode % 64));
        if !down {
            if word.fetch_and(!bit, Relaxed) & bit != 0 {
                next();
                return LRESULT(1);
            }
            return next();
        }
        let mods = modifiers();
        if for_the_game(vk, mods) {
            return next();
        }
        match look_up(k.vkCode | mods) {
            Some(n) => {
                if mods & (SUPER | ALT) != 0 && word.load(Relaxed) & bit == 0 {
                    mask();
                }
                // Windows does not count a key as down that never gets past here, so the shell remembers it. A held key comes
                // again within a second at the slowest; one whose release was missed, as over the lock screen, is new.
                let again = word.fetch_or(bit, Relaxed) & bit != 0;
                let soon = k.time.wrapping_sub(LAST.swap(k.time, Relaxed)) < 1100;
                if !(again && soon) || n & GOES_ON != 0 {
                    tell((n & !GOES_ON) as usize);
                }
                // Other programs' hooks still see the key.
                next();
                LRESULT(1)
            }
            None if silent(vk, mods) => {
                if word.fetch_or(bit, Relaxed) & bit == 0 {
                    mask();
                }
                next();
                LRESULT(1)
            }
            None => next(),
        }
    }
}

unsafe extern "system" fn mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let next = || CallNextHookEx(None, code, wp, lp);
        let m = wp.0 as u32;
        if code != HC_ACTION as i32 || m == WM_MOUSEMOVE || GAME.load(Relaxed) {
            return next();
        }
        let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
        if m == HELD.load(Relaxed) {
            HELD.store(0, Relaxed);
            PLACE.store((info.pt.x as u32 as u64) << 32 | info.pt.y as u32 as u64, Relaxed);
            tell(LET_GO);
            if modifiers() & SUPER == 0 {
                watch_mouse(false);
            }
            return LRESULT(1);
        }
        let (button, up) = match m {
            WM_LBUTTONDOWN => (LEFT, WM_LBUTTONUP),
            WM_RBUTTONDOWN => (RIGHT, WM_RBUTTONUP),
            WM_MBUTTONDOWN => (MIDDLE, WM_MBUTTONUP),
            WM_MOUSEWHEEL if (info.mouseData >> 16) as i16 > 0 => (WHEEL_UP, 0),
            WM_MOUSEWHEEL => (WHEEL_DOWN, 0),
            _ => return next(),
        };
        ALONE.store(false, Relaxed);
        match find(button | modifiers()) {
            Some(n) => {
                mask();
                if up != 0 {
                    HELD.store(up, Relaxed);
                    PLACE.store((info.pt.x as u32 as u64) << 32 | info.pt.y as u32 as u64, Relaxed);
                }
                tell(n as usize);
                LRESULT(1)
            }
            None => next(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_alt_gr_writes_is_no_shortcut() {
        // Alt and Ctrl are both down for Windows when somebody writes € with AltGr and E.
        assert_eq!(chord(false, true, true, false, true), 0);
        assert_eq!(chord(false, true, true, true, true), SHIFT);
        assert_eq!(chord(false, true, true, false, false) & CTRL, CTRL);
    }

    #[test]
    fn windows_gets_only_what_is_left_to_it() {
        SWAPPED.store(true, Relaxed);
        leave(vec![parse("alt+l").unwrap()]);
        assert!(silent(VK_C, ALT) && silent(VK_OEM_COMMA, ALT) && silent(VK_RETURN, ALT | CTRL));
        assert!(
            !silent(VK_L, ALT)
                && !silent(VK_C, SUPER)
                && !silent(VK_C, 0)
                && !silent(VK_LCONTROL, ALT)
                && !silent(VK_VOLUME_UP, ALT)
        );
        SWAPPED.store(false, Relaxed);
    }

    #[test]
    fn a_game_keeps_alt_and_a_letter() {
        SWAPPED.store(true, Relaxed);
        play(true);
        assert!(for_the_game(VK_W, SUPER) && for_the_game(VK_RETURN, SUPER) && for_the_game(VK_Q, SUPER | SHIFT));
        assert!(
            !for_the_game(VK_1, SUPER)
                && !for_the_game(VK_TAB, SUPER)
                && !for_the_game(VK_ESCAPE, SUPER)
                && !for_the_game(VK_S, ALT)
        );
        play(false);
        assert!(!for_the_game(VK_W, SUPER));
        SWAPPED.store(false, Relaxed);
    }

    #[test]
    fn chords_are_read_in_any_order_and_mistakes_are_named() {
        assert_eq!(parse("super+shift+left"), parse("Shift + Super + LEFT"));
        assert_eq!(parse("super+1").unwrap(), SUPER | b'1' as u32);
        assert_eq!(parse("super+mouse1").unwrap(), SUPER | LEFT);
        assert_ne!(parse("super+minus"), parse("super+equal"));
        assert!(parse("super+nonsense").unwrap_err().contains("nonsense"));
        assert!(parse("super+shift").is_err());
        // The Windows key by itself is a key like any other.
        assert_eq!(parse("win").unwrap(), VK_LWIN.0 as u32);
    }

    #[test]
    fn lookups_match_the_whole_chord() {
        set(
            vec![(parse("super+f").unwrap(), 1), (parse("super+shift+f").unwrap(), 2), (parse("alt+tab").unwrap(), 3)],
            false,
        );
        assert_eq!(find(parse("super+f").unwrap()), Some(1));
        assert_eq!(find(parse("super+shift+f").unwrap()), Some(2));
        assert_eq!(find(parse("super+ctrl+f").unwrap()), None);
        assert_eq!(find(b'F' as u32), None);
        set(vec![(parse("volumeup").unwrap(), 4 | GOES_ON)], false);
        assert_eq!(find(parse("volumeup").unwrap()), Some(4));
    }
}
