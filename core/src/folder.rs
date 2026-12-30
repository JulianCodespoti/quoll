//! Says when something changes in a folder. Waiting costs nothing.

use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::*;
use windows::core::HSTRING;

/// Ends the wait of a watch from another thread.
pub struct Bell(isize);

impl Bell {
    pub fn new() -> Bell {
        Bell(unsafe { CreateEventW(None, false, false, None) }.map_or(0, |h| h.0 as isize))
    }
    pub fn ring(&self) {
        let _ = unsafe { SetEvent(HANDLE(self.0 as *mut _)) };
    }
}

pub struct Watch {
    folder: HANDLE,
    done: HANDLE,
    bell: Option<HANDLE>,
    deep: bool,
    buf: Vec<u32>,
    way: Box<OVERLAPPED>,
    asked: bool,
}

// The handles belong to the process, and what Windows writes to stays where it is on the heap.
unsafe impl Send for Watch {}

impl Watch {
    /// With `deep`, the folders below it too.
    pub fn new(path: &Path, deep: bool, bell: Option<&Bell>) -> Option<Watch> {
        unsafe {
            let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED;
            let folder = CreateFileW(
                &HSTRING::from(path),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                flags,
                None,
            )
            .ok()?;
            let done = CreateEventW(None, true, false, None).ok()?;
            Some(Watch {
                folder,
                done,
                bell: bell.map(|b| HANDLE(b.0 as *mut _)),
                deep,
                buf: vec![0; 2048],
                way: Box::default(),
                asked: false,
            })
        }
    }

    /// Windows keeps every change from here on until somebody waits for it. It stops when the thread that called this ends.
    pub fn listen(&mut self) {
        if self.asked {
            return;
        }
        unsafe {
            *self.way = OVERLAPPED { hEvent: self.done, ..Default::default() };
            self.asked = ReadDirectoryChangesW(
                self.folder,
                self.buf.as_mut_ptr().cast(),
                self.buf.len() as u32 * 4,
                self.deep,
                FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME,
                None,
                Some(&mut *self.way),
                None,
            )
            .is_ok();
        }
    }

    /// What changed, named from the folder on. `None` when the time ran out; an empty list when the bell
    /// rang, or when too much changed to be named.
    pub fn wait(&mut self, time: Option<Duration>) -> Option<Vec<String>> {
        self.listen();
        unsafe {
            let on: Vec<HANDLE> = [self.asked.then_some(self.done), self.bell].into_iter().flatten().collect();
            let ms = time.map_or(INFINITE, |t| t.as_millis() as u32);
            // Without a folder and a bell there is nothing to wait for but the time.
            if on.is_empty() {
                std::thread::sleep(time.unwrap_or(Duration::from_secs(3600)));
                return None;
            }
            let woke = WaitForMultipleObjects(&on, false, ms);
            if woke == WAIT_TIMEOUT {
                return None;
            }
            if !self.asked || woke.0 != WAIT_OBJECT_0.0 {
                return Some(Vec::new());
            }
            self.asked = false;
            let mut n = 0;
            if GetOverlappedResult(self.folder, &*self.way, &mut n, false).is_err() {
                return Some(Vec::new());
            }
            let mut names = Vec::new();
            let base = self.buf.as_ptr() as *const u8;
            let mut at = 0;
            // Nothing at all means that too much changed to be named.
            while at < n as usize {
                let i = &*(base.add(at) as *const FILE_NOTIFY_INFORMATION);
                names.push(String::from_utf16_lossy(std::slice::from_raw_parts(
                    i.FileName.as_ptr(),
                    i.FileNameLength as usize / 2,
                )));
                if i.NextEntryOffset == 0 {
                    break;
                }
                at += i.NextEntryOffset as usize;
            }
            Some(names)
        }
    }

    /// Lets the writing pause, and returns everything that came meanwhile too.
    pub fn gather(&mut self, mut names: Vec<String>, pause: Duration) -> Vec<String> {
        std::thread::sleep(pause);
        while let Some(more) = self.wait(Some(Duration::ZERO)) {
            names.extend(more);
        }
        names.sort();
        names.dedup();
        names
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            if self.asked {
                // Windows may still write to the buffer until it has let go of it.
                let _ = CancelIoEx(self.folder, Some(&*self.way));
                let mut n = 0;
                let _ = GetOverlappedResult(self.folder, &*self.way, &mut n, true);
            }
            let _ = CloseHandle(self.folder);
            let _ = CloseHandle(self.done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_changes_before_another_thread_waits() {
        let dir = std::env::temp_dir().join(format!("tileshell-listen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut w = Watch::new(&dir, true, None).unwrap();
        w.listen();
        std::fs::write(dir.join("a.ini"), "x").unwrap();
        let heard = std::thread::spawn(move || w.wait(Some(Duration::from_secs(5)))).join().unwrap();
        assert!(heard.is_some_and(|names| names.iter().any(|n| n == "a.ini")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_what_changed_and_hears_the_bell() {
        let dir = std::env::temp_dir().join(format!("tileshell-watch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("below")).unwrap();
        let bell = Bell::new();
        let mut w = Watch::new(&dir, true, Some(&bell)).unwrap();
        assert_eq!(w.wait(Some(Duration::ZERO)), None);
        std::fs::write(dir.join("below/a.txt"), "x").unwrap();
        let first = w.wait(Some(Duration::from_secs(5))).unwrap();
        let all = w.gather(first, Duration::from_millis(100));
        assert!(all.iter().any(|n| n == "below\\a.txt"), "{all:?}");
        bell.ring();
        assert_eq!(w.wait(Some(Duration::from_secs(5))), Some(vec![]));
        assert_eq!(w.wait(Some(Duration::from_millis(20))), None);
        drop(w);
        let _ = std::fs::remove_dir_all(dir);
    }
}
