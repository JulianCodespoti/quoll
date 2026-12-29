//! Speaker and microphone levels. Windows calls back on every change; nothing is polled.

use crate::hands;
use crate::hub::{self, Note, Value, Values, post};
use std::sync::Mutex;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, Result, implement};

/// Marks changes the shell makes itself.
const OURS: GUID = GUID::from_u128(0x6b1f0c1e_7a52_4d0e_9b53_67726170686f);

/// Windows does not hold on to the objects it calls back, so they live here for as long as it may.
struct Audio {
    devices: IMMDeviceEnumerator,
    _watch: IMMNotificationClient,
    speaker: Option<Bound>,
    microphone: Option<Bound>,
}

struct Bound {
    volume: IAudioEndpointVolume,
    told: IAudioEndpointVolumeCallback,
}

impl Drop for Bound {
    fn drop(&mut self) {
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.told) };
    }
}

// Core Audio objects may be used from any thread.
unsafe impl Send for Audio {}

static AUDIO: Mutex<Option<Audio>> = Mutex::new(None);

#[implement(IAudioEndpointVolumeCallback)]
struct Level {
    speaker: bool,
}

impl IAudioEndpointVolumeCallback_Impl for Level_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let d = unsafe { &*data };
        // The shell has shown its own changes already, and this may be about one that is no longer the last.
        if d.guidEventContext == OURS {
            return Ok(());
        }
        post(Note::Values("audio".into(), values(self.speaker, d.fMasterVolume, d.bMuted.as_bool())));
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct Devices;

impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eMultimedia {
            // The endpoint may not be reopened from inside its own notification.
            std::thread::spawn(bind);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

fn values(speaker: bool, level: f32, muted: bool) -> Values {
    let level = (level as f64 * 100.0).round().into();
    if speaker {
        vec![("volume", level), ("muted", muted.into()), ("ready", true.into())]
    } else {
        vec![("mic_volume", level), ("mic_muted", muted.into()), ("mic", true.into())]
    }
}

pub fn start() {
    let open = || -> Result<(IMMDeviceEnumerator, IMMNotificationClient)> {
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let watch: IMMNotificationClient = Devices.into();
            devices.RegisterEndpointNotificationCallback(&watch)?;
            Ok((devices, watch))
        }
    };
    if let Ok((devices, watch)) = open() {
        *AUDIO.lock().unwrap() = Some(Audio { devices, _watch: watch, speaker: None, microphone: None });
        bind();
    }
}

/// Attaches to the current default devices.
fn bind() {
    let mut guard = AUDIO.lock().unwrap();
    let Some(a) = guard.as_mut() else { return };
    for speaker in [true, false] {
        let attach = || -> Result<Bound> {
            unsafe {
                let device =
                    a.devices.GetDefaultAudioEndpoint(if speaker { eRender } else { eCapture }, eMultimedia)?;
                let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
                let told = IAudioEndpointVolumeCallback::from(Level { speaker });
                volume.RegisterControlChangeNotify(&told)?;
                post(Note::Values(
                    "audio".into(),
                    values(speaker, volume.GetMasterVolumeLevelScalar()?, volume.GetMute()?.as_bool()),
                ));
                Ok(Bound { volume, told })
            }
        };
        let volume = attach().ok();
        if volume.is_none() {
            post(Note::Values("audio".into(), vec![(if speaker { "ready" } else { "mic" }, false.into())]));
        }
        *(if speaker { &mut a.speaker } else { &mut a.microphone }) = volume;
    }
}

fn with(speaker: bool, f: impl FnOnce(&IAudioEndpointVolume) -> Result<()>) {
    if AUDIO.lock().unwrap().is_none() {
        start();
    }
    if let Some(a) = AUDIO.lock().unwrap().as_ref() {
        if let Some(v) = if speaker { &a.speaker } else { &a.microphone } {
            let _ = f(&v.volume);
        }
    }
}

