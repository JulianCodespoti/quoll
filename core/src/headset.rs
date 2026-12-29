//! The charge of a HyperX Cloud III S Wireless, from its dongle.
//!
//! The dongle answers 64-byte questions `0c 02 03 01 00 <what>` with the same bytes and the answer behind
//! them (see HeadsetControl, github.com/Sapd/HeadsetControl). Only questions are ever sent: the fourth byte
//! is 1; with 0 there the same messages would change settings.

use crate::hub::{Value, Values};
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{HSTRING, PCWSTR};

const DONGLE: &str = "vid_03f0&pid_02cc";
const SIZE: usize = 64;
const LINK: u8 = 0x02;
const CHARGE: u8 = 0x06;
const PLUGGED: u8 = 0x48;

fn question(what: u8) -> [u8; SIZE] {
    let mut q = [0; SIZE];
    q[..6].copy_from_slice(&[0x0c, 2, 3, 1, 0, what]);
    q
}

/// The answer to a question, among whatever else the dongle says.
fn answer(what: u8, b: &[u8]) -> Option<u8> {
    (b.len() > 8 && b[0] == 0x0c && b[3] == 1 && b[5] == what).then(|| b[6])
}

struct Dongle {
    file: HANDLE,
    done: HANDLE,
}

impl Drop for Dongle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.file);
            let _ = CloseHandle(self.done);
        }
    }
}

impl Dongle {
    fn find() -> Option<Dongle> {
        unsafe {
            let class = HidD_GetHidGuid();
            let mut len = 0;
            if CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &class,
                PCWSTR::null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            ) != CR_SUCCESS
            {
                return None;
            }
            let mut names = vec![0u16; len as usize];
            if CM_Get_Device_Interface_ListW(&class, PCWSTR::null(), &mut names, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
                != CR_SUCCESS
            {
                return None;
            }
            // It has several faces; the one that answers belongs to page 0x01c0.
            names
                .split(|c| *c == 0)
                .map(String::from_utf16_lossy)
                .filter(|n| n.to_lowercase().contains(DONGLE))
                .find_map(|n| {
                    let file = CreateFileW(
                        &HSTRING::from(n),
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        None,
                        OPEN_EXISTING,
                        FILE_FLAG_OVERLAPPED,
                        None,
                    )
                    .ok()?;
                    let d = Dongle { file, done: CreateEventW(None, true, false, None).ok()? };
                    let mut about = PHIDP_PREPARSED_DATA::default();
                    let mut caps = HIDP_CAPS::default();
                    if HidD_GetPreparsedData(file, &mut about) != 0 {
                        let _ = HidP_GetCaps(about, &mut caps);
                        HidD_FreePreparsedData(about);
                    }
                    (caps.UsagePage == 0x01c0 && caps.OutputReportByteLength as usize == SIZE).then_some(d)
                })
        }
    }

    /// Carries out one reading or writing, for `left` at most.
    fn finish(&self, way: &mut OVERLAPPED, left: Duration) -> Option<usize> {
        unsafe {
            if WaitForSingleObject(self.done, left.as_millis() as u32) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.file, Some(way));
            }
            let mut n = 0;
            GetOverlappedResult(self.file, way, &mut n, true).ok()?;
            Some(n as usize)
        }
    }

    fn ask(&self, what: u8) -> Option<u8> {
        let end = Instant::now() + Duration::from_millis(700);
        let left = || end.saturating_duration_since(Instant::now());
        let begun = |r: windows::core::Result<()>| r.is_ok() || unsafe { GetLastError() } == ERROR_IO_PENDING;
        let q = question(what);
        let mut way = OVERLAPPED { hEvent: self.done, ..Default::default() };
        if !begun(unsafe { WriteFile(self.file, Some(&q), None, Some(&mut way)) }) {
            return None;
        }
        self.finish(&mut way, left())?;
        while !left().is_zero() {
            let mut b = [0; SIZE];
            let mut way = OVERLAPPED { hEvent: self.done, ..Default::default() };
            if !begun(unsafe { ReadFile(self.file, Some(&mut b), None, Some(&mut way)) }) {
                return None;
            }
            let n = self.finish(&mut way, left())?;
            if let Some(a) = answer(what, &b[..n]) {
                return Some(a);
            }
        }
        None
    }
}

pub fn read() -> Values {
    let d = Dongle::find();
    let there = d.is_some();
    let charge = d.and_then(|d| {
        if d.ask(LINK)? != 2 {
            return None;
        }
        let percent = d.ask(CHARGE).filter(|p| *p <= 100)?;
        Some((percent, d.ask(PLUGGED) == Some(1)))
    });
    let level = charge.map_or(Value::Nil, |c| (c.0 as f64).into());
    vec![
        ("present", there.into()),
        ("on", charge.is_some().into()),
        ("level", level),
        ("charging", charge.is_some_and(|c| c.1).into()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_questions_are_sent() {
        for what in [LINK, CHARGE, PLUGGED] {
            assert_eq!(question(what)[..7], [0x0c, 2, 3, 1, 0, what, 0]);
        }
    }

    #[test]
    fn other_messages_are_not_taken_for_the_answer() {
        let mut b = question(CHARGE);
        b[6] = 97;
        assert_eq!(answer(CHARGE, &b), Some(97));
        assert_eq!(answer(LINK, &b), None);
        b[3] = 0;
        assert_eq!(answer(CHARGE, &b), None);
        assert_eq!(answer(CHARGE, &[0x0c, 2, 3, 1]), None);
    }

    /// Talks to the real one: `cargo test -- --ignored dongle --nocapture`.
    #[test]
    #[ignore]
    fn the_dongle_answers() {
        let t = Instant::now();
        println!("{:?} in {:?}", read(), t.elapsed());
    }
}
