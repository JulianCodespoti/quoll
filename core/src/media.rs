//! What is playing, from Windows' own media controls, and the Bluetooth radio.

use crate::hands;
use crate::helper;
use crate::hub::{self, Note, Value, post};
use std::sync::Mutex;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::{DataReader, InputStreamOptions};
use windows::core::Result;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

static MEDIA: Mutex<Option<(Manager, Option<Session>, String)>> = Mutex::new(None);

pub fn start() {
    let open = || -> Result<()> {
        let m = Manager::RequestAsync()?.join()?;
        m.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            std::thread::spawn(follow);
            Ok(())
        }))?;
        *MEDIA.lock().unwrap() = Some((m, None, String::new()));
        Ok(())
    };
    if open().is_ok() {
        follow();
    }
}

/// Listens to the session Windows considers current.
fn follow() {
    let session = {
        let mut g = MEDIA.lock().unwrap();
        let Some((m, current, _)) = g.as_mut() else { return };
        *current = m.GetCurrentSession().ok();
        current.clone()
    };
    if let Some(s) = &session {
        let _ = s.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
            std::thread::spawn(report);
            Ok(())
        }));
        let _ = s.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
            std::thread::spawn(report);
            Ok(())
        }));
    }
    report();
}

fn report() {
    let session = MEDIA.lock().unwrap().as_ref().and_then(|(_, s, _)| s.clone());
    let read = |s: Session| -> Result<()> {
        let p = s.TryGetMediaPropertiesAsync()?.join()?;
        let playing =
            s.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        let (title, artist) = (p.Title()?.to_string_lossy(), p.Artist()?.to_string_lossy());
        let track = format!("{title}\n{artist}");
        post(Note::Values(
            "media".into(),
            vec![
                ("available", (!title.is_empty()).into()),
                ("playing", playing.into()),
                ("title", title.into()),
                ("artist", artist.into()),
            ],
        ));
        let fresh = {
            let mut g = MEDIA.lock().unwrap();
            g.as_mut().is_some_and(|(_, _, last)| std::mem::replace(last, track.clone()) != track)
        };
        if fresh {
            // Not the last one's until its own is there.
            post(Note::Values("media".into(), vec![("art", Value::Nil)]));
            let art = || -> Result<Vec<u8>> {
                let stream = p.Thumbnail()?.OpenReadAsync()?.join()?;
                let size = stream.Size()? as u32;
                let r = DataReader::CreateDataReader(&stream)?;
                r.SetInputStreamOptions(InputStreamOptions::None)?;
                let got = r.LoadAsync(size)?.join()?;
                let mut b = vec![0u8; got as usize];
                r.ReadBytes(&mut b)?;
                Ok(b)
            };
            // Two names in turn, so that a panel sees that it is another picture.
            static TURN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let name = if TURN.fetch_xor(true, std::sync::atomic::Ordering::Relaxed) { "art" } else { "art2" };
            if art().is_ok_and(|b| helper::picture(name, &b)) {
                post(Note::Values("media".into(), vec![("art", name.into())]));
            } else if let Some(m) = MEDIA.lock().unwrap().as_mut() {
                // Some players send it later, and then it is asked for again.
                m.2.clear();
            }
        }
        Ok(())
    };
    if session.is_none_or(|s| read(s).is_err()) {
        post(Note::Values("media".into(), vec![("available", false.into()), ("playing", false.into())]));
    }
}

pub fn control(what: &str) {
    if hub::peek("media", "available") != Some(true.into()) {
        // There is nothing to play.
        return;
    }
    if !matches!(what, "next" | "previous") {
        if let Some(Value::Bool(on)) = hub::peek("media", "playing") {
            hub::assume("media", vec![("playing", (!on).into())]);
        }
    }
    let what = what.to_string();
    // Every press counts, so none takes the place of another.
    static PRESS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = PRESS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    hands::give(&format!("media {n}"), move || carry_out(&what));
}

fn carry_out(what: &str) {
    // The lock is let go of before anything is asked of the player: `report` takes it as well.
    let session = MEDIA.lock().unwrap().as_ref().and_then(|(_, s, _)| s.clone());
    if let Some(s) = session {
        let _ = match what {
            "next" => s.TrySkipNextAsync(),
            "previous" => s.TrySkipPreviousAsync(),
            _ => {
                let done = s.TryTogglePlayPauseAsync().and_then(|a| a.join());
                // The button has turned already. A player that does not listen says nothing, so it is asked how it is. The
                // waiting is done elsewhere, for the volume and much else comes by this way too.
                let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                    hands::give("media report", report);
                });
                return drop(done);
            }
        };
    }
}

fn radio() -> Result<Option<Radio>> {
    Ok(Radio::GetRadiosAsync()?.join()?.into_iter().find(|r| r.Kind() == Ok(RadioKind::Bluetooth)))
}

fn tell(r: &Radio) {
    post(Note::Values(
        "bluetooth".into(),
        vec![("available", true.into()), ("on", (r.State() == Ok(RadioState::On)).into())],
    ));
}

pub fn start_bluetooth() {
    static HELD: Mutex<Option<Radio>> = Mutex::new(None);
    match radio() {
        Ok(Some(r)) => {
            tell(&r);
            let _ = r.StateChanged(&TypedEventHandler::new(|r: windows::core::Ref<Radio>, _| {
                if let Some(r) = r.as_ref() {
                    tell(r);
                }
                Ok(())
            }));
            *HELD.lock().unwrap() = Some(r);
        }
        _ => post(Note::Values("bluetooth".into(), vec![("available", false.into())])),
    }
}

pub fn set_bluetooth(on: bool) {
    hub::assume("bluetooth", vec![("on", on.into())]);
    hands::give("bluetooth", move || {
        if let Ok(Some(r)) = radio() {
            let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
            // Whatever became of it.
            tell(&r);
        }
    });
}

/// Paired devices, the connected ones first.
pub fn bluetooth_devices() -> crate::hub::Values {
    use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
    use windows::Devices::Enumeration::DeviceInformation;
    let read = || -> Result<Vec<(bool, String)>> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for (paired, connected) in [
            (
                BluetoothDevice::GetDeviceSelectorFromPairingState(true)?,
                BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
            ),
            (
                BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
                BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?,
            ),
        ] {
            let live: Vec<_> = DeviceInformation::FindAllAsyncAqsFilter(&connected)?
                .join()?
                .into_iter()
                .filter_map(|d| d.Id().ok())
                .collect();
            for d in DeviceInformation::FindAllAsyncAqsFilter(&paired)?.join()? {
                let name = d.Name()?.to_string_lossy();
                let on = live.contains(&d.Id()?);
                match out.iter_mut().find(|o| o.1 == name) {
                    Some(o) => o.0 |= on,
                    None if !name.is_empty() => out.push((on, name)),
                    None => {}
                }
            }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        Ok(out)
    };
    let list = read()
        .unwrap_or_default()
        .into_iter()
        .take(10)
        .map(|(on, name)| Value::Map(vec![("name".into(), name.into()), ("connected".into(), on.into())]));
    vec![("list", Value::List(list.collect()))]
}
