//! The shell as administrator: `tileshell admin on` and `off`. Windows asks once. A copy of the program then lies where only
//! administrators can change it, and a task of Windows starts that copy at logon, without asking again. Nothing else could be
//! trusted with those rights: any program may write to the folder the shell was installed in.

use crate::rights;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BSTR, HRESULT, HSTRING, PCWSTR, PWSTR, Result, w};

const NAME: &str = "Tileshell";
/// Notes where the copy came from.
const FROM: &str = "from.txt";
const UNPROVEN: HRESULT = ERROR_PRIVILEGE_NOT_HELD.to_hresult();
/// What goes along with the program.
const PARTS: [&str; 7] = ["shell", "docs", "prompts", "README.md", "LICENSE", "THIRD_PARTY_NOTICES.md", "CHANGELOG.md"];

/// Where the copy lies. Windows says where; a variable could have been changed by anyone.
pub fn folder() -> Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
        let folder = PathBuf::from(p.to_string().unwrap_or_default()).join(NAME);
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(folder)
    }
}

/// The program that the copy was made from; this one when it is no copy. The copy itself cannot be removed or renewed by itself.
pub fn origin() -> PathBuf {
    let own = std::env::current_exe().unwrap_or_default();
    if folder().is_ok_and(|f| own.parent() == Some(&f)) {
        let from = std::fs::read_to_string(own.with_file_name(FROM)).unwrap_or_default();
        let exe = Path::new(from.trim()).join("tileshell.exe");
        if exe.exists() {
            return exe;
        }
    }
    own
}

/// Who this is, as Windows writes it down.
fn user() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // Room for the longest there is, at an address that suits it.
        let (mut b, mut n) = ([0u64; 16], 0);
        let got = GetTokenInformation(token, TokenUser, Some(b.as_mut_ptr().cast()), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(token);
        got?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut text)?;
        let out = text.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(out)
    }
}

fn tasks() -> Result<ITaskFolder> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}

/// Whether the shell is set to run as administrator.
pub fn on() -> bool {
    tasks().and_then(|t| unsafe { t.GetTask(&BSTR::from(NAME)) }).is_ok()
}

/// Has Windows start the shell as administrator, where it is set to. False when it is not, or did not come up.
pub fn start(up: impl Fn() -> bool) -> bool {
    let asked = tasks()
        .and_then(|t| unsafe { t.GetTask(&BSTR::from(NAME)) })
        .and_then(|t| unsafe { t.Run(&VARIANT::default()) });
    let since = Instant::now();
    while asked.is_ok() && since.elapsed() < Duration::from_secs(15) {
        if up() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Asks the user's permission to do `what`, and has it done.
pub fn request(what: &str) -> std::result::Result<(), String> {
    let own = origin();
    let words = HSTRING::from(format!("admin {what} {}", user().map_err(|e| e.message())?));
    let file = HSTRING::from(own.as_path());
    let mut e = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        nShow: SW_HIDE.0,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut e).map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() { "Nothing was changed.".into() } else { e.message() }
        })?;
        let mut code = 0;
        WaitForSingleObject(e.hProcess, INFINITE);
        let _ = GetExitCodeProcess(e.hProcess, &mut code);
        let _ = CloseHandle(e.hProcess);
        match code {
            0 => Ok(()),
            _ if code as i32 == UNPROVEN.0 => {
                Err("What the shell opens would run as administrator too, so this was not switched on.".into())
            }
            1 => Err("It has to be your own account that Windows gives permission to.".into()),
            _ => Err(windows::core::Error::from(HRESULT(code as i32)).message()),
        }
    }
}

/// The part that needs the permission. Returns the code for whoever asked.
pub fn perform(what: &str, who: &str) -> i32 {
    if !rights::raised() || !user().is_ok_and(|u| u == who) {
        return 1;
    }
    let done = match what {
        "on" => copy().and_then(|exe| {
            if rights::proven(&exe.with_file_name("tileshell.exe")) {
                register(&exe, who)
            } else {
                Err(UNPROVEN.into())
            }
        }),
        "off" => remove(),
        _ => Err(E_INVALIDARG.into()),
    };
    done.map_or_else(|e| e.code().0, |_| 0)
}

fn copy() -> Result<PathBuf> {
    let own = std::env::current_exe().map_err(io)?;
    let from = own.parent().ok_or(E_FAIL)?;
    let to = folder()?;
    if from == to {
        return Err(ERROR_ALREADY_EXISTS.to_hresult().into());
    }
    // Something else of that name is left alone.
    if std::fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) && !to.join("tileshell.exe").exists() {
        return Err(ERROR_DIR_NOT_EMPTY.to_hresult().into());
    }
    std::fs::create_dir_all(&to).map_err(io)?;
    for old in std::fs::read_dir(&to).map_err(io)?.flatten().map(|e| e.path()) {
        if old.extension().is_some_and(|x| x == "old") {
            let _ = std::fs::remove_file(old);
        }
    }
    for exe in ["tileshell.exe", "tileshellw.exe"] {
        let (source, place) = (from.join(exe), to.join(exe));
        let source = if source.exists() { source } else { own.clone() };
        if place.exists() {
            aside(&place)?;
        }
        std::fs::copy(source, place).map_err(io)?;
    }
    for part in PARTS {
        let (source, place) = (from.join(part), to.join(part));
        if place.is_dir() {
            std::fs::remove_dir_all(&place).map_err(io)?;
        }
        if source.exists() {
            tree(&source, &place).map_err(io)?;
        }
    }
    if !to.join("shell/layout.lua").exists() {
        return Err(ERROR_FILE_NOT_FOUND.to_hresult().into());
    }
    std::fs::write(to.join(FROM), from.to_string_lossy().as_bytes()).map_err(io)?;
    Ok(to.join("tileshellw.exe"))
}

