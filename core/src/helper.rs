//! Heavy one-off work runs in a second, short-lived copy of the program: listing apps, reading icons,
//! decoding pictures, indexing files and launching. The shell process never loads the libraries this needs.

use crate::art;
use crate::gfx::Image;
use crate::glass;
use crate::hub::{Note, post};
use crate::rights::{Start, as_user};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Memory::*;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

pub fn cache() -> PathBuf {
    let base = std::env::var_os("TILESHELL_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Tileshell"));
    let _ = std::fs::create_dir_all(&base);
    base
}

/// A copy that works for the shell, with the rights of the desktop.
pub fn me(args: &[&str]) -> Start {
    Start::new(std::env::current_exe().unwrap_or_default())
        .args(args)
        .flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
}

/// A copy that stands in for the shell or watches over it, and has the same rights.
fn equal(args: &[&str]) {
    let mut c = Command::new(std::env::current_exe().unwrap_or_default());
    let _ = c.args(args).creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0).spawn();
}

thread_local! {
    static OPENED: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

/// What was opened since this was last asked.
pub fn opened() -> Option<String> {
    OPENED.take()
}

/// Something is about to come forward because the user asked for it: a program, or whatever else can be opened.
pub fn opens(target: &str) {
    OPENED.set(Some(target.into()));
}

pub fn open(target: &str) {
    opens(target);
    unsafe {
        // Lets the launched app come to the front.
        let _ = AllowSetForegroundWindow(u32::MAX);
    }
    let _ = me(&["open", target]).flags(CREATE_NO_WINDOW).go();
}

/// Ends programs that run as administrator, and starts one `again` when that is not empty. Windows asks the user first.
pub fn end(again: String, pids: Vec<u32>) {
    // Lets the question come to the front.
    let _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    let args: Vec<&str> = ["end", &again].into_iter().chain(pids.iter().map(String::as_str)).collect();
    let _ = me(&args).go();
}

/// What has to run as administrator for that: Windows' own programs, by their whole path, so that the question names them.
fn ending(system: &str, again: &str, pids: &[u32]) -> Option<(String, String)> {
    let list: String = pids.iter().map(|p| format!(" /pid {p}")).collect();
    if again.is_empty() {
        return Some((format!(r"{system}\taskkill.exe"), format!("/f{list}")));
    }
    // Between quotes only these two mean something to the command line.
    if pids.is_empty() || again.contains(['"', '%']) {
        return None;
    }
    let folder = again.rsplit_once('\\')?.0;
    // The wait lets go of what the old one held.
    let line = format!(
        r#""{system}\taskkill.exe" /f{list} & "{system}\ping.exe" -n 2 127.0.0.1 & start "" /d "{folder}" "{again}""#
    );
    Some((format!(r"{system}\cmd.exe"), format!("/d /s /c \"{line}\"")))
}

/// The variables a program would get that Windows itself starts now. The shell's own are from when it was started, and an
/// installer may have added to the path since.
pub fn environment() -> Vec<(String, String)> {
    let mut all = Vec::new();
    unsafe {
        let (mut token, mut block) = (HANDLE::default(), std::ptr::null_mut());
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token).is_err() {
            return all;
        }
        if CreateEnvironmentBlock(&mut block, Some(token), false).is_ok() {
            let mut p = block as *const u16;
            while *p != 0 {
                let n = (0..).take_while(|i| *p.add(*i) != 0).count();
                let line = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                // Those that begin with an equals sign are the folders of each drive.
                all.extend(
                    line.split_once('=').filter(|l| !l.0.is_empty()).map(|(k, v)| (k.to_string(), v.to_string())),
                );
                p = p.add(n + 1);
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        let _ = CloseHandle(token);
    }
    all
}

/// Runs a helper in the background and says so when it is done.
fn later(args: Vec<String>, done: Note) {
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
        me(&args.iter().map(String::as_str).collect::<Vec<_>>()).done();
        post(done);
    });
}

/// Runs a helper and waits for it. For threads of their own only.
pub fn ask(args: &[&str]) -> bool {
    me(args).done()
}

