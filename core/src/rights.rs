//! Who may do what. The shell can run as administrator, so that Windows lets it move every window and hear the keyboard over each.
//! What it opens must not get that too: everything it starts goes through here, and starts with the rights of the desktop.
//! Files whose names others have a say in are written with those rights as well.

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{Error, Result};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// What Windows takes at most for a program that gets other rights than whoever starts it.
const LONGEST: usize = 1000;
const LINE: &str = "TILESHELL_LINE";

fn ask<T: Default>(token: HANDLE, what: TOKEN_INFORMATION_CLASS) -> Option<T> {
    let (mut t, mut n) = (T::default(), 0);
    unsafe { GetTokenInformation(token, what, Some((&raw mut t).cast()), size_of::<T>() as u32, &mut n) }.ok()?;
    Some(t)
}

/// Whether the shell has more rights than the desktop. Where Windows does not ask for permission, all have the same.
pub fn raised() -> bool {
    static RAISED: OnceLock<bool> = OnceLock::new();
    *RAISED.get_or_init(|| unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let kind = ask::<TOKEN_ELEVATION_TYPE>(token, TokenElevationType);
        let _ = CloseHandle(token);
        kind == Some(TokenElevationTypeFull)
    })
}

/// Whether these are the rights that programs have when nobody gives them more.
pub fn plain() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        let _ = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token);
        let more = ask::<TOKEN_ELEVATION>(token, TokenElevation).is_none_or(|e| e.TokenIsElevated != 0);
        let _ = CloseHandle(token);
        !more
    }
}

/// Whether what we start really gets fewer rights than we have, and we hear what it says. `exe` is a copy of this program.
pub fn proven(exe: &std::path::Path) -> bool {
    [10, 3000].into_iter().all(|n| {
        let asked = Start::new(exe).args(["rights", &"x".repeat(n)]).flags(CREATE_NO_WINDOW).spawn(false, true, false);
        asked.is_ok_and(|mut c| {
            let mut said = String::new();
            let _ = c.output.take().map(|mut o| std::io::Read::read_to_string(&mut o, &mut said));
            c.wait() == 0 && said.trim() == format!("plain {n}")
        })
    })
}

/// Whether Windows would give this account more rights if it were asked.
pub fn could_rise() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        let _ = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token);
        let kind = ask::<TOKEN_ELEVATION_TYPE>(token, TokenElevationType);
        let _ = CloseHandle(token);
        kind == Some(TokenElevationTypeLimited)
    }
}

/// The rights of the desktop, from the program behind it. Right after logon it may still be on its way.
fn desktop() -> Result<HANDLE> {
    static TOKEN: Mutex<isize> = Mutex::new(0);
    let mut kept = TOKEN.lock().unwrap();
    for _ in 0..100 {
        if *kept != 0 {
            return Ok(HANDLE(*kept as *mut _));
        }
        let found = || -> windows::core::Result<HANDLE> {
            unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
                let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
                let (mut own, mut copy) = (HANDLE::default(), HANDLE::default());
                let opened = OpenProcessToken(p, TOKEN_QUERY | TOKEN_DUPLICATE, &mut own);
                let _ = CloseHandle(p);
                opened?;
                let more = ask::<TOKEN_ELEVATION>(own, TokenElevation).is_none_or(|e| e.TokenIsElevated != 0);
                let wanted = TOKEN_QUERY
                    | TOKEN_DUPLICATE
                    | TOKEN_IMPERSONATE
                    | TOKEN_ASSIGN_PRIMARY
                    | TOKEN_ADJUST_DEFAULT
                    | TOKEN_ADJUST_SESSIONID;
                let done = DuplicateTokenEx(own, wanted, None, SecurityImpersonation, TokenPrimary, &mut copy);
                let _ = CloseHandle(own);
                // Never by accident as administrator, either.
                if more { Err(E_ACCESSDENIED.into()) } else { done.map(|_| copy) }
            }
        };
        match found() {
            Ok(t) => *kept = t.0 as isize,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    Err(Error::other("Windows' desktop is not there to lend its rights"))
}

/// Does something with files as anybody on the desktop could. A link that somebody has put there then leads nowhere it should not.
pub fn as_user<T>(f: impl FnOnce() -> T) -> Result<T> {
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            if unsafe { RevertToSelf() }.is_err() {
                // To go on with the wrong rights would be worse than to start anew.
                std::process::abort();
            }
        }
    }
    if !raised() {
        return Ok(f());
    }
    unsafe { ImpersonateLoggedOnUser(desktop()?) }?;
    let _back = Back;
    Ok(f())
}

/// One argument the way programs read their command line.
fn quoted(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.into();
    }
    let (mut out, mut slashes) = (String::from('"'), 0);
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Those before a quotation mark count double, and one more keeps the mark itself.
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// A program to start with the rights of the desktop.
pub struct Start {
    program: String,
    line: String,
    folder: Option<PathBuf>,
    vars: Vec<(String, String)>,
    flags: PROCESS_CREATION_FLAGS,
}

