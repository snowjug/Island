use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{Interface, GUID, HRESULT, PCWSTR, PROPVARIANT, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, S_OK};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE, ERole,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

use crate::lingua::{tf, tr};
use crate::state::{AppAudioSession, AudioDeviceInfo, SharedData};

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[derive(Clone, Debug)]
pub enum AudioCommand {
    SetVolume(f32),
    AdjustVolume(f32),
    ToggleMute,
    SelectDevice(String),
    CycleDevice,
    ToggleMicMute,
    SetMicVolume(f32),
    SetAppVolume(u32, f32),
    ToggleAppMute(u32),
}

// ---------------------------------------------------------------------------
// Native IPolicyConfig COM vtable (Windows 7/10/11 default audio switcher)
// ---------------------------------------------------------------------------

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _get_mix_format: usize,
    _get_device_format: usize,
    _reset_device_format: usize,
    _set_device_format: usize,
    _get_processing_period: usize,
    _set_processing_period: usize,
    _get_share_mode: usize,
    _set_share_mode: usize,
    _get_property_value: usize,
    _set_property_value: usize,
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    _set_endpoint_visibility: usize,
}

#[repr(C)]
struct IPolicyConfigRaw {
    vtbl: *const IPolicyConfigVtbl,
}

#[link(name = "ole32")]
extern "system" {
    #[link_name = "CoCreateInstance"]
    fn ole32_co_create_instance(
        rclsid: *const GUID,
        punkouter: *mut c_void,
        dwclscontext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
}

fn set_default_audio_endpoint(device_id: &str) -> bool {
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut raw_ptr: *mut c_void = std::ptr::null_mut();
        let hr = ole32_co_create_instance(
            &CLSID_POLICY_CONFIG_CLIENT,
            std::ptr::null_mut(),
            CLSCTX_ALL.0,
            &IID_IPOLICY_CONFIG,
            &mut raw_ptr,
        );
        if hr.is_err() || raw_ptr.is_null() {
            return false;
        }
        let obj = raw_ptr as *mut IPolicyConfigRaw;
        let vtbl = &*(*obj).vtbl;
        let r1 = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide.as_ptr()), eConsole);
        let r2 = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide.as_ptr()), eMultimedia);
        let _r3 = (vtbl.set_default_endpoint)(raw_ptr, PCWSTR(wide.as_ptr()), eCommunications);
        (vtbl.release)(raw_ptr);
        r1.is_ok() || r2.is_ok()
    }
}

// ---------------------------------------------------------------------------
// Device friendly-name & process-name helpers
// ---------------------------------------------------------------------------

fn read_device_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let pwstr = dev.GetId().ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }
}

fn read_device_friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(pv) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
            return String::new();
        };
        propvariant_to_string(&pv)
    }
}

fn propvariant_to_string(pv: &PROPVARIANT) -> String {
    // PROPVARIANT implements Display/to_string in windows 0.58 for VT_LPWSTR
    pv.to_string().trim().to_string()
}

pub fn clean_device_name(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return "Audio".to_string();
    }
    if let (Some(open), Some(close)) = (s.find('('), s.rfind(')')) {
        if close > open + 1 {
            let prefix = s[..open].trim();
            let inside = s[open + 1..close].trim();
            let prefix_lower = prefix.to_lowercase();
            let is_generic_prefix = matches!(
                prefix_lower.as_str(),
                "altoparlanti"
                    | "speakers"
                    | "cuffie"
                    | "headphones"
                    | "headset"
                    | "auricolari"
                    | "microfono"
                    | "microphone"
                    | "linea in ingresso"
                    | "line in"
                    | "digital audio (s/pdif)"
                    | "dispositivo"
            ) || prefix_lower.starts_with("altoparlanti")
                || prefix_lower.starts_with("speakers")
                || prefix_lower.starts_with("microfono")
                || prefix_lower.starts_with("microphone")
                || prefix_lower.starts_with("cuffie")
                || prefix_lower.starts_with("headphones")
                || prefix_lower.starts_with("auricolari");

            let chosen = if is_generic_prefix { inside } else { prefix };
            let trimmed = chosen
                .trim_end_matches(" Wireless Controller")
                .trim_end_matches(" High Definition Audio")
                .trim_end_matches(" Audio")
                .trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    s.to_string()
}

fn process_name_from_pid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let exe = full.rsplit('\\').next().unwrap_or(&full);
        Some(normalize_app_process_name(exe))
    }
}