/// Turns monitors on or off, then says what became of it.
pub fn screens(what: Vec<String>, done: String) {
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        let list: Vec<&str> = std::iter::once("screens").chain(what.iter().map(String::as_str)).collect();
        let Ok(mut c) = me(&list).spawn(false, false, true) else { return };
        let mut why = String::new();
        let _ = c.errors.take().map(|mut e| std::io::Read::read_to_string(&mut e, &mut why));
        match c.wait() {
            0 => {
                if !done.is_empty() {
                    crate::notices::say(&done, "");
                }
            }
            _ => crate::notices::say("The monitors stay as they are", why.trim()),
        }
    });
}

/// Writes the pixels of a small version of a picture to a file.
pub fn thumbnail(file: &Path, w: i32, h: i32, to: &Path) -> bool {
    ask(&["decode", &file.to_string_lossy(), &to.to_string_lossy(), &w.to_string(), &h.to_string()])
}

/// Writes a file so that even a power cut leaves either the old one or the new one, whole.
pub fn keep(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let (temp, to) = (cache().join(format!("{name}.new")), cache().join(name));
    as_user(|| {
        let mut f = std::fs::File::create(&temp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(temp, to)
    })?
}

/// Brings the file index up to date in the background, then posts `Indexed`.
pub fn index() {
    later(vec!["index".into(), "quietly".into()], Note::Indexed);
}

/// Rebuilds the app list and its icons, then posts `Prepared`.
pub fn prepare() {
    later(vec!["prepare".into()], Note::Prepared);
}

/// Makes the glass for one picture, or for whatever is on the monitors now. Then posts `Walls`.
pub fn prepare_walls(file: Option<&str>) {
    later(std::iter::once("walls").chain(file).map(String::from).collect(), Note::Walls);
}

pub fn set_wallpapers(files: &[String]) {
    let full = files.iter().map(|f| {
        if Path::new(f).is_absolute() { f.clone() } else { crate::script::asset(f).to_string_lossy().into_owned() }
    });
    later(std::iter::once("wallpaper".to_string()).chain(full).collect(), Note::Walls);
}

pub fn fetch_icon(exe: &str) {
    later(vec!["icon".into(), exe.into()], Note::Icons);
}

/// A small version of a wallpaper, for the map of the monitors, and its size.
pub const DESK: (i32, i32) = (480, 270);

pub fn desk_file(wallpaper: &str) -> PathBuf {
    let changed = std::fs::metadata(wallpaper).and_then(|m| m.modified()).ok();
    cache().join(format!("desk-{:016x}.raw", mark(&(wallpaper, changed))))
}

pub fn fetch_desk(wallpaper: &str) {
    later(
        vec![
            "decode".into(),
            wallpaper.into(),
            desk_file(wallpaper).to_string_lossy().into_owned(),
            DESK.0.to_string(),
            DESK.1.to_string(),
        ],
        Note::Icons,
    );
}

/// Where the icon of a program outside the app list is kept.
pub fn icon_file(exe: &str) -> PathBuf {
    cache().join(format!("icon-{:016x}.raw", mark(&exe.to_lowercase())))
}

pub fn sleep() {
    let _ = me(&["sleep"]).go();
}

/// Which picture hangs on which monitor, as the helper last saw it: the monitor's place, the file, and the monitor as `displays` calls it.
pub fn walls() -> Vec<(i32, i32, String, String)> {
    let text = std::fs::read_to_string(cache().join("walls.tsv")).unwrap_or_default();
    let line = |l: &str| {
        let mut p = l.split('\t');
        Some((
            p.next()?.parse().ok()?,
            p.next()?.parse().ok()?,
            p.next()?.to_string(),
            p.next().unwrap_or_default().to_string(),
        ))
    };
    text.lines().filter_map(line).collect()
}

/// Second process that puts the desktop back if the shell dies without doing so itself.
pub fn guard() {
    equal(&["guard", &std::process::id().to_string()]);
}

/// Has the shell run as administrator, or no longer. A copy that outlives this shell sees to it, and Windows asks the user first.
pub fn admin(on: bool) {
    // Lets the question come to the front.
    let _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        let Ok(mut c) = me(&["admin", if on { "on" } else { "off" }]).spawn(false, false, true) else { return };
        let mut why = String::new();
        let _ = c.errors.take().map(|mut e| std::io::Read::read_to_string(&mut e, &mut why));
        // When all went well, another shell is here by now.
        if c.wait() != 0 {
            crate::notices::say("Tileshell stays as it is", why.trim());
        }
    });
}