/// One that was started. The files are its ends of what was asked for in `spawn`.
pub struct Child {
    process: OwnedHandle,
    pub input: Option<File>,
    pub output: Option<File>,
    pub errors: Option<File>,
}

impl Child {
    fn handle(&self) -> HANDLE {
        HANDLE(self.process.as_raw_handle())
    }

    /// Its code, once it has ended.
    pub fn ended(&self) -> Option<i32> {
        let mut code = 0;
        unsafe {
            (WaitForSingleObject(self.handle(), 0) == WAIT_OBJECT_0).then(|| {
                let _ = GetExitCodeProcess(self.handle(), &mut code);
                code as i32
            })
        }
    }

    pub fn wait(&self) -> i32 {
        unsafe { WaitForSingleObject(self.handle(), INFINITE) };
        self.ended().unwrap_or(-1)
    }

    pub fn kill(&self) {
        let _ = unsafe { TerminateProcess(self.handle(), 1) };
    }
}

/// A pipe: the end that a program we start gets, and ours. `up` is one that it writes to.
fn pipe(up: bool) -> Result<(File, File)> {
    unsafe {
        let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
        CreatePipe(&mut read, &mut write, None, 0)?;
        let (theirs, ours) = if up { (write, read) } else { (read, write) };
        let pair = (File::from_raw_handle(theirs.0), File::from_raw_handle(ours.0));
        SetHandleInformation(theirs, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        Ok(pair)
    }
}

impl Start {
    pub fn new(program: impl AsRef<OsStr>) -> Start {
        Start {
            program: program.as_ref().to_string_lossy().into_owned(),
            line: String::new(),
            folder: None,
            vars: Vec::new(),
            flags: PROCESS_CREATION_FLAGS(0),
        }
    }

    /// A line for the command prompt, as it was written.
    pub fn shell(line: &str) -> Start {
        Start::new("cmd").raw(&format!("/d /s /c \"{line}\"")).flags(CREATE_NO_WINDOW)
    }

    fn raw(mut self, words: &str) -> Start {
        if !self.line.is_empty() {
            self.line.push(' ');
        }
        self.line += words;
        self
    }

    pub fn args<A: AsRef<str>>(mut self, all: impl IntoIterator<Item = A>) -> Start {
        for a in all {
            self = self.raw(&quoted(a.as_ref()));
        }
        self
    }

    pub fn folder(mut self, folder: impl Into<PathBuf>) -> Start {
        self.folder = Some(folder.into());
        self
    }

    pub fn vars(mut self, all: impl IntoIterator<Item = (String, String)>) -> Start {
        self.vars.extend(all);
        self
    }

    pub fn flags(mut self, flags: PROCESS_CREATION_FLAGS) -> Start {
        self.flags = flags;
        self
    }

    /// Starts it and leaves it to itself.
    pub fn go(self) -> Result<()> {
        self.spawn(false, false, false).map(drop)
    }

    /// Starts it and waits for its end. True when all went well.
    pub fn done(self) -> bool {
        self.spawn(false, false, false).is_ok_and(|c| c.wait() == 0)
    }

    /// Starts it, with pipes for what it is told, what it says, and what it complains about.
    pub fn spawn(self, input: bool, output: bool, errors: bool) -> Result<Child> {
        // What is meant for one program must not be passed on to another that starts just then.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let make = |wanted: bool, up| wanted.then(|| pipe(up)).transpose().map(Option::unzip);
        let ((i, input), (o, output), (e, errors)) = (make(input, false)?, make(output, true)?, make(errors, true)?);
        let process = if raised() { self.lend([i, o, e])? } else { self.usual([i, o, e])? };
        Ok(Child { process, input, output, errors })
    }

    fn usual(self, ends: [Option<File>; 3]) -> Result<OwnedHandle> {
        let mut c = Command::new(&self.program);
        c.raw_arg(&self.line).envs(self.vars).creation_flags(self.flags.0);
        if let Some(f) = self.folder {
            c.current_dir(f);
        }
        let [i, o, e] = ends;
        // A program that is only started keeps what it would have had.
        if i.is_some() || o.is_some() || e.is_some() {
            let end = |f: Option<File>| f.map_or_else(Stdio::null, Stdio::from);
            c.stdin(end(i)).stdout(end(o)).stderr(end(e));
        }
        Ok(c.spawn()?.into())
    }

    /// The same with the rights of the desktop, which are fewer than ours.
    fn lend(self, ends: [Option<File>; 3]) -> Result<OwnedHandle> {
        let token = desktop()?;
        let waits = ends.iter().any(Option::is_some);
        let mut line = format!("\"{}\" {}", self.program, self.line);
        let mut vars: Vec<(String, String)> =
            std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect();
        for (k, v) in self.vars {
            vars.retain(|o| !o.0.eq_ignore_ascii_case(&k));
            vars.push((k, v));
        }
        if line.encode_utf16().count() > LONGEST {
            // One of ours is started with those rights, and starts it in turn.
            let own = std::env::current_exe()?;
            let how = if waits { "wait" } else { "go" };
            vars.push((LINE.into(), line));
            line = format!("\"{}\" start {how} {}", own.display(), self.flags.0);
        }
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let mut block = block(vars);
        let folder = self.folder.map(|f| HSTRING::from(f.as_path()));
        let handle = |f: &Option<File>| f.as_ref().map_or(HANDLE::default(), |f| HANDLE(f.as_raw_handle()));
        let s = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            dwFlags: if waits { STARTF_USESTDHANDLES } else { STARTUPINFOW_FLAGS(0) },
            hStdInput: handle(&ends[0]),
            hStdOutput: handle(&ends[1]),
            hStdError: handle(&ends[2]),
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessWithTokenW(
                token,
                CREATE_PROCESS_LOGON_FLAGS(0),
                PCWSTR::null(),
                Some(PWSTR(line.as_mut_ptr())),
                self.flags | CREATE_UNICODE_ENVIRONMENT,
                Some(block.as_mut_ptr() as *const c_void),
                folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
                &s,
                &mut p,
            )?;
            let _ = CloseHandle(p.hThread);
            Ok(OwnedHandle::from_raw_handle(p.hProcess.0))
        }
    }
}