/// Set while the benchmark drags sliders: everything happens but the change itself.
pub static DRY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn dry() -> bool {
    DRY.load(std::sync::atomic::Ordering::Relaxed)
}

fn number(field: &str) -> Option<f64> {
    match hub::peek("audio", field)? {
        Value::Num(n) => Some(n),
        _ => None,
    }
}

pub fn set_volume(percent: f64) {
    let v = percent.clamp(0.0, 100.0);
    hub::assume("audio", vec![("volume", v.round().into())]);
    if !dry() {
        hands::give("volume", move || {
            with(true, |a| unsafe { a.SetMasterVolumeLevelScalar((v / 100.0) as f32, &OURS) })
        });
    }
}

/// Louder or softer. Making it louder also ends silence.
pub fn step_volume(by: f64) {
    let Some(now) = number("volume") else {
        return hands::give("step", move || {
            with(true, |v| unsafe {
                v.SetMasterVolumeLevelScalar(
                    (v.GetMasterVolumeLevelScalar()? + (by / 100.0) as f32).clamp(0.0, 1.0),
                    std::ptr::null(),
                )
            })
        });
    };
    if by > 0.0 && hub::peek("audio", "muted") == Some(true.into()) {
        toggle_mute(true);
    }
    set_volume(now + by);
}

pub fn toggle_mute(speaker: bool) {
    let field = if speaker { "muted" } else { "mic_muted" };
    let Some(Value::Bool(now)) = hub::peek("audio", field) else {
        return hands::give(field, move || {
            with(speaker, |v| unsafe { v.SetMute(!v.GetMute()?.as_bool(), std::ptr::null()) })
        });
    };
    hub::assume("audio", vec![(field, (!now).into())]);
    if !dry() {
        hands::give(field, move || with(speaker, |v| unsafe { v.SetMute(!now, &OURS) }));
    }
}