/// Starts the shell from the everyday program beside `own`.
pub fn again(own: &Path) {
    let quiet = own.with_file_name("tileshellw.exe");
    let _ = Start::new(if quiet.exists() { &quiet } else { own }).args(["live"]).go();
}

/// The shell ended because the session does.
pub const ENDED: u32 = 4;

/// Waits for the shell to end. After a crash it cleans up and starts the shell again.
fn watch_over(pid: u32) {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return };
        let started = std::time::Instant::now();
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        WaitForSingleObject(p, INFINITE);
        let mut code = 0;
        let _ = GetExitCodeProcess(p, &mut code);
        if code == 0 || code == ENDED && !crate::session::last_to_go() {
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        crate::wnd::release();
        // One that dies at once would only die again, and code 1 means that the user ended it in Task Manager.
        if code == ENDED || code != 1 && started.elapsed().as_secs() > 20 {
            equal(&["live"]);
        }
    }
}

/// Decodes a picture into a square for the shell. Runs on a worker thread.
pub fn picture(key: &str, bytes: &[u8]) -> bool {
    const SIDE: i32 = 104;
    let (from, to) = (cache().join(format!("{key}.src")), cache().join(format!("{key}.raw")));
    let ok = as_user(|| std::fs::write(&from, bytes)).is_ok_and(|w| w.is_ok())
        && ask(&["decode", &from.to_string_lossy(), &to.to_string_lossy(), &SIDE.to_string()]);
    let raw = std::fs::read(&to).unwrap_or_default();
    if !ok || raw.len() != (SIDE * SIDE * 4) as usize {
        return false;
    }
    post(Note::Picture(key.into(), SIDE, words(&raw)));
    true
}

pub fn words(raw: &[u8]) -> Vec<u32> {
    raw.as_chunks().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

pub fn bytes(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|p| p.to_le_bytes()).collect()
}

/// Halves and averages down to exactly `w` x `h`.
pub fn shrink(src: &Image, w: i32, h: i32) -> Image {
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x as f32 * src.w as f32 / w as f32, (x + 1) as f32 * src.w as f32 / w as f32);
            let (y0, y1) = (y as f32 * src.h as f32 / h as f32, (y + 1) as f32 * src.h as f32 / h as f32);
            let (mut sum, mut area) = ([0f32; 4], 0f32);
            for sy in y0 as i32..(y1.ceil() as i32).min(src.h) {
                let fy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0 as i32..(x1.ceil() as i32).min(src.w) {
                    let f = fy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let p = src.px[(sy * src.w + sx) as usize];
                    for (i, s) in sum.iter_mut().enumerate() {
                        *s += (p >> (i * 8) & 255) as f32 * f;
                    }
                    area += f;
                }
            }
            px.push(sum.iter().enumerate().fold(0, |out, (i, s)| out | ((s / area).round() as u32) << (i * 8)));
        }
    }
    Image { w, h, px }
}

fn imaging() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Decodes a file so that it covers `w` x `h`, cropped around the middle.
pub fn cover(file: &Path, w: i32, h: i32) -> Result<Image> {
    unsafe {
        let f = imaging()?;
        let d =
            f.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = d.GetFrame(0)?;
        let (mut fw, mut fh) = (0, 0);
        frame.GetSize(&mut fw, &mut fh)?;
        let k = (w as f64 / fw as f64).max(h as f64 / fh as f64);
        let (sw, sh) = (((fw as f64 * k).round() as i32).max(w), ((fh as f64 * k).round() as i32).max(h));
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&frame, sw as u32, sh as u32, WICBitmapInterpolationModeFant)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(
            &s,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut b = vec![0u8; (w * h * 4) as usize];
        c.CopyPixels(&WICRect { X: (sw - w) / 2, Y: (sh - h) / 2, Width: w, Height: h }, w as u32 * 4, &mut b)?;
        Ok(Image { w, h, px: words(&b) })
    }
}