pub fn normalize_app_process_name(exe: &str) -> String {
    let stem = exe
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    let lower = stem.to_lowercase();
    match lower.as_str() {
        "spotify" => "Spotify".to_string(),
        "discord" | "discordptb" | "discordcanary" => "Discord".to_string(),
        "brave" => "Brave".to_string(),
        "chrome" => "Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "msedge" => "Edge".to_string(),
        "opera" | "opera_gx" => "Opera".to_string(),
        "vlc" => "VLC".to_string(),
        "steam" | "steamwebhelper" => "Steam".to_string(),
        "obs64" | "obs32" => "OBS Studio".to_string(),
        "telegram" => "Telegram".to_string(),
        "whatsapp" => "WhatsApp".to_string(),
        "tidal" => "TIDAL".to_string(),
        "applemusic" => "Apple Music".to_string(),
        "foobar2000" => "foobar2000".to_string(),
        "mpv" => "mpv".to_string(),
        "code" => "VS Code".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "App".to_string(),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Core Audio Endpoints & Session Enumeration
// ---------------------------------------------------------------------------

struct RenderEndpoints {
    device_id: String,
    device_name: String,
    volume: IAudioEndpointVolume,
    meter: Option<IAudioMeterInformation>,
    session_mgr: Option<IAudioSessionManager2>,
}

struct CaptureEndpoints {
    /// Il predefinito e quello delle chiamate: quando uno cambia si riprendono
    ids: (String, String),
    name: String,
    volume: IAudioEndpointVolume,
    meter: Option<IAudioMeterInformation>,
    /// Il microfono delle chiamate, quando non è lo stesso
    chiamate: Option<IAudioEndpointVolume>,
}

impl CaptureEndpoints {
    /// Muto solo se lo sono tutti: altrimenti qualcuno può ancora sentire.
    fn muto(&self) -> windows::core::Result<bool> {
        unsafe {
            let mut muto = self.volume.GetMute()?.as_bool();
            if let Some(c) = &self.chiamate {
                muto &= c.GetMute()?.as_bool();
            }
            Ok(muto)
        }
    }

    fn silenzia(&self, si: bool) -> windows::core::Result<()> {
        unsafe {
            self.volume.SetMute(si, std::ptr::null())?;
            if let Some(c) = &self.chiamate {
                c.SetMute(si, std::ptr::null())?;
            }
            Ok(())
        }
    }
}

fn acquire_enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

fn acquire_render_endpoints(enumerator: &IMMDeviceEnumerator) -> Option<RenderEndpoints> {
    unsafe {
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()?;
        let device_id = read_device_id(&device).unwrap_or_default();
        let device_name = clean_device_name(&read_device_friendly_name(&device));
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let meter: Option<IAudioMeterInformation> = device.Activate(CLSCTX_ALL, None).ok();
        let session_mgr: Option<IAudioSessionManager2> = device.Activate(CLSCTX_ALL, None).ok();
        Some(RenderEndpoints {
            device_id,
            device_name,
            volume,
            meter,
            session_mgr,
        })
    }
}

fn capture_ids(enumerator: &IMMDeviceEnumerator) -> (String, String) {
    let id = |role| unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, role).ok().and_then(|d| read_device_id(&d)).unwrap_or_default() };
    (id(eConsole), id(eCommunications))
}

fn acquire_capture_endpoints(enumerator: &IMMDeviceEnumerator) -> Option<CaptureEndpoints> {
    let ids = capture_ids(enumerator);
    unsafe {
        let device = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()?;
        let name = clean_device_name(&read_device_friendly_name(&device));
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let meter: Option<IAudioMeterInformation> = device.Activate(CLSCTX_ALL, None).ok();
        let chiamate = enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .ok()
            .filter(|_| ids.1 != ids.0)
            .and_then(|d| d.Activate(CLSCTX_ALL, None).ok());
        Some(CaptureEndpoints {
            ids,
            name,
            volume,
            meter,
            chiamate,
        })
    }
}