/// Variables the way Windows wants them: in order, one after the other, with an empty one at the end.
fn block(mut vars: Vec<(String, String)>) -> Vec<u16> {
    vars.sort_by_key(|v| v.0.to_uppercase());
    let mut out: Vec<u16> =
        vars.iter().flat_map(|(k, v)| format!("{k}={v}\0").encode_utf16().collect::<Vec<_>>()).collect();
    out.push(0);
    out
}

/// The helper that starts what was too long to be told. With `wait` it stands for that program, and takes it along when it is ended.
pub fn start(how: &str, flags: u32) -> i32 {
    let Some(line) = std::env::var_os(LINE) else { return 1 };
    // Nobody else reads or sets variables in a helper that has only just begun.
    unsafe { std::env::remove_var(LINE) };
    let mut line: Vec<u16> = line.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let mut s = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        if how == "wait" {
            if let Ok(job) = CreateJobObjectW(None, PCWSTR::null()) {
                let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = size_of_val(&limit) as u32;
                let _ =
                    SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limit).cast(), size);
                let _ = AssignProcessToJobObject(job, GetCurrentProcess());
            }
            use windows::Win32::System::Console::*;
            let own = |n| GetStdHandle(n).unwrap_or_default();
            s.dwFlags = STARTF_USESTDHANDLES;
            (s.hStdInput, s.hStdOutput, s.hStdError) =
                (own(STD_INPUT_HANDLE), own(STD_OUTPUT_HANDLE), own(STD_ERROR_HANDLE));
            for h in [s.hStdInput, s.hStdOutput, s.hStdError] {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
            }
        }
        let mut p = PROCESS_INFORMATION::default();
        let line = Some(PWSTR(line.as_mut_ptr()));
        let flags = PROCESS_CREATION_FLAGS(flags);
        if CreateProcessW(None, line, None, None, how == "wait", flags, None, None, &s, &mut p).is_err() {
            return 1;
        }
        let mut code = 0;
        if how == "wait" {
            WaitForSingleObject(p.hProcess, INFINITE);
            let _ = GetExitCodeProcess(p.hProcess, &mut code);
        }
        code as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn arguments_arrive_as_they_were_given() {
        for (a, want) in [
            ("plain", "plain"),
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(quoted(a), want);
        }
        // Read back by a program that takes its line apart in the usual way.
        let odd = [r"C:\a b\", r#"x "y" \"#, "", "ü&|<>^%"];
        let echo = "import sys; sys.stdout.reconfigure(encoding='utf8'); print('|'.join(sys.argv[1:]), end='')";
        let c = Start::new("python").args(["-c", echo]).args(odd).flags(CREATE_NO_WINDOW).spawn(false, true, false);
        // Not every PC has it.
        if let Ok(mut c) = c {
            let mut got = String::new();
            c.output.take().unwrap().read_to_string(&mut got).unwrap();
            if c.wait() == 0 {
                assert_eq!(got, odd.join("|"));
            }
        }
    }

    #[test]
    fn a_program_hears_and_is_heard() {
        let mut c = Start::new("findstr").args(["b"]).flags(CREATE_NO_WINDOW).spawn(true, true, true).unwrap();
        c.input.take().unwrap().write_all(b"abc\r\nxyz\r\n").unwrap();
        let mut said = String::new();
        c.output.take().unwrap().read_to_string(&mut said).unwrap();
        assert_eq!((said.trim(), c.wait()), ("abc", 0));
        assert!(!Start::shell("exit 3").done());
        let c = Start::shell("ping -n 30 127.0.0.1 >nul").spawn(false, false, false).unwrap();
        assert_eq!(c.ended(), None);
        c.kill();
        assert_eq!(c.wait(), 1);
    }

    #[test]
    fn variables_are_in_order_and_end_with_an_empty_one() {
        let v = |k: &str, v: &str| (k.to_string(), v.to_string());
        let got = String::from_utf16(&block(vec![v("b", "2"), v("Path", "x;y"), v("A", "1")])).unwrap();
        assert_eq!(got, "A=1\0b=2\0Path=x;y\0\0");
    }
}