pub fn write_png(file: &Path, img: &Image) -> Result<()> {
    unsafe {
        let f = imaging()?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(img.w as u32, img.h as u32)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        let b: Vec<u8> = img.px.iter().flat_map(|p| [*p as u8, (*p >> 8) as u8, (*p >> 16) as u8]).collect();
        frame.WritePixels(img.h as u32, img.w as u32 * 3, &b)?;
        frame.Commit()?;
        e.Commit()
    }
}

/// Puts a picture on the clipboard, both as plain pixels and, for programs that know it, as the file it is.
fn copy_picture(file: &Path) -> Result<()> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        imaging()?
            .CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)?
            .GetSize(&mut w, &mut h)?;
        let i = cover(file, w as i32, h as i32)?;
        let head = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: i.w,
            biHeight: i.h,
            biPlanes: 1,
            biBitCount: 32,
            biSizeImage: (i.w * i.h * 4) as u32,
            ..Default::default()
        };
        let mut plain =
            std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<BITMAPINFOHEADER>()).to_vec();
        // Rows go from the bottom up.
        for row in i.px.chunks_exact(i.w as usize).rev() {
            plain.extend(row.iter().flat_map(|p| (p | 0xff000000).to_le_bytes()));
        }
        let png = std::fs::read(file).unwrap_or_default();
        // Another program may just be using it.
        (0..20)
            .find(|_| {
                OpenClipboard(None).is_ok() || {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    false
                }
            })
            .ok_or_else(Error::from_thread)?;
        let put = |format: u32, bytes: &[u8]| -> Result<()> {
            let m = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let p = GlobalLock(m) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(m);
            SetClipboardData(format, Some(HANDLE(m.0))).map(|_| ())
        };
        let mut done = EmptyClipboard();
        if done.is_ok() && png.starts_with(b"\x89PNG") {
            done = put(RegisterClipboardFormatW(w!("PNG")), &png);
        }
        // 8 is the format for plain pixels.
        done = done.and_then(|_| put(8, &plain));
        let _ = CloseClipboard();
        done
    }
}

/// A part of the screen as it was, for `capture`: the rows of a photo, written down a few at a time.
pub fn write_part(photo: HBITMAP, x: i32, y: i32, w: i32, h: i32, file: &Path) -> Result<()> {
    use std::io::Write;
    const ROWS: i32 = 32;
    let bad = |_| Error::from(E_FAIL);
    let mut out = as_user(|| std::fs::File::create(file)).flatten().map_err(bad)?;
    unsafe {
        let (from, to) = (CreateCompatibleDC(None), CreateCompatibleDC(None));
        let head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -ROWS,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = std::ptr::null_mut();
        let strip = CreateDIBSection(None, &head, DIB_RGB_COLORS, &mut px, None, 0)?;
        let old = (SelectObject(from, photo.into()), SelectObject(to, strip.into()));
        let mut done = Ok(());
        for row in (0..h).step_by(ROWS as usize) {
            let n = ROWS.min(h - row);
            done = BitBlt(to, 0, 0, w, n, Some(from), x, y + row, SRCCOPY).and_then(|_| {
                let _ = GdiFlush();
                out.write_all(std::slice::from_raw_parts(px as *const u8, (w * n * 4) as usize)).map_err(bad)
            });
            if done.is_err() {
                break;
            }
        }
        SelectObject(from, old.0);
        SelectObject(to, old.1);
        let _ = DeleteObject(strip.into());
        let _ = (DeleteDC(from), DeleteDC(to));
        done
    }
}

/// `part` is a file of `write_part`; without it, the screen is taken as it is now.
fn capture(x: i32, y: i32, w: i32, h: i32, part: Option<&Path>) -> Result<()> {
    let image = if let Some(file) = part {
        let raw = std::fs::read(file).unwrap_or_default();
        let _ = std::fs::remove_file(file);
        if raw.len() != (w * h * 4) as usize {
            return Err(E_FAIL.into());
        }
        Image { w, h, px: raw.as_chunks().0.iter().map(|c| u32::from_le_bytes(*c) | 0xff000000).collect() }
    } else {
        unsafe {
            let screen = GetDC(None);
            let (dc, bmp) = (CreateCompatibleDC(Some(screen)), CreateCompatibleBitmap(screen, w, h));
            let old = SelectObject(dc, bmp.into());
            let done = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            done?;
            let mut i = bitmap(bmp).ok_or_else(Error::from_thread)?;
            i.px.iter_mut().for_each(|p| *p |= 0xff000000);
            i
        }
    };
    let dir = crate::shots::folder();
    let _ = std::fs::create_dir_all(&dir);
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let file = dir.join(format!(
        "Screenshot {:04}-{:02}-{:02} {:02}{:02}{:02}.png",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    ));
    write_png(&file, &image)?;
    copy_picture(&file)
}