/// Il predefinito può cambiare in ogni momento (cuffie attaccate): prima di toccare il microfono si controlla.
fn segui_microfono(enumerator: &IMMDeviceEnumerator, capture: &mut Option<CaptureEndpoints>) {
    if capture.as_ref().is_some_and(|c| c.ids != capture_ids(enumerator)) {
        *capture = acquire_capture_endpoints(enumerator);
    }
}

fn enumerate_render_devices(
    enumerator: &IMMDeviceEnumerator,
    default_id: &str,
) -> Vec<AudioDeviceInfo> {
    let mut out = Vec::new();
    unsafe {
        let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let count = col.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = col.Item(i) else {
                continue;
            };
            let Some(id) = read_device_id(&dev) else {
                continue;
            };
            let name = clean_device_name(&read_device_friendly_name(&dev));
            let is_default = id == default_id;
            out.push(AudioDeviceInfo {
                id,
                name,
                is_default,
            });
        }
    }
    out
}

fn enumerate_app_sessions(mgr: &IAudioSessionManager2) -> Vec<AppAudioSession> {
    let self_pid = std::process::id();
    let mut by_pid: HashMap<u32, AppAudioSession> = HashMap::new();

    unsafe {
        let Ok(en) = mgr.GetSessionEnumerator() else {
            return Vec::new();
        };
        let count = en.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = en.GetSession(i) else {
                continue;
            };
            let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 || pid == self_pid {
                continue;
            }
            let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let volume = simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
            let muted = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let active = state == AudioSessionStateActive;

            let name = process_name_from_pid(pid).unwrap_or_else(|| {
                ctrl.GetDisplayName()
                    .ok()
                    .and_then(|p| {
                        let s = p.to_string().ok();
                        CoTaskMemFree(Some(p.0 as *const c_void));
                        s
                    })
                    .filter(|s| !s.trim().is_empty() && !s.starts_with('@'))
                    .unwrap_or_else(|| format!("App {}", pid))
            });

            by_pid
                .entry(pid)
                .and_modify(|existing| {
                    if active && !existing.active {
                        existing.active = true;
                        existing.volume = volume;
                        existing.muted = muted;
                    }
                })
                .or_insert(AppAudioSession {
                    pid,
                    name,
                    volume,
                    muted,
                    active,
                });
        }
    }

    let mut list: Vec<AppAudioSession> = by_pid.into_values().collect();
    list.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    list.truncate(6);
    list
}

fn mutate_app_session(
    mgr: &IAudioSessionManager2,
    target_pid: u32,
    set_vol: Option<f32>,
    toggle_mute: bool,
) {
    unsafe {
        let Ok(en) = mgr.GetSessionEnumerator() else {
            return;
        };
        let count = en.GetCount().unwrap_or(0);
        let mut desired_mute: Option<bool> = None;

        for i in 0..count {
            let Ok(ctrl) = en.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.GetProcessId().unwrap_or(0) != target_pid {
                continue;
            }
            let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            if let Some(v) = set_vol {
                let clamped = v.clamp(0.0, 1.0);
                if clamped > 0.005 {
                    let _ = simple.SetMute(false, std::ptr::null());
                }
                let _ = simple.SetMasterVolume(clamped, std::ptr::null());
            }
            if toggle_mute {
                let next = *desired_mute.get_or_insert_with(|| {
                    !simple.GetMute().map(|m| m.as_bool()).unwrap_or(false)
                });
                let _ = simple.SetMute(next, std::ptr::null());
            }
        }
    }
}

/// Computes 5 reactive EQ band envelopes (0..=1) driven by live stereo peak levels + transient energy.
pub struct EqAnalyzer {
    bands: [f32; 5],
    prev_peak: f32,
    phase: f32,
}

impl EqAnalyzer {
    pub fn new() -> Self {
        Self {
            bands: [0.0; 5],
            prev_peak: 0.0,
            phase: 0.0,
        }
    }

