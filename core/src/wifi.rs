//! Wi-Fi networks. Windows reports changes; a scan runs only when a panel asks for one.

use crate::hub::{Note, Value, Values, post};
use std::sync::Mutex;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::core::{GUID, HSTRING, PCWSTR};

struct Radio {
    handle: HANDLE,
    card: GUID,
}

// The handle may be used from any thread.
unsafe impl Send for Radio {}

static RADIO: Mutex<Option<Radio>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&Radio) -> T) -> Option<T> {
    RADIO.lock().unwrap().as_ref().map(f)
}

fn name(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned()
}

fn read(r: &Radio) -> Values {
    unsafe {
        let query = |code| {
            let (mut size, mut data) = (0, std::ptr::null_mut());
            (WlanQueryInterface(r.handle, &r.card, code, None, &mut size, &mut data, None) == 0).then_some(data)
        };
        let on = query(wlan_intf_opcode_radio_state).is_some_and(|d| {
            let s = &*(d as *const WLAN_RADIO_STATE);
            let on = s.PhyRadioState[..(s.dwNumberOfPhys as usize).min(64)].iter().any(|p| {
                p.dot11SoftwareRadioState == dot11_radio_state_on && p.dot11HardwareRadioState == dot11_radio_state_on
            });
            WlanFreeMemory(d);
            on
        });
        let mut list: Vec<(bool, u32, String, bool, bool)> = Vec::new();
        let mut found = std::ptr::null_mut();
        if WlanGetAvailableNetworkList(r.handle, &r.card, 0, None, &mut found) == 0 && !found.is_null() {
            let n = std::slice::from_raw_parts((*found).Network.as_ptr(), (*found).dwNumberOfItems as usize);
            for n in n {
                let (ssid, known, live) = (
                    name(&n.dot11Ssid),
                    n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
                    n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                );
                if ssid.is_empty() {
                    continue;
                }
                // One network can appear once per profile.
                match list.iter_mut().find(|l| l.2 == ssid) {
                    Some(l) => (l.0, l.1, l.4) = (l.0 | live, l.1.max(n.wlanSignalQuality), l.4 | known),
                    None => list.push((live, n.wlanSignalQuality, ssid, n.bSecurityEnabled.as_bool(), known)),
                }
            }
            WlanFreeMemory(found as *const _);
        }
        list.sort_by_key(|n| std::cmp::Reverse((n.0, n.4, n.1)));
        let ssid = list.first().filter(|l| l.0).map_or(Value::Nil, |l| l.2.clone().into());
        let list = list.into_iter().take(12).map(|(live, signal, ssid, secure, known)| {
            Value::Map(vec![
                ("name".into(), ssid.into()),
                ("signal".into(), (signal as f64).into()),
                ("secure".into(), secure.into()),
                ("known".into(), known.into()),
                ("connected".into(), live.into()),
            ])
        });
        vec![("available", true.into()), ("on", on.into()), ("name", ssid), ("list", Value::List(list.collect()))]
    }
}

fn report() {
    if let Some(v) = with(read) {
        post(Note::Values("wifi".into(), v));
    }
}

unsafe extern "system" fn changed(_: *mut L2_NOTIFICATION_DATA, _: *mut std::ffi::c_void) {
    // Windows does not allow questions from inside a notice.
    std::thread::spawn(report);
}

pub fn start() {
    let open = || unsafe {
        let (mut version, mut handle, mut cards) = (0, HANDLE::default(), std::ptr::null_mut());
        if WlanOpenHandle(2, None, &mut version, &mut handle) != 0 || WlanEnumInterfaces(handle, None, &mut cards) != 0
        {
            return None;
        }
        let card = ((*cards).dwNumberOfItems > 0).then(|| (*cards).InterfaceInfo[0].InterfaceGuid);
        WlanFreeMemory(cards as *const _);
        let card = card?;
        WlanRegisterNotification(handle, WLAN_NOTIFICATION_SOURCE_ACM, true, Some(changed), None, None, None);
        Some(Radio { handle, card })
    };
    match open() {
        Some(r) => {
            *RADIO.lock().unwrap() = Some(r);
            report();
        }
        None => post(Note::Values("wifi".into(), vec![("available", false.into())])),
    }
}

pub fn scan() {
    with(|r| unsafe { WlanScan(r.handle, &r.card, None, None, None) });
}

/// Joins a network Windows already has the password for.
pub fn join(ssid: &str) {
    let profile = HSTRING::from(ssid);
    with(|r| unsafe {
        let p = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: dot11_BSS_type_any,
            ..Default::default()
        };
        WlanConnect(r.handle, &r.card, &p, None)
    });
}

pub fn leave() {
    with(|r| unsafe { WlanDisconnect(r.handle, &r.card, None) });
}

pub fn set(on: bool) {
    with(|r| unsafe {
        let state = if on { dot11_radio_state_on } else { dot11_radio_state_off };
        for phy in 0..4 {
            let s = WLAN_PHY_RADIO_STATE { dwPhyIndex: phy, dot11SoftwareRadioState: state, ..Default::default() };
            WlanSetInterface(
                r.handle,
                &r.card,
                wlan_intf_opcode_radio_state,
                size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                &s as *const _ as *const _,
                None,
            );
        }
    });
    std::thread::spawn(report);
}