/// Takes the picture on the clipboard: whole into one file, small into another, and its size into a third.
fn take_picture(file: &Path, small: &Path, w: i32, h: i32) -> Result<()> {
    let image = unsafe {
        (0..20)
            .find(|_| {
                OpenClipboard(None).is_ok() || {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    false
                }
            })
            .ok_or_else(Error::from_thread)?;
        // 2 is the format of a finished bitmap, which Windows makes from whatever there is.
        let own = GetClipboardData(2).and_then(|b| {
            windows::Win32::UI::WindowsAndMessaging::CopyImage(
                b,
                windows::Win32::UI::WindowsAndMessaging::IMAGE_BITMAP,
                0,
                0,
                Default::default(),
            )
        });
        let _ = CloseClipboard();
        bitmap(HBITMAP(own?.0)).ok_or_else(Error::from_thread)?
    };
    write_png(file, &image)?;
    let less = cover(file, w, h)?;
    std::fs::write(small, bytes(&less.px)).map_err(|_| Error::from_thread())?;
    std::fs::write(small.with_extension("size"), format!("{} {}", image.w, image.h)).map_err(|_| Error::from_thread())
}

pub fn take(p: PWSTR) -> String {
    let s = unsafe { p.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

pub fn icon(item: &IShellItem, side: i32) -> Option<Image> {
    unsafe {
        let f: IShellItemImageFactory = item.cast().ok()?;
        let mut sizes = [96, 64, 48, 32]
            .iter()
            .filter_map(|size| bitmap(f.GetImage(SIZE { cx: *size, cy: *size }, SIIGBF_ICONONLY).ok()?));
        let first = sizes.next()?;
        let best = if framed(&first) { sizes.find(|i| !framed(i)).unwrap_or(first) } else { first };
        Some(shrink(&best, side, side))
    }
}

/// Windows draws a thin frame around icons it has only in small sizes.
fn framed(i: &Image) -> bool {
    let alpha = |x: i32, y: i32| i.px[(y * i.w + x) as usize] >> 24;
    let (mid, end) = (i.w / 2, i.w - 1);
    [(0, 0), (end, end), (mid, 0), (0, mid), (end, mid)].iter().all(|(x, y)| alpha(*x, *y) > 0)
        && alpha(mid, 3) == 0
        && alpha(3, mid) == 0
}

fn bitmap(bmp: HBITMAP) -> Option<Image> {
    unsafe {
        let mut info = BITMAP::default();
        GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut head = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u32; (w * h) as usize];
        let dc = CreateCompatibleDC(None);
        let got = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bmp.into());
        if got == 0 || w == 0 {
            return None;
        }
        if px.iter().all(|p| p >> 24 == 0) {
            px.iter_mut().for_each(|p| *p |= 0xff000000);
        }
        // Some icons come with plain rather than premultiplied colour; a channel above alpha gives them away.
        if px.iter().any(|p| (0..3).any(|c| p >> (c * 8) & 255 > p >> 24)) {
            for p in &mut px {
                let a = *p >> 24;
                *p = a << 24 | (0..3).fold(0, |out, c| out | (((*p >> (c * 8) & 255) * a + 127) / 255) << (c * 8));
            }
        }
        Some(Image { w, h, px })
    }
}