    pub fn update(&mut self, left: f32, right: f32, muted: bool, dt: f32) -> [f32; 5] {
        let dt = dt.clamp(0.005, 0.15);
        let peak = if muted {
            0.0
        } else {
            left.max(right).clamp(0.0, 1.0)
        };

        let energy = peak.powf(0.72);
        let transient = ((peak - self.prev_peak).max(0.0) * 3.0).clamp(0.0, 0.55);
        let stereo_diff = (left - right).clamp(-0.35, 0.35);
        self.prev_peak = peak;

        if energy > 0.015 {
            self.phase = (self.phase + dt * (5.5 + energy * 9.0)) % (std::f32::consts::TAU * 4.0);
        }

        let targets = if energy < 0.012 {
            [0.0; 5]
        } else {
            let p = self.phase;
            let b0 = (energy * (0.78 + 0.22 * (p * 0.85).sin().abs())
                + transient * 0.45
                + stereo_diff * 0.25)
                .clamp(0.08, 1.0);
            let b1 = (energy * (0.88 + 0.24 * (p * 1.15 + 0.9).sin().abs()) + transient * 0.55)
                .clamp(0.10, 1.0);
            let b2 = (energy * (0.96 + 0.20 * (p * 1.45 + 1.8).sin().abs()) + transient * 0.65)
                .clamp(0.12, 1.0);
            let b3 = (energy * (0.84 + 0.26 * (p * 1.75 + 2.7).sin().abs()) + transient * 0.48)
                .clamp(0.09, 1.0);
            let b4 = (energy * (0.70 + 0.28 * (p * 2.15 + 3.5).sin().abs())
                + transient * 0.35
                - stereo_diff * 0.25)
                .clamp(0.07, 1.0);
            [b0, b1, b2, b3, b4]
        };

        let attack = (1.0 - (-dt * 26.0).exp()).clamp(0.0, 1.0);
        let decay_rates = [8.5_f32, 9.5, 10.5, 11.5, 12.5];
        for i in 0..5 {
            let t = targets[i];
            if t >= self.bands[i] {
                self.bands[i] += (t - self.bands[i]) * attack;
            } else {
                let decay = (1.0 - (-dt * decay_rates[i]).exp()).clamp(0.0, 1.0);
                self.bands[i] += (t - self.bands[i]) * decay;
                if self.bands[i] < 0.004 {
                    self.bands[i] = 0.0;
                }
            }
        }
        self.bands
    }
}

fn read_stereo_peaks(meter: &IAudioMeterInformation) -> Option<(f32, f32, f32)> {
    unsafe {
        let peak = meter.GetPeakValue().ok()?.clamp(0.0, 1.0);
        if peak < 0.002 {
            return Some((0.0, 0.0, 0.0));
        }
        if let Ok(ch_count) = meter.GetMeteringChannelCount() {
            if ch_count >= 2 && ch_count <= 16 {
                let mut ch = vec![0.0_f32; ch_count as usize];
                if meter.GetChannelsPeakValues(&mut ch).is_ok() {
                    return Some((peak, ch[0].clamp(0.0, 1.0), ch[1].clamp(0.0, 1.0)));
                }
            }
        }
        Some((peak, peak, peak))
    }
}