/// How long Windows takes, in ms: volume of the output (set to what it is), the list of apps, one app's volume.
pub fn timings() -> String {
    use std::time::Instant;
    let time = |n: usize, f: &mut dyn FnMut()| {
        let mut v: Vec<f64> = (0..n)
            .map(|_| {
                let t = Instant::now();
                f();
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        v.sort_by(f64::total_cmp);
        format!("median {:.2} most {:.2}", v[n / 2], v[n - 1])
    };
    start();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let set = time(200, &mut || {
        with(true, |v| unsafe { v.SetMasterVolumeLevelScalar(v.GetMasterVolumeLevelScalar()?, std::ptr::null()) })
    });
    let list = time(20, &mut || drop(mixer()));
    let app = time(20, &mut || {
        for (k, v) in mixer() {
            if let ("apps", Value::List(l)) = (k, v) {
                if let Some(Value::Map(m)) = l.first() {
                    let num = |k: &str| {
                        m.iter()
                            .find(|e| e.0 == k)
                            .and_then(|e| if let Value::Num(n) = e.1 { Some(n) } else { None })
                            .unwrap_or(0.0)
                    };
                    drop(voices(num("id") as u32));
                }
            }
        }
    });
    format!("set volume: {set}\nlist apps: {list}\nlist and set one app: {app}")
}

// ---- devices and apps, for the sound panel ----

fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn take(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// "Headset (2- HyperX Cloud)": the part in brackets is what the user bought. For a monitor that is the
/// graphics card, and its own name comes first.
fn short(name: &str) -> String {
    let Some((what, maker)) = name.rsplit_once(" (") else { return name.into() };
    let maker = maker.trim_end_matches(')');
    if maker.contains("High Definition Audio") || maker.contains("HD Audio") {
        return what.into();
    }
    match maker.split_once("- ") {
        Some((n, rest)) if n.bytes().all(|b| b.is_ascii_digit()) => rest.into(),
        _ => maker.into(),
    }
}

/// Something sound can come out of.
#[derive(Clone)]
pub struct Output {
    pub id: String,
    pub name: String,
    /// With what kind it is: "Headphones (HyperX Cloud)".
    pub full: String,
    pub active: bool,
}

fn outputs(all: &IMMDeviceEnumerator) -> Result<Vec<Output>> {
    unsafe {
        let id = take(all.GetDefaultAudioEndpoint(eRender, eMultimedia)?.GetId()?);
        let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut out = Vec::new();
        for i in 0..list.GetCount()? {
            let d = list.Item(i)?;
            let own = take(d.GetId()?);
            let full = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            out.push(Output { active: own == id, id: own, name: short(&full), full });
        }
        Ok(out)
    }
}

/// The outputs as they were when search last opened.
static KNOWN: Mutex<Vec<Output>> = Mutex::new(Vec::new());

pub fn known() -> Vec<Output> {
    KNOWN.lock().unwrap().clone()
}

/// Looks for them again. Takes a few milliseconds.
pub fn look() {
    if let Ok(found) = devices().and_then(|d| outputs(&d)) {
        *KNOWN.lock().unwrap() = found;
    }
}

/// Has everything play through this one, and says what became of it.
pub fn switch_to(o: Output) {
    hands::give("output", move || {
        make_output(&o.id);
        look();
        let done = known().iter().any(|k| k.active && k.id == o.id);
        crate::notices::hint(
            &o.name,
            if done { "Sound comes from here now." } else { "Windows did not switch to it." },
        );
    });
}

/// Speakers and headsets to choose from, and the volume of each app that plays or has played.
pub fn mixer() -> Values {
    let read = || -> Result<Values> {
        unsafe {
            let all = devices()?;
            let current = all.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let outputs = outputs(&all)?
                .into_iter()
                .map(|o| {
                    Value::Map(vec![
                        ("active".into(), o.active.into()),
                        ("id".into(), o.id.into()),
                        ("name".into(), o.name.into()),
                    ])
                })
                .collect();
            let sessions = current.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
            let mut apps: Vec<(u32, String, f64, bool, bool)> = Vec::new();
            for i in 0..sessions.GetCount()? {
                let s = sessions.GetSession(i)?;
                let c: IAudioSessionControl2 = s.cast()?;
                let pid = c.GetProcessId()?;
                let state = c.GetState()?;
                if state == AudioSessionStateExpired || pid == 0 {
                    continue;
                }
                let v: ISimpleAudioVolume = s.cast()?;
                let name = crate::wnd::app_name(&crate::wnd::path(pid).unwrap_or_default());
                if !name.is_empty() && !apps.iter().any(|a| a.1 == name) {
                    apps.push((
                        pid,
                        name,
                        (v.GetMasterVolume()? as f64 * 100.0).round(),
                        v.GetMute()?.as_bool(),
                        state == AudioSessionStateActive,
                    ));
                }
            }
            // When there are too many, those that are silent are left out.
            apps.sort_by_key(|a| !a.4);
            apps.truncate(10);
            apps.sort_by_key(|a| a.1.to_lowercase());
            let apps = apps.into_iter().map(|(pid, name, volume, muted, _)| {
                Value::Map(vec![
                    ("id".into(), (pid as f64).into()),
                    ("name".into(), name.into()),
                    ("volume".into(), volume.into()),
                    ("muted".into(), muted.into()),
                ])
            });
            Ok(vec![("outputs", Value::List(outputs)), ("apps", Value::List(apps.collect()))])
        }
    };
    read().unwrap_or_default()
}

/// The volume controls of the app last changed: every sound it plays through the current device. Finding
/// them takes milliseconds, and a slider asks for them many times.
struct Voices {
    pid: u32,
    list: Vec<ISimpleAudioVolume>,
    at: std::time::Instant,
}
unsafe impl Send for Voices {}
static VOICES: Mutex<Option<Voices>> = Mutex::new(None);

fn voices(pid: u32) -> Result<Vec<ISimpleAudioVolume>> {
    unsafe {
        let name = crate::wnd::path(pid).unwrap_or_default();
        let sessions = devices()?
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?
            .GetSessionEnumerator()?;
        let mut out = Vec::new();
        for i in 0..sessions.GetCount()? {
            let s = sessions.GetSession(i)?;
            let own = s.cast::<IAudioSessionControl2>()?.GetProcessId()?;
            if own == pid || crate::wnd::path(own).is_some_and(|p| p == name) {
                out.push(s.cast::<ISimpleAudioVolume>()?);
            }
        }
        Ok(out)
    }
}

pub fn set_app_volume(pid: u32, percent: f64) {
    let v = percent.clamp(0.0, 100.0);
    hub::alter("mixer", "apps", |apps| {
        let Value::List(apps) = apps else { return };
        for a in apps {
            let Value::Map(m) = a else { continue };
            if m.iter().any(|(k, id)| k == "id" && *id == Value::Num(pid as f64)) {
                m.iter_mut().filter(|e| e.0 == "volume").for_each(|e| e.1 = v.round().into());
            }
        }
    });
    if dry() {
        return;
    }
    hands::give(&format!("app {pid}"), move || {
        let mut held = VOICES.lock().unwrap();
        if held.as_ref().is_none_or(|h| h.pid != pid || h.at.elapsed().as_secs() > 3) {
            *held = voices(pid).ok().map(|list| Voices { pid, list, at: std::time::Instant::now() });
        }
        for s in held.iter().flat_map(|h| &h.list) {
            let _ = unsafe { s.SetMasterVolume((v / 100.0) as f32, std::ptr::null()) };
        }
    });
}

/// Makes a device the one everything plays through. Windows has no documented call for this; the one
/// used here is what its own sound settings call.
pub fn use_output(id: &str) {
    hub::alter("mixer", "outputs", |list| {
        let Value::List(list) = list else { return };
        for o in list {
            let Value::Map(m) = o else { continue };
            let on = m.iter().any(|e| e.0 == "id" && e.1 == Value::Text(id.into()));
            m.iter_mut().filter(|e| e.0 == "active").for_each(|e| e.1 = on.into());
        }
    });
    let id = id.to_string();
    hands::give("output", move || make_output(&id));
}

fn make_output(id: &str) {
    type Set = unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT;
    const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    unsafe {
        let Ok(object) = CoCreateInstance::<_, IUnknown>(&POLICY, None, CLSCTX_ALL) else { return };
        let mut config = std::ptr::null_mut();
        if object.query(&CONFIG, &mut config).is_err() {
            return;
        }
        let set: Set = std::mem::transmute(*(*(config as *const *const *const std::ffi::c_void)).add(13));
        let id = HSTRING::from(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            let _ = set(config, PCWSTR(id.as_ptr()), role);
        }
        drop(IUnknown::from_raw(config));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves the real volume by one percent for a moment: `cargo test -- --ignored echo`.
    #[test]
    #[ignore]
    fn only_changes_by_others_are_echoed() {
        use std::time::Duration;
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
        start();
        std::thread::sleep(Duration::from_millis(200));
        let mut before = 0.0;
        with(true, |v| unsafe { v.GetMasterVolumeLevelScalar().map(|l| before = l) });
        let step = if before > 0.5 { -0.01 } else { 0.01 };
        let heard = || {
            std::thread::sleep(Duration::from_millis(150));
            hub::notes().len()
        };
        heard();
        with(true, |v| unsafe { v.SetMasterVolumeLevelScalar(before + step, &OURS) });
        let own = heard();
        with(true, |v| unsafe { v.SetMasterVolumeLevelScalar(before, std::ptr::null()) });
        let others = heard();
        assert_eq!((own, others), (0, 1));
    }

    #[test]
    fn devices_go_by_the_name_on_the_box() {
        assert_eq!(short("Headset (HyperX Cloud III S Wireless)"), "HyperX Cloud III S Wireless");
        assert_eq!(short("Speakers (2- Creative Stage SE mini)"), "Creative Stage SE mini");
        assert_eq!(short("27Q-10 OLED (NVIDIA High Definition Audio)"), "27Q-10 OLED");
        assert_eq!(short("Line out"), "Line out");
    }
}