/// Opens whatever search and the dock can point at.
fn start(target: &str) -> Result<()> {
    unsafe {
        // One page of Windows' settings, and the place on it.
        if let Some(place) = target.strip_prefix("settings:") {
            let app: IApplicationActivationManager =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            let (page, spot) = place.split_once('|').unwrap_or((place, ""));
            let words = if spot.is_empty() { format!("page={page}") } else { format!("page={page}&target={spot}") };
            return app
                .ActivateApplication(
                    w!("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"),
                    &HSTRING::from(words),
                    AO_NONE,
                )
                .map(|_| ());
        }
        let mut e = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // A task of the Control Panel has no path, only a place in the shell.
        if target.starts_with("::{") {
            let item = crate::apps::task(target).ok_or(Error::from(E_INVALIDARG))?;
            let id = SHGetIDListFromObject(&item)?;
            e.fMask |= SEE_MASK_IDLIST;
            e.lpIDList = id.cast();
            return ShellExecuteExW(&mut e);
        }
        let (target, verb) = target.strip_prefix("admin:").map_or((target, None), |t| (t, Some(w!("runas"))));
        let (file, rest) = if let Some(path) = target.strip_prefix("reveal:") {
            ("explorer.exe".to_string(), format!("/select,\"{path}\""))
        } else if let Some(path) = target.strip_prefix("folder:") {
            // In a window of its own rather than in a tab of another.
            ("explorer.exe".to_string(), format!("/n,\"{path}\""))
        } else {
            (target.to_string(), String::new())
        };
        // Many games look for their files in the folder they are started from.
        let from =
            Path::new(&file).parent().filter(|_| file.get(1..3) == Some(r":\")).map(HSTRING::from).unwrap_or_default();
        let (file, rest) = (HSTRING::from(file), HSTRING::from(rest));
        (e.lpFile, e.lpParameters) = (PCWSTR(file.as_ptr()), PCWSTR(rest.as_ptr()));
        if !from.is_empty() {
            e.lpDirectory = PCWSTR(from.as_ptr());
        }
        if let Some(v) = verb {
            e.lpVerb = v;
        }
        ShellExecuteExW(&mut e)
    }
}

/// Entry point for the helper process; `None` when the arguments are not for it.
pub fn main(args: &[String]) -> Option<i32> {
    let ok = |r: Result<()>| {
        Some(if let Err(e) = r {
            eprintln!("{e}");
            1
        } else {
            0
        })
    };
    let a = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
    unsafe {
        match a(0) {
            "open" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                environment().into_iter().for_each(|(k, v)| std::env::set_var(k, v));
                ok(start(a(1)))
            }
            "start" => Some(crate::rights::start(a(1), a(2).parse().unwrap_or(0))),
            "rights" => {
                println!("{} {}", if crate::rights::plain() { "plain" } else { "more" }, a(1).len());
                Some(0)
            }
            "end" => {
                let mut pids: Vec<u32> = args[2..].iter().filter_map(|p| p.parse().ok()).collect();
                pids.extend(crate::sources::kin(&pids));
                let mut system = [0u16; 260];
                let n = GetSystemDirectoryW(Some(&mut system)) as usize;
                let Some((file, words)) = ending(&String::from_utf16_lossy(&system[..n]), a(1), &pids) else {
                    return Some(1);
                };
                let (file, words) = (HSTRING::from(file), HSTRING::from(words));
                ok(ShellExecuteExW(&mut SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_NOASYNC,
                    nShow: SW_HIDE.0,
                    lpVerb: w!("runas"),
                    lpFile: PCWSTR(file.as_ptr()),
                    lpParameters: PCWSTR(words.as_ptr()),
                    ..Default::default()
                }))
            }
            "decode" => {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let side = a(3).parse().unwrap_or(104);
                ok(cover(Path::new(a(1)), side, a(4).parse().unwrap_or(side))
                    .and_then(|i| std::fs::write(a(2), bytes(&i.px)).map_err(|_| Error::from_thread())))
            }
            "prepare" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                ok(crate::apps::prepare())
            }
            "walls" | "wallpaper" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let mut result = Ok(());
                if a(0) == "wallpaper" {
                    result = crate::wnd::set_wallpapers(&args[1..]);
                }
                let mut files: Vec<String> = args[1..].to_vec();
                if a(0) == "walls" && files.is_empty() {
                    crate::wnd::mend_wallpapers();
                }
                if a(0) == "wallpaper" || files.is_empty() {
                    let now = crate::wnd::wallpapers();
                    let _ = std::fs::write(
                        cache().join("walls.tsv"),
                        now.iter()
                            .map(|(r, p, m)| format!("{}\t{}\t{p}\t{}\n", r.x, r.y, crate::displays::short(m)))
                            .collect::<String>(),
                    );
                    files = now.into_iter().map(|w| w.1).collect();
                }
                for f in files.iter().filter(|f| !map(f).exists()) {
                    if let Ok(i) = cover(Path::new(f), glass::MAP_W as i32, glass::MAP_H as i32) {
                        let _ = std::fs::write(map(f), glass::prepare(&bytes(&i.px)));
                    }
                }
                ok(result)
            }
            "icon" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let read = || -> Result<()> {
                    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(a(1)), None)?;
                    let i = icon(&item, art::FULL).ok_or_else(Error::from_thread)?;
                    std::fs::write(icon_file(a(1)), bytes(&i.px)).map_err(|_| Error::from_thread())
                };
                ok(read())
            }
            "index" => {
                // One at a time.
                let _one = CreateMutexW(None, false, w!("TileshellIndex"));
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    return Some(0);
                }
                let loud = a(1) != "quietly";
                if !loud {
                    // Behind everything else, on the processor and on the disk.
                    let _ = SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN);
                }
                Some(!crate::index::update(a(1) == "--rebuild", loud) as i32)
            }
            "copy-picture" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                ok(copy_picture(Path::new(a(1))))
            }
            // Which monitors are on: `screens`, `screens only <name>`, `screens all`.
            "screens" => {
                let done = match a(1) {
                    "only" => crate::displays::only(&args[2..].join(" ")),
                    "all" => crate::displays::all(),
                    _ => Ok(()),
                };
                if let Err(e) = done {
                    eprintln!("{e}");
                    return Some(1);
                }
                for d in crate::displays::read().iter().filter(|d| d.on) {
                    println!("{}  {} x {}  {:.0} Hz", d.name, d.w, d.h, d.hz);
                }
                Some(0)
            }
            "displays" => Some(crate::displays::session(a(1).parse().unwrap_or(0), a(2))),
            "capture" => {
                // Pixels, not the scaled ones Windows would make up for a program that knows nothing of scaling.
                let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
                    windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                );
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let n = |i: usize| a(i).parse::<i32>().unwrap_or(0);
                ok(capture(n(1), n(2), n(3), n(4), args.get(5).map(Path::new)))
            }
            "take-picture" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                ok(take_picture(
                    Path::new(a(1)),
                    Path::new(a(2)),
                    a(3).parse().unwrap_or(116),
                    a(4).parse().unwrap_or(72),
                ))
            }
            "recycle" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let from: Vec<u16> = a(1).encode_utf16().chain([0, 0]).collect();
                let flags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16;
                Some(SHFileOperationW(&mut SHFILEOPSTRUCTW {
                    wFunc: FO_DELETE,
                    pFrom: PCWSTR(from.as_ptr()),
                    fFlags: flags,
                    ..Default::default()
                }))
            }
            "sleep" => {
                let _ = SetSuspendState(0, 0, 0);
                Some(0)
            }
            "guard" => {
                watch_over(a(1).parse().unwrap_or(0));
                Some(0)
            }
            "restore" => {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                crate::wnd::release();
                Some(0)
            }
            _ => None,
        }
    }
}

type Error = windows::core::Error;

/// Where the glass map of one version of one wallpaper is kept.
pub fn map(wallpaper: &str) -> PathBuf {
    let changed = std::fs::metadata(wallpaper).and_then(|m| m.modified()).ok();
    cache().join(format!("glass-{:016x}.bin", mark(&(wallpaper, changed))))
}

pub fn mark(v: &impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_as_administrator_is_ended_by_windows_own_programs() {
        let (file, words) = ending(r"C:\Windows\system32", "", &[12, 34]).unwrap();
        assert_eq!((file.as_str(), words.as_str()), (r"C:\Windows\system32\taskkill.exe", "/f /pid 12 /pid 34"));
        let (file, words) = ending(r"C:\Windows\system32", r"C:\Some App\it & more.exe", &[12]).unwrap();
        assert_eq!(file, r"C:\Windows\system32\cmd.exe");
        assert!(words.ends_with(r#"& start "" /d "C:\Some App" "C:\Some App\it & more.exe"""#), "{words}");
        // A name that would mean something else to the command line is not passed on.
        assert!(ending("", r"C:\%TEMP%\a.exe", &[1]).is_none());
        assert!(ending("", "C:\\a\" & b.exe", &[1]).is_none());
    }
}