pub fn spawn_audio_worker(data: SharedData, rx: Receiver<AudioCommand>) {
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let mut enumerator = acquire_enumerator();
        let mut render = enumerator.as_ref().and_then(acquire_render_endpoints);
        let mut capture = enumerator.as_ref().and_then(acquire_capture_endpoints);

        let mut last_reacquire = Instant::now();
        let mut last_device_scan = crate::fa(Duration::from_secs(10));
        let mut last_session_scan = crate::fa(Duration::from_secs(10));
        let mut last_active = crate::fa(Duration::from_secs(5));
        let mut last_step = Instant::now();
        let mut eq = EqAnalyzer::new();

        let mut initialized = false;
        let mut prev_vol: f32 = 0.5;
        let mut prev_muted = false;
        let mut cached_devices: Vec<AudioDeviceInfo> = Vec::new();

        loop {
            let now = Instant::now();
            if enumerator.is_none() && last_reacquire.elapsed() >= Duration::from_millis(750) {
                enumerator = acquire_enumerator();
                last_reacquire = now;
            }
            if let Some(ref en) = enumerator {
                if render.is_none() && last_reacquire.elapsed() >= Duration::from_millis(500) {
                    render = acquire_render_endpoints(en);
                    last_reacquire = now;
                }
                if capture.is_none() && last_device_scan.elapsed() >= Duration::from_secs(2) {
                    capture = acquire_capture_endpoints(en);
                }
            }

            let playing = data.lock().map(|g| g.media.playing).unwrap_or(false);
            let fast_mode = playing || last_active.elapsed() < Duration::from_millis(1600);
            let wait = if fast_mode {
                Duration::from_millis(33)
            } else {
                Duration::from_millis(120)
            };

            let first_cmd = match rx.recv_timeout(wait) {
                Ok(cmd) => Some(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };

            let mut pending = Vec::new();
            if let Some(c) = first_cmd {
                pending.push(c);
                while let Ok(more) = rx.try_recv() {
                    pending.push(more);
                }
            }

            let mut force_device_rescan = false;
            let mut force_session_rescan = false;

            if !pending.is_empty() {
                if let Some(ref en) = enumerator {
                    if render.is_none() {
                        render = acquire_render_endpoints(en);
                    }
                    if capture.is_none() {
                        capture = acquire_capture_endpoints(en);
                    }
                }

                for cmd in pending {
                    match cmd {
                        AudioCommand::SetVolume(v) => {
                            if let Some(ref ep) = render {
                                let clamped = v.clamp(0.0, 1.0);
                                let ok = unsafe {
                                    if clamped > 0.005 {
                                        let _ = ep.volume.SetMute(false, std::ptr::null());
                                    }
                                    ep.volume
                                        .SetMasterVolumeLevelScalar(clamped, std::ptr::null())
                                        .is_ok()
                                };
                                if !ok {
                                    render = None;
                                }
                            }
                        }
                        AudioCommand::AdjustVolume(delta) => {
                            if let Some(ref ep) = render {
                                let ok = unsafe {
                                    ep.volume
                                        .GetMasterVolumeLevelScalar()
                                        .and_then(|cur| {
                                            let next = (cur + delta).clamp(0.0, 1.0);
                                            if delta > 0.0 && next > 0.005 {
                                                let _ = ep.volume.SetMute(false, std::ptr::null());
                                            }
                                            ep.volume
                                                .SetMasterVolumeLevelScalar(next, std::ptr::null())
                                        })
                                        .is_ok()
                                };
                                if !ok {
                                    render = None;
                                }
                            }
                        }
                        AudioCommand::ToggleMute => {
                            if let Some(ref ep) = render {
                                let ok = unsafe {
                                    ep.volume
                                        .GetMute()
                                        .and_then(|m| {
                                            ep.volume.SetMute(!m.as_bool(), std::ptr::null())
                                        })
                                        .is_ok()
                                };
                                if !ok {
                                    render = None;
                                }
                            }
                        }
                        AudioCommand::SelectDevice(target_id) => {
                            if set_default_audio_endpoint(&target_id) {
                                let switched_name = cached_devices
                                    .iter()
                                    .find(|d| d.id == target_id)
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| "Audio".to_string());
                                render = enumerator.as_ref().and_then(acquire_render_endpoints);
                                force_device_rescan = true;
                                force_session_rescan = true;
                                if let Ok(mut guard) = data.lock() {
                                    guard.action_toast = tf("Uscita: {}", &[&switched_name]);
                                    guard.toast_seq = guard.toast_seq.wrapping_add(1);
                                }
                            }
                        }
                        AudioCommand::CycleDevice => {
                            if let Some(ref en) = enumerator {
                                let cur_id = render
                                    .as_ref()
                                    .map(|r| r.device_id.as_str())
                                    .unwrap_or("");
                                cached_devices = enumerate_render_devices(en, cur_id);
                                if cached_devices.len() > 1 {
                                    let idx = cached_devices
                                        .iter()
                                        .position(|d| d.is_default)
                                        .unwrap_or(0);
                                    let next = &cached_devices[(idx + 1) % cached_devices.len()];
                                    if set_default_audio_endpoint(&next.id) {
                                        let switched_name = next.name.clone();
                                        render = acquire_render_endpoints(en);
                                        force_device_rescan = true;
                                        force_session_rescan = true;
                                        if let Ok(mut guard) = data.lock() {
                                            guard.action_toast =
                                                tf("Uscita: {}", &[&switched_name]);
                                            guard.toast_seq = guard.toast_seq.wrapping_add(1);
                                        }
                                    }
                                }
                            }
                        }
                        AudioCommand::ToggleMicMute => {
                            if let Some(ref en) = enumerator {
                                segui_microfono(en, &mut capture);
                            }
                            if let Some(ref mic) = capture {
                                let toggled = mic.muto().and_then(|m| mic.silenzia(!m).map(|_| !m));
                                match toggled {
                                    Ok(now_muted) => {
                                        if let Ok(mut guard) = data.lock() {
                                            guard.mic.muted = now_muted;
                                            guard.action_toast = if now_muted {
                                                tr("Microfono silenziato").to_string()
                                            } else {
                                                tr("Microfono attivo").to_string()
                                            };
                                            guard.toast_seq = guard.toast_seq.wrapping_add(1);
                                        }
                                    }
                                    Err(_) => capture = None,
                                }
                            }
                        }
                        AudioCommand::SetMicVolume(v) => {
                            if let Some(ref en) = enumerator {
                                segui_microfono(en, &mut capture);
                            }
                            if let Some(ref mic) = capture {
                                let clamped = v.clamp(0.0, 1.0);
                                if clamped > 0.005 {
                                    let _ = mic.silenzia(false);
                                }
                                let ok = unsafe {
                                    mic.volume
                                        .SetMasterVolumeLevelScalar(clamped, std::ptr::null())
                                        .is_ok()
                                };
                                if !ok {
                                    capture = None;
                                }
                            }
                        }
                        AudioCommand::SetAppVolume(pid, vol) => {
                            if let Some(ref ep) = render {
                                if let Some(ref mgr) = ep.session_mgr {
                                    mutate_app_session(mgr, pid, Some(vol), false);
                                    force_session_rescan = true;
                                }
                            }
                        }
                        AudioCommand::ToggleAppMute(pid) => {
                            if let Some(ref ep) = render {
                                if let Some(ref mgr) = ep.session_mgr {
                                    mutate_app_session(mgr, pid, None, true);
                                    force_session_rescan = true;
                                }
                            }
                        }
                    }
                }
            }

            // Detect external default-device change & refresh device list every ~2.5s
            if force_device_rescan || last_device_scan.elapsed() >= Duration::from_millis(2500) {
                last_device_scan = Instant::now();
                if let Some(ref en) = enumerator {
                    segui_microfono(en, &mut capture);
                    let live_def_id = unsafe {
                        en.GetDefaultAudioEndpoint(eRender, eConsole)
                            .ok()
                            .and_then(|d| read_device_id(&d))
                            .unwrap_or_default()
                    };
                    if !live_def_id.is_empty()
                        && render.as_ref().map(|r| r.device_id.as_str()) != Some(&live_def_id)
                    {
                        render = acquire_render_endpoints(en);
                        force_session_rescan = true;
                    }
                    let def_id = render
                        .as_ref()
                        .map(|r| r.device_id.as_str())
                        .unwrap_or(&live_def_id);
                    cached_devices = enumerate_render_devices(en, def_id);

                    let active_name = render
                        .as_ref()
                        .map(|r| r.device_name.clone())
                        .or_else(|| {
                            cached_devices
                                .iter()
                                .find(|d| d.is_default)
                                .map(|d| d.name.clone())
                        })
                        .unwrap_or_default();

                    if let Ok(mut guard) = data.lock() {
                        guard.audio.devices = cached_devices.clone();
                        guard.audio.active_device_name = active_name;
                    }
                }
            }

            // Refresh per-app audio sessions every ~650ms (or immediately on app slider change)
            if force_session_rescan || last_session_scan.elapsed() >= Duration::from_millis(650) {
                last_session_scan = Instant::now();
                let sessions = render
                    .as_ref()
                    .and_then(|ep| ep.session_mgr.as_ref())
                    .map(enumerate_app_sessions)
                    .unwrap_or_default();
                if let Ok(mut guard) = data.lock() {
                    guard.audio.sessions = sessions;
                }
            }

            let dt = last_step.elapsed().as_secs_f32();
            last_step = Instant::now();

            // Poll master volume + live stereo peaks
            let mut read_ok = false;
            let mut vol = prev_vol;
            let mut muted = prev_muted;
            let mut peak = 0.0_f32;
            let mut left = 0.0_f32;
            let mut right = 0.0_f32;

            if let Some(ref ep) = render {
                unsafe {
                    if let (Ok(v), Ok(m)) = (
                        ep.volume.GetMasterVolumeLevelScalar(),
                        ep.volume.GetMute(),
                    ) {
                        vol = v.clamp(0.0, 1.0);
                        muted = m.as_bool();
                        read_ok = true;

                        if let Some(ref meter) = ep.meter {
                            if let Some((p, l, r)) = read_stereo_peaks(meter) {
                                peak = if muted { 0.0 } else { p };
                                left = l;
                                right = r;
                            }
                        }
                    }
                }
                if !read_ok {
                    render = None;
                }
            }

            if peak > 0.008 {
                last_active = Instant::now();
            }

            let bands = eq.update(left, right, muted, dt);

            // Poll microphone state (volume, mute, live peak)
            let mut mic_update: Option<(bool, String, f32, bool, f32)> = None;
            if let Some(ref mic) = capture {
                unsafe {
                    if let (Ok(mv), Ok(mm_bool)) = (
                        mic.volume.GetMasterVolumeLevelScalar(),
                        mic.muto(),
                    ) {
                        let mp = if mm_bool {
                            0.0
                        } else {
                            mic.meter
                                .as_ref()
                                .and_then(|m| m.GetPeakValue().ok())
                                .unwrap_or(0.0)
                                .clamp(0.0, 1.0)
                        };
                        mic_update = Some((true, mic.name.clone(), mv.clamp(0.0, 1.0), mm_bool, mp));
                    } else {
                        capture = None;
                        mic_update = Some((false, String::new(), 0.0, false, 0.0));
                    }
                }
            }

            if let Ok(mut guard) = data.lock() {
                if read_ok {
                    let changed =
                        initialized && ((vol - prev_vol).abs() > 0.005 || muted != prev_muted);
                    prev_vol = vol;
                    prev_muted = muted;
                    initialized = true;

                    guard.audio.volume = vol;
                    guard.audio.muted = muted;
                    guard.audio.peak = peak;
                    guard.audio.bands = bands;
                    if changed {
                        guard.audio.hud_seq = guard.audio.hud_seq.wrapping_add(1);
                    }
                } else {
                    guard.audio.peak = 0.0;
                    guard.audio.bands = bands;
                }

                if let Some((avail, name, mv, mm, mp)) = mic_update {
                    guard.mic.available = avail;
                    guard.mic.name = name;
                    guard.mic.volume = mv;
                    guard.mic.muted = mm;
                    guard.mic.peak = mp;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_analyzer_reacts_and_decays_to_zero() {
        let mut eq = EqAnalyzer::new();
        let active = eq.update(0.8, 0.7, false, 0.033);
        assert!(active.iter().all(|&b| b > 0.1));

        let mut bands = active;
        for _ in 0..45 {
            bands = eq.update(0.0, 0.0, false, 0.05);
        }
        assert!(bands.iter().all(|&b| b < 0.01));
    }

    #[test]
    fn eq_analyzer_respects_mute() {
        let mut eq = EqAnalyzer::new();
        let bands = eq.update(0.95, 0.95, true, 0.033);
        assert!(bands.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn clean_device_name_handles_real_windows_names() {
        assert_eq!(
            clean_device_name("Altoparlanti (PRO X 2 LIGHTSPEED)"),
            "PRO X 2 LIGHTSPEED"
        );
        assert_eq!(
            clean_device_name("Odyssey G5 (NVIDIA High Definition Audio)"),
            "Odyssey G5"
        );
        assert_eq!(
            clean_device_name("Altoparlanti (DualSense Edge Wireless Controller)"),
            "DualSense Edge"
        );
        assert_eq!(
            clean_device_name("Microfono (PRO X 2 LIGHTSPEED)"),
            "PRO X 2 LIGHTSPEED"
        );
    }

    #[test]
    fn normalize_process_names() {
        assert_eq!(normalize_app_process_name("Spotify.exe"), "Spotify");
        assert_eq!(normalize_app_process_name("Discord.exe"), "Discord");
        assert_eq!(normalize_app_process_name("brave.exe"), "Brave");
        assert_eq!(normalize_app_process_name("obs64.exe"), "OBS Studio");
    }
}