/// Moves a program out of the way. One that runs keeps its file, which can be renamed but not deleted before it ends.
fn aside(exe: &Path) -> Result<PathBuf> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let old = exe.with_extension(format!("{}.old", stamp.as_nanos()));
    std::fs::rename(exe, &old).map_err(io)?;
    Ok(old)
}

fn io(e: std::io::Error) -> windows::core::Error {
    e.raw_os_error().map_or(E_FAIL.into(), |c| WIN32_ERROR(c as u32).to_hresult().into())
}

fn tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop);
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        tree(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

fn register(exe: &Path, who: &str) -> Result<()> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    // Its user may start and read it; only administrators may change it.
    let rules = format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;{who})");
    unsafe {
        tasks()?.RegisterTask(
            &BSTR::from(NAME),
            &BSTR::from(task(&exe.to_string_lossy(), &home, who)),
            TASK_CREATE_OR_UPDATE.0,
            &VARIANT::default(),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &VARIANT::from(BSTR::from(rules)),
        )
    }
    .map(drop)
}

/// The task as Windows writes it down. Left to itself it would be ended after three days and run behind all others.
fn task(exe: &str, home: &str, who: &str) -> String {
    let plain = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (exe, home) = (plain(exe), plain(home));
    format!(
        r#"<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Starts Tileshell as administrator. "tileshell admin off" removes it.</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{who}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{who}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
<IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
<AllowStartOnDemand>true</AllowStartOnDemand><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>live</Arguments><WorkingDirectory>{home}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn remove() -> Result<()> {
    let gone = |e: &windows::core::Error| e.code() == ERROR_FILE_NOT_FOUND.to_hresult();
    match tasks().and_then(|t| unsafe { t.DeleteTask(&BSTR::from(NAME), 0) }) {
        Err(e) if !gone(&e) => return Err(e),
        _ => {}
    }
    let to = folder()?;
    if !to.join("tileshell.exe").exists() {
        return Ok(());
    }
    clear(&to)
}

/// Deletes the folder. What still runs in it goes when Windows starts next, under a name that a new copy does not have.
fn clear(to: &Path) -> Result<()> {
    for e in std::fs::read_dir(to).map_err(io)?.flatten().map(|e| e.path()) {
        if e.is_dir() {
            std::fs::remove_dir_all(e).map_err(io)?;
        } else if std::fs::remove_file(&e).is_err() {
            let old = if e.extension().is_some_and(|x| x == "old") { e } else { aside(&e)? };
            unsafe { MoveFileExW(&HSTRING::from(old.as_path()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }?;
        }
    }
    if std::fs::remove_dir(to).is_err() {
        // Windows leaves it when something new is in there by then.
        unsafe { MoveFileExW(&HSTRING::from(to), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_runs_can_be_renewed() {
        let dir = std::env::temp_dir().join(format!("tileshell-admin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("shell")).unwrap();
        let exe = dir.join("tileshell.exe");
        let system = std::env::var("SystemRoot").unwrap();
        std::fs::copy(Path::new(&system).join(r"System32\ping.exe"), &exe).unwrap();
        let c = rights::Start::new(&exe).args(["-n", "30", "127.0.0.1"]).flags(CREATE_NO_WINDOW);
        let c = c.spawn(false, true, false).unwrap();
        assert!(std::fs::remove_file(&exe).is_err(), "it does not run");
        let old = aside(&exe).unwrap();
        assert!(!exe.exists() && old.exists() && old.extension().unwrap() == "old");
        c.kill();
        c.wait();
        clear(&dir).unwrap();
        assert!(!dir.exists());
    }

    /// Windows itself reads the task, and nothing is registered.
    #[test]
    fn windows_understands_the_task() {
        let who = user().unwrap();
        assert!(who.starts_with("S-1-"), "{who}");
        unsafe {
            let _ = CoIncrementMTAUsage();
            let text = task(r"C:\Program Files\R&D <x>\tileshellw.exe", r"D:\a b", &who);
            let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).unwrap();
            let none = VARIANT::default();
            s.Connect(&none, &none, &none, &none).unwrap();
            let t = s.NewTask(0).unwrap();
            t.SetXmlText(&BSTR::from(text)).unwrap();
            let set = t.Settings().unwrap();
            let mut limit = BSTR::default();
            set.ExecutionTimeLimit(&mut limit).unwrap();
            let mut priority = 0;
            set.Priority(&mut priority).unwrap();
            assert_eq!((String::try_from(&limit).unwrap().as_str(), priority), ("PT0S", 4));
        }
    }
}
