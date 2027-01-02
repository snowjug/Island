#[path = "audio.rs"]
mod audio;
#[path = "backdrop.rs"]
pub(crate) mod backdrop;
#[path = "brightness.rs"]
mod brightness;
#[path = "config.rs"]
pub(crate) mod config;
#[path = "media.rs"]
pub mod media;
#[path = "notifications.rs"]
pub(crate) mod notifications;
#[path = "timer.rs"]
pub mod timer;
#[path = "tray.rs"]
mod tray;

use std::ffi::{c_char, c_void, CStr};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, FILETIME, HMODULE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{GetSystemTimes, CREATE_NO_WINDOW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};

use audio::AudioCommand;
use backdrop::BackdropCommand;
use brightness::BrightnessCommand;
use media::MediaCommand;
use notifications::NotifCommand;
use timer::TimerCommand;

use crate::lingua::{tf, tr};
use crate::state::{
    AppData, BackendCommand, DiskInfo, GpuStats, SharedData, WeatherInfo,
};

pub use audio::normalize_app_process_name as nome_programma;
pub use backdrop::set_capture_exclusion;
pub use config::primo_avvio;
pub use tray::{
    acquire_single_instance, restart_self, tray_add, tray_context_menu, tray_remove,
    SingleInstanceGuard,
};

const HISTORY_LEN: usize = 32;

// ---------------------------------------------------------------------------
// Dynamic NVML loader (zero child processes, ~0.1ms GPU telemetry on RTX 5070)
// ---------------------------------------------------------------------------

type NvmlReturn = u32;
type NvmlDevice = *mut c_void;

const NVML_SUCCESS: NvmlReturn = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> NvmlReturn;
type FnNvmlShutdown = unsafe extern "C" fn() -> NvmlReturn;
type FnNvmlGetHandle = unsafe extern "C" fn(u32, *mut NvmlDevice) -> NvmlReturn;
type FnNvmlGetName = unsafe extern "C" fn(NvmlDevice, *mut c_char, u32) -> NvmlReturn;
type FnNvmlGetTemp = unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> NvmlReturn;
type FnNvmlGetUtil = unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn;
type FnNvmlGetMem = unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn;
type FnNvmlGetPower = unsafe extern "C" fn(NvmlDevice, *mut u32) -> NvmlReturn;
type FnNvmlGetFan = unsafe extern "C" fn(NvmlDevice, *mut u32) -> NvmlReturn;

struct NvmlClient {
    lib: HMODULE,
    device: NvmlDevice,
    gpu_name: String,
    shutdown: FnNvmlShutdown,
    get_temp: FnNvmlGetTemp,
    get_util: FnNvmlGetUtil,
    get_mem: Option<FnNvmlGetMem>,
    get_power: Option<FnNvmlGetPower>,
    get_fan: Option<FnNvmlGetFan>,
}

impl NvmlClient {
    fn try_load() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryW(w!("nvml.dll"))
                .or_else(|_| {
                    LoadLibraryW(w!(
                        "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll"
                    ))
                })
                .ok()?;

            let init: FnNvmlInit = std::mem::transmute(GetProcAddress(lib, s!("nvmlInit_v2"))?);
            let shutdown: FnNvmlShutdown =
                std::mem::transmute(GetProcAddress(lib, s!("nvmlShutdown"))?);
            let get_handle: FnNvmlGetHandle = std::mem::transmute(GetProcAddress(
                lib,
                s!("nvmlDeviceGetHandleByIndex_v2"),
            )?);
            let get_temp: FnNvmlGetTemp =
                std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetTemperature"))?);
            let get_util: FnNvmlGetUtil =
                std::mem::transmute(GetProcAddress(lib, s!("nvmlDeviceGetUtilizationRates"))?);

            let get_name: Option<FnNvmlGetName> =
                GetProcAddress(lib, s!("nvmlDeviceGetName")).map(|p| std::mem::transmute(p));
            let get_mem: Option<FnNvmlGetMem> =
                GetProcAddress(lib, s!("nvmlDeviceGetMemoryInfo")).map(|p| std::mem::transmute(p));
            let get_power: Option<FnNvmlGetPower> =
                GetProcAddress(lib, s!("nvmlDeviceGetPowerUsage")).map(|p| std::mem::transmute(p));
            let get_fan: Option<FnNvmlGetFan> =
                GetProcAddress(lib, s!("nvmlDeviceGetFanSpeed")).map(|p| std::mem::transmute(p));

            if init() != NVML_SUCCESS {
                let _ = FreeLibrary(lib);
                return None;
            }

            let mut device: NvmlDevice = std::ptr::null_mut();
            if get_handle(0, &mut device) != NVML_SUCCESS || device.is_null() {
                let _ = shutdown();
                let _ = FreeLibrary(lib);
                return None;
            }

            let mut gpu_name = "NVIDIA GPU".to_string();
            if let Some(f_name) = get_name {
                let mut buf = [0u8; 96];
                if f_name(device, buf.as_mut_ptr() as *mut c_char, buf.len() as u32) == NVML_SUCCESS
                {
                    if let Ok(s) = CStr::from_ptr(buf.as_ptr() as *const c_char).to_str() {
                        gpu_name = shorten_gpu_name(s);
                    }
                }
            }

            Some(Self {
                lib,
                device,
                gpu_name,
                shutdown,
                get_temp,
                get_util,
                get_mem,
                get_power,
                get_fan,
            })
        }
    }

    fn poll(&self) -> Option<GpuStats> {
        unsafe {
            let mut temp = 0u32;
            if (self.get_temp)(self.device, NVML_TEMPERATURE_GPU, &mut temp) != NVML_SUCCESS {
                return None;
            }
            let mut util = NvmlUtilization::default();
            let _ = (self.get_util)(self.device, &mut util);

            let mut vram_used_gb = 0.0_f32;
            let mut vram_total_gb = 0.0_f32;
            if let Some(f_mem) = self.get_mem {
                let mut mem = NvmlMemory::default();
                if f_mem(self.device, &mut mem) == NVML_SUCCESS {
                    let gb = 1024.0 * 1024.0 * 1024.0;
                    vram_used_gb = (mem.used as f64 / gb) as f32;
                    vram_total_gb = (mem.total as f64 / gb) as f32;
                }
            }

            let mut power_w = 0i32;
            if let Some(f_pow) = self.get_power {
                let mut mw = 0u32;
                if f_pow(self.device, &mut mw) == NVML_SUCCESS {
                    power_w = (mw as f32 / 1000.0).round() as i32;
                }
            }

            let mut fan_pct = 0i32;
            if let Some(f_fan) = self.get_fan {
                let mut fan = 0u32;
                if f_fan(self.device, &mut fan) == NVML_SUCCESS {
                    fan_pct = fan.min(100) as i32;
                }
            }

            Some(GpuStats {
                available: true,
                name: self.gpu_name.clone(),
                temp_c: temp as i32,
                util_pct: util.gpu.min(100) as i32,
                power_w,
                fan_pct,
                vram_used_gb,
                vram_total_gb,
            })
        }
    }
}

impl Drop for NvmlClient {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.lib);
        }
    }
}

fn shorten_gpu_name(raw: &str) -> String {
    let s = raw.trim();
    for prefix in ["NVIDIA GeForce ", "NVIDIA ", "GeForce "] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    s.to_string()
}

/// Senza scheda NVIDIA il programma non c'è: inutile cercarlo ogni tre secondi.
static SMI_MANCA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn read_gpu_fallback_smi() -> GpuStats {
    if SMI_MANCA.load(std::sync::atomic::Ordering::Relaxed) {
        return GpuStats::default();
    }
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,temperature.gpu,utilization.gpu,power.draw,fan.speed,memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output();

    if output.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        SMI_MANCA.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if let Ok(out) = output {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = s.lines().next() {
                let parts: Vec<&str> = line.split(',').map(|p| p.trim()).collect();
                if parts.len() >= 7 {
                    return GpuStats {
                        available: true,
                        name: shorten_gpu_name(parts[0]),
                        temp_c: parts[1].parse::<f32>().unwrap_or(0.0).round() as i32,
                        util_pct: parts[2].parse::<f32>().unwrap_or(0.0).round() as i32,
                        power_w: parts[3].parse::<f32>().unwrap_or(0.0).round() as i32,
                        fan_pct: parts[4].parse::<f32>().unwrap_or(0.0).round() as i32,
                        vram_used_gb: parts[5].parse::<f32>().unwrap_or(0.0) / 1024.0,
                        vram_total_gb: parts[6].parse::<f32>().unwrap_or(0.0) / 1024.0,
                    };
                }
            }
        }
    }
    GpuStats::default()
}

// ---------------------------------------------------------------------------
// CPU, RAM, Disks, Network, Clock
// ---------------------------------------------------------------------------

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_ram() -> (f32, f32, i32) {
    unsafe {
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            let total = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let avail = ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let used = (total - avail).max(0.0);
            return (used as f32, total as f32, ms.dwMemoryLoad as i32);
        }
    }
    (0.0, 32.0, 0)
}

fn read_single_disk(mount: &str) -> Option<DiskInfo> {
    let root = format!("{}\\\0", mount);
    let wide: Vec<u16> = root.encode_utf16().collect();
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    unsafe {
        if GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total),
            Some(&mut total_free),
        )
        .is_ok()
            && total > 0
        {
            let gb = 1024.0 * 1024.0 * 1024.0;
            return Some(DiskInfo {
                mount: mount.to_string(),
                free_gb: (free_avail as f64 / gb) as f32,
                total_gb: (total as f64 / gb) as f32,
            });
        }
    }
    None
}

/// Di quelli interni, o che si comportano così: non chiavette, CD e cartelle di rete.
const FISSO: u32 = 3;

fn read_disks() -> Vec<DiskInfo> {
    let ci_sono = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| ci_sono >> i & 1 == 1)
        .map(|i| format!("{}:", (b'A' + i) as char))
        .filter(|m| unsafe { GetDriveTypeW(&windows::core::HSTRING::from(format!("{m}\\"))) } == FISSO)
        .filter_map(|m| read_single_disk(&m))
        .collect()
}

/// Reads cumulative (in_octets, out_octets) across active physical hardware NICs via Win32 GetIfTable2.
fn read_network_octets() -> Option<(u64, u64)> {
    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table_ptr).is_err() || table_ptr.is_null() {
            return None;
        }
        let num = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), num);

        let mut in_bytes = 0u64;
        let mut out_bytes = 0u64;
        for row in rows {
            if row.OperStatus != IfOperStatusUp {
                continue;
            }
            // Skip loopback (24) and software tunnel (131) interfaces
            if row.Type == 24 || row.Type == 131 {
                continue;
            }
            // HardwareInterface (bit 0) == 1 && FilterInterface (bit 1) == 0 avoids double-counting NDIS filters
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let is_hw = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if is_hw && !is_filter {
                in_bytes = in_bytes.saturating_add(row.InOctets);
                out_bytes = out_bytes.saturating_add(row.OutOctets);
            }
        }
        FreeMibTable(table_ptr as *const c_void);
        Some((in_bytes, out_bytes))
    }
}

/// Orologio a 12 ore
pub static ORE12: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 0 = domenica
pub fn giorno(i: usize) -> &'static str {
    let n = if crate::lingua::italiano() { ["Dom", "Lun", "Mar", "Mer", "Gio", "Ven", "Sab"] } else { ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] };
    n.get(i).copied().unwrap_or("")
}

/// Ora e minuti come li vuole chi guarda.
pub fn ora(h: u16, m: u16) -> String {
    if ORE12.load(std::sync::atomic::Ordering::Relaxed) { format!("{}:{:02}", (h + 11) % 12 + 1, m) } else { format!("{h:02}:{m:02}") }
}

/// Secondi dalla mezzanotte.
pub fn secondi_del_giorno() -> u32 {
    // Nelle foto l'ora è sempre quella
    #[cfg(feature = "banco")]
    if std::env::var_os("NOVITA").is_some() {
        return (21 * 60 + 47) * 60;
    }
    let st = unsafe { GetLocalTime() };
    st.wHour as u32 * 3600 + st.wMinute as u32 * 60 + st.wSecond as u32
}

pub fn read_clock() -> (String, String) {
    let st = unsafe { GetLocalTime() };
    let it = crate::lingua::italiano();
    let months = if it {
        ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"]
    } else {
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    };
    let day = giorno(st.wDayOfWeek as usize);
    let mon = months.get((st.wMonth as usize).wrapping_sub(1)).copied().unwrap_or("");
    (ora(st.wHour, st.wMinute), format!("{} {} {}", day, st.wDay, mon))
}

fn push_history(buf: &mut Vec<f32>, val: f32) {
    if buf.len() >= HISTORY_LEN {
        buf.remove(0);
    }
    buf.push(val);
}

// ---------------------------------------------------------------------------
// Weather (Open-Meteo)
// ---------------------------------------------------------------------------

pub fn wmo_desc(code: i32) -> &'static str {
    match code {
        0 => tr("Sereno"),
        1 => tr("Quasi sereno"),
        2 => tr("Poco nuvoloso"),
        3 => tr("Nuvoloso"),
        45 | 48 => tr("Nebbia"),
        51 | 53 | 55 => tr("Pioviggine"),
        56 | 57 => tr("Pioviggine gelata"),
        61 | 63 | 65 => tr("Pioggia"),
        66 | 67 => tr("Pioggia gelata"),
        71 | 73 | 75 | 77 => tr("Neve"),
        80 | 81 | 82 => tr("Rovesci"),
        85 | 86 => tr("Rovesci di neve"),
        95 | 96 | 99 => tr("Temporale"),
        _ => tr("Variabile"),
    }
}

/// Quante ore e quanti giorni di previsioni.
pub const ORE: usize = 8;
pub const GIORNI: usize = 5;

fn fetch_weather() -> Option<WeatherInfo> {
    let l = crate::luogo::carica()?;
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m&hourly=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=6",
        l.lat, l.lon
    );
    let resp = ureq::get(&url)
        .timeout(Duration::from_secs(7))
        .set("User-Agent", concat!("Island/", env!("CARGO_PKG_VERSION")))
        .call()
        .ok()?;
    leggi_meteo(&resp.into_json().ok()?, l.nome)
}

/// Domenica = 0, da "2026-12-30".
fn della_settimana(data: &str) -> Option<u8> {
    let mut p = data.split(['-', 'T']).map_while(|s| s.parse::<usize>().ok());
    let (a, m, g) = (p.next()?, p.next()?, p.next()?);
    let a = if m < 3 { a - 1 } else { a };
    Some(((a + a / 4 - a / 100 + a / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4].get(m.checked_sub(1)?)? + g) % 7) as u8)
}

fn leggi_meteo(v: &serde_json::Value, citta: String) -> Option<WeatherInfo> {
    let cur = v.get("current")?;
    let daily = v.get("daily")?;
    let temp = cur.get("temperature_2m")?.as_f64()?.round() as i32;
    let feels = cur
        .get("apparent_temperature")
        .and_then(|x| x.as_f64())
        .map(|x| x.round() as i32)
        .unwrap_or(temp);
    let hum = cur.get("relative_humidity_2m")?.as_f64()?.round() as i32;
    let wind = cur.get("wind_speed_10m")?.as_f64()?.round() as i32;
    let code = cur.get("weather_code")?.as_i64()? as i32;
    let is_day = cur.get("is_day").and_then(|x| x.as_i64()).unwrap_or(1) != 0;
    let min_c = daily
        .get("temperature_2m_min")?
        .get(0)?
        .as_f64()?
        .round() as i32;
    let max_c = daily
        .get("temperature_2m_max")?
        .get(0)?
        .as_f64()?
        .round() as i32;
    // Una ogni due ore, a partire dalla prossima
    let n = |x: &serde_json::Value| x.as_f64().map(|x| x.round() as i32);
    let per_ora = v.get("hourly");
    let ore = per_ora.and_then(|h| {
        let adesso = cur.get("time")?.as_str()?;
        let i = h["time"].as_array()?.iter().position(|t| t.as_str().is_some_and(|t| t > adesso))?;
        Some((0..ORE).map_while(|k| {
            let i = i + 2 * k;
            Some((h["time"][i].as_str()?.get(11..13)?.parse().ok()?, n(&h["weather_code"][i])?, n(&h["is_day"][i])? != 0, n(&h["temperature_2m"][i])?))
        }).collect::<Vec<_>>())
    }).unwrap_or_default();
    let giorni: Vec<_> = (1..=GIORNI).map_while(|i| {
        Some((della_settimana(daily["time"][i].as_str()?)?, n(&daily["weather_code"][i])?, n(&daily["temperature_2m_min"][i])?, n(&daily["temperature_2m_max"][i])?))
    }).collect();
    Some(WeatherInfo {
        ore: ore.into(),
        giorni: giorni.into(),
        available: true,
        city: citta,
        temp_c: temp,
        feels_like_c: feels,
        min_c,
        max_c,
        humidity: hum,
        wind_kmh: wind,
        wmo_code: code,
        is_day,
        desc: wmo_desc(code).to_string(),
    })
}

// ---------------------------------------------------------------------------
// Quick Actions (native Win32 ShellExecuteW — zero console windows!)
// ---------------------------------------------------------------------------

pub fn shell_open(target: &str) -> bool {
    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let hinst = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
        (hinst.0 as isize) > 32
    }
}

#[link(name = "kernel32")]
extern "system" {
    /// 0x80000000 = resta valido, 1 = sistema, 2 = schermo
    fn SetThreadExecutionState(cosa: u32) -> u32;
}

fn send_win_combo(key: u16) {
    manda_tasti(&[(VK_LWIN.0, false), (key, false), (key, true), (VK_LWIN.0, true)]);
}

/// Un tasto che non esiste su nessuna tastiera.
pub fn tasto_a_vuoto() {
    manda_tasti(&[(0xE8, false), (0xE8, true)]);
}

fn manda_tasti(tasti: &[(u16, bool)]) {
    let mk = |&(vk, up): &(u16, bool)| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    };
    let inputs: Vec<INPUT> = tasti.iter().map(mk).collect();
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Legge un numero dalla memoria condivisa di MSI Afterburner: Windows da solo non dà la temperatura
/// della CPU senza un driver apposito.
fn temperatura_cpu() -> Option<i32> {
    use windows::Win32::System::Memory::{MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ, MEMORY_BASIC_INFORMATION};
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ.0, false, w!("MAHMSharedMemory")).ok()?;
        let vista = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        let mut trovata = None;
        if !vista.Value.is_null() {
            let mut info = MEMORY_BASIC_INFORMATION::default();
            VirtualQuery(Some(vista.Value), &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>());
            let dati = std::slice::from_raw_parts(vista.Value as *const u8, info.RegionSize);
            let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            trovata = cerca_temperatura(dati, ora);
            let _ = UnmapViewOfFile(vista);
        }
        let _ = windows::Win32::Foundation::CloseHandle(h);
        trovata
    }
}

fn cerca_temperatura(dati: &[u8], ora: u64) -> Option<i32> {
    let u = |o: usize| Some(u32::from_le_bytes(dati.get(o..o + 4)?.try_into().ok()?));
    // "MAHM", e valori aggiornati da poco
    if u(0)? != 0x4D41_484D || ora.abs_diff(u(20)? as u64) > 30 {
        return None;
    }
    let (testa, n, passo) = (u(8)? as usize, u(12)? as usize, u(16)? as usize);
    for i in 0..n.min(512) {
        let b = testa + i * passo;
        if dati.get(b..b + 16)? == b"CPU temperature\0" {
            let v = f32::from_bits(u(b + 1300)?);
            return (v > 0.0 && v < 130.0).then_some(v.round() as i32);
        }
    }
    None
}

pub fn set_toast(data: &SharedData, msg: impl Into<String>) {
    if let Ok(mut guard) = data.lock() {
        guard.action_toast = msg.into();
        guard.toast_seq = guard.toast_seq.wrapping_add(1);
    }
}

// ---------------------------------------------------------------------------
// Public Entrypoints (exact contract with src/main.rs)
// ---------------------------------------------------------------------------

pub fn init_app_data() -> SharedData {
    let mut app = AppData::default();
    app.config = config::load_config();
    // Prima di tutto: da qui in poi si scrivono già ora e testi
    crate::lingua::imposta(app.config.lingua);
    crate::lingua::usa_fahrenheit(app.config.fahrenheit);
    crate::animation::animazioni(app.config.animazioni);
    ORE12.store(app.config.ore12, std::sync::atomic::Ordering::Relaxed);
    app.ripiano = crate::ripiano::carica();
    let (hhmm, date_short) = read_clock();
    app.clock_hhmm = hhmm;
    app.date_short = date_short;
    let (ram_used, ram_total, ram_pct) = read_ram();
    app.ram_used_gb = ram_used;
    app.ram_total_gb = ram_total;
    app.ram_pct = ram_pct;
    app.disks = read_disks();
    Arc::new(Mutex::new(app))
}

pub fn spawn_background_workers(data: SharedData) -> Sender<BackendCommand> {
    crate::eventi::avvia(data.clone());
    crate::t3::avvia(data.clone());
    crate::attese::avvia(data.clone());
    crate::agenti::avvia(data.clone());
    crate::parole::avvia(data.clone());
    crate::gioco::avvia(data.clone());
    crate::processi::avvia(data.clone());
    let aggiorna = data.clone();
    // 1. Hardware telemetry + clock + network monitor (every 1.5 seconds)
    {
        let data = data.clone();
        thread::spawn(move || {
            let mut nvml = NvmlClient::try_load();
            let mut prev_idle = 0u64;
            let mut prev_total = 0u64;
            let mut has_cpu_prev = false;
            unsafe {
                let mut idle_ft = FILETIME::default();
                let mut kern_ft = FILETIME::default();
                let mut user_ft = FILETIME::default();
                if GetSystemTimes(Some(&mut idle_ft), Some(&mut kern_ft), Some(&mut user_ft))
                    .is_ok()
                {
                    prev_idle = filetime_to_u64(idle_ft);
                    prev_total = filetime_to_u64(kern_ft) + filetime_to_u64(user_ft);
                    has_cpu_prev = true;
                }
            }

            let mut prev_net: Option<(u64, u64, Instant)> =
                read_network_octets().map(|(i, o)| (i, o, Instant::now()));
            thread::sleep(Duration::from_millis(250));
            let mut tick = 0u32;

            loop {
                let cpu_temp = temperatura_cpu();
                let notturna = crate::notturna::accesa();
                let mut idle_ft = FILETIME::default();
                let mut kern_ft = FILETIME::default();
                let mut user_ft = FILETIME::default();
                let mut cpu_pct = 0i32;
                unsafe {
                    if GetSystemTimes(Some(&mut idle_ft), Some(&mut kern_ft), Some(&mut user_ft))
                        .is_ok()
                    {
                        let idle = filetime_to_u64(idle_ft);
                        let total = filetime_to_u64(kern_ft) + filetime_to_u64(user_ft);
                        if has_cpu_prev && total > prev_total {
                            let di = idle.saturating_sub(prev_idle);
                            let dt = total.saturating_sub(prev_total);
                            cpu_pct = (((1.0 - (di as f64 / dt as f64)) * 100.0).round() as i32)
                                .clamp(0, 100);
                        }
                        prev_idle = idle;
                        prev_total = total;
                        has_cpu_prev = true;
                    }
                }

                let (ram_used, ram_total, ram_pct) = read_ram();

                // NVML può cadere per un attimo (driver aggiornato, scheda spenta): ogni minuto si riprova
                if nvml.is_none() && tick % 40 == 39 {
                    nvml = NvmlClient::try_load();
                }

                let gpu = if let Some(ref client) = nvml {
                    match client.poll() {
                        Some(stats) => stats,
                        None => {
                            nvml = None;
                            read_gpu_fallback_smi()
                        }
                    }
                } else if tick % 2 == 0 {
                    read_gpu_fallback_smi()
                } else {
                    data.lock().map(|g| g.gpu.clone()).unwrap_or_default()
                };

                let mut net_down_mbps = 0.0_f32;
                let mut net_up_mbps = 0.0_f32;
                if let Some((in_b, out_b)) = read_network_octets() {
                    let now = Instant::now();
                    if let Some((p_in, p_out, p_time)) = prev_net {
                        let dt = p_time.elapsed().as_secs_f64();
                        if dt > 0.1 {
                            let din = in_b.saturating_sub(p_in) as f64;
                            let dout = out_b.saturating_sub(p_out) as f64;
                            net_down_mbps = ((din * 8.0) / (dt * 1_000_000.0)) as f32;
                            net_up_mbps = ((dout * 8.0) / (dt * 1_000_000.0)) as f32;
                        }
                    }
                    prev_net = Some((in_b, out_b, now));
                }

                let (hhmm, date_short) = read_clock();
                let disks = if tick % 20 == 0 {
                    Some(read_disks())
                } else {
                    None
                };

                if let Ok(mut guard) = data.lock() {
                    guard.cpu_pct = cpu_pct;
                    guard.cpu_temp = cpu_temp;
                    guard.notturna = notturna;
                    push_history(&mut guard.cpu_history, cpu_pct as f32);

                    guard.gpu = gpu;
                    let gpu_util = if guard.gpu.available {
                        guard.gpu.util_pct as f32
                    } else {
                        0.0
                    };
                    push_history(&mut guard.gpu_history, gpu_util);
                    let watt = guard.gpu.power_w as f32;
                    push_history(&mut guard.watt_history, watt);

                    guard.net_down_mbps = net_down_mbps;
                    guard.net_up_mbps = net_up_mbps;
                    push_history(&mut guard.net_history, net_down_mbps + net_up_mbps);

                    guard.ram_used_gb = ram_used;
                    guard.ram_total_gb = ram_total;
                    guard.ram_pct = ram_pct;
                    guard.clock_hhmm = hhmm;
                    guard.date_short = date_short;
                    if let Some(d) = disks {
                        guard.disks = d;
                    }
                }

                tick = tick.wrapping_add(1);
                thread::sleep(Duration::from_millis(1500));
            }
        });
    }

    // 2. Weather worker (città scelta dall'utente; retries in 60s if offline, refreshes every 15m when online)
    {
        let data = data.clone();
        thread::spawn(move || loop {
            match fetch_weather() {
                Some(w) => {
                    if let Ok(mut guard) = data.lock() {
                        guard.weather = w;
                    }
                    crate::luogo::aspetta(Duration::from_secs(900));
                }
                None => {
                    if let Ok(mut guard) = data.lock() {
                        if !guard.weather.available {
                            guard.weather.desc = if crate::luogo::carica().is_none() { crate::state::SENZA_CITTA } else { "Offline" }.to_string();
                        }
                    }
                    crate::luogo::aspetta(Duration::from_secs(60));
                }
            }
        });
    }

    // 3. Dedicated Media (WinRT SMTC + WIC Album Art), Audio (Core Audio COM), Timer workers
    let (media_tx, media_rx) = mpsc::channel::<MediaCommand>();
    media::spawn_media_worker(data.clone(), media_rx);

    let (audio_tx, audio_rx) = mpsc::channel::<AudioCommand>();
    audio::spawn_audio_worker(data.clone(), audio_rx);

    let (brightness_tx, brightness_rx) = mpsc::channel::<BrightnessCommand>();
    brightness::spawn_brightness_worker(data.clone(), brightness_rx);

    let (backdrop_tx, backdrop_rx) = mpsc::channel::<BackdropCommand>();
    backdrop::spawn_backdrop_worker(data.clone(), backdrop_rx);

    let (notif_tx, notif_rx) = mpsc::channel::<NotifCommand>();
    notifications::spawn_notification_worker(data.clone(), notif_tx.clone(), notif_rx);

    let (timer_tx, timer_rx) = mpsc::channel::<TimerCommand>();
    timer::spawn_timer_worker(data.clone(), timer_rx);

    // 4. Unified non-blocking BackendCommand dispatcher
    let (cmd_tx, cmd_rx) = mpsc::channel::<BackendCommand>();
    {
        let data = data.clone();
        thread::spawn(move || {
            while let Ok(cmd) = cmd_rx.recv() {
                match cmd {
                    BackendCommand::MediaPlayPause => {
                        let _ = media_tx.send(MediaCommand::PlayPause);
                    }
                    BackendCommand::MediaNext => {
                        let _ = media_tx.send(MediaCommand::Next);
                    }
                    BackendCommand::MediaPrev => {
                        let _ = media_tx.send(MediaCommand::Prev);
                    }
                    BackendCommand::MediaSeekRatio(r) => {
                        let _ = media_tx.send(MediaCommand::SeekRatio(r));
                    }
                    BackendCommand::SetVolume(v) => {
                        let _ = audio_tx.send(AudioCommand::SetVolume(v));
                    }
                    BackendCommand::AdjustVolume(d) => {
                        let _ = audio_tx.send(AudioCommand::AdjustVolume(d));
                    }
                    BackendCommand::ToggleMute => {
                        let _ = audio_tx.send(AudioCommand::ToggleMute);
                    }
                    BackendCommand::SetBrightness(v) => {
                        let _ = brightness_tx.send(BrightnessCommand::Set(v));
                    }
                    BackendCommand::AdjustBrightness(d) => {
                        let _ = brightness_tx.send(BrightnessCommand::Adjust(d));
                    }
                    BackendCommand::SelectAudioDevice(id) => {
                        let _ = audio_tx.send(AudioCommand::SelectDevice(id));
                    }
                    BackendCommand::CycleAudioDevice => {
                        let _ = audio_tx.send(AudioCommand::CycleDevice);
                    }
                    BackendCommand::ToggleMicMute => {
                        let _ = audio_tx.send(AudioCommand::ToggleMicMute);
                    }
                    BackendCommand::SetMicVolume(v) => {
                        let _ = audio_tx.send(AudioCommand::SetMicVolume(v));
                    }
                    BackendCommand::SetAppVolume(pid, v) => {
                        let _ = audio_tx.send(AudioCommand::SetAppVolume(pid, v));
                    }
                    BackendCommand::ToggleAppMute(pid) => {
                        let _ = audio_tx.send(AudioCommand::ToggleAppMute(pid));
                    }
                    BackendCommand::Notturna => {
                        // Dal pacchetto il registro di Windows si legge soltanto: si apre la sua pagina
                        let fatto = if crate::pacchetto::impacchettato() { None } else { crate::notturna::cambia() };
                        match fatto {
                            Some(si) => {
                                if let Ok(mut g) = data.lock() {
                                    g.notturna = Some(si);
                                }
                                crate::sveglia();
                            }
                            // Formato sconosciuto: almeno la pagina giusta
                            None => {
                                shell_open("ms-settings:nightlight");
                            }
                        }
                    }
                    BackendCommand::TimerStartPause => {
                        let _ = timer_tx.send(TimerCommand::StartPause);
                    }
                    BackendCommand::TimerReset => {
                        let _ = timer_tx.send(TimerCommand::Reset);
                    }
                    BackendCommand::TimerSetPreset(secs) => {
                        let _ = timer_tx.send(TimerCommand::SetPreset(secs));
                    }
                    BackendCommand::TimerAddMinute => {
                        let _ = timer_tx.send(TimerCommand::AddMinute);
                    }
                    BackendCommand::TimerAvvia(secs, etichetta) => {
                        let _ = timer_tx.send(TimerCommand::Avvia(secs, etichetta));
                    }
                    BackendCommand::QuickSnippingTool => {
                        let _ = shell_open("ms-screenclip:");
                        set_toast(&data, tr("Cattura schermo"));
                    }
                    BackendCommand::QuickTaskManager => {
                        let _ = shell_open("taskmgr.exe");
                        set_toast(&data, tr("Gestione Attività"));
                    }
                    BackendCommand::Sveglio(si) => {
                        // Vale finché vive questo thread, cioè finché il notch è aperto
                        unsafe {
                            SetThreadExecutionState(if si { 0x8000_0003 } else { 0x8000_0000 });
                        }
                    }
                    BackendCommand::ChiudiProcesso(nome, fase) => crate::processi::chiudi(&nome, fase),
                    BackendCommand::SalvaConfig => {
                        let copia = data.lock().ok().map(|g| g.config.clone());
                        if let Some(c) = copia {
                            config::save_config(&c);
                        }
                    }
                    BackendCommand::SetBackdropRegion { x, y, w, h } => {
                        let _ = backdrop_tx.send(BackdropCommand::Region { x, y, w, h });
                    }
                    BackendCommand::SetBackdropActive(a) => {
                        let _ = backdrop_tx.send(BackdropCommand::Active(a));
                    }
                    BackendCommand::RefreshBackdrop => {
                        let _ = backdrop_tx.send(BackdropCommand::Refresh);
                    }
                    BackendCommand::DismissNotification(id) => {
                        let _ = notif_tx.send(NotifCommand::Dismiss(id));
                    }
                    BackendCommand::ClearAllNotifications => {
                        let _ = notif_tx.send(NotifCommand::ClearAll);
                    }
                    BackendCommand::MarkNotificationsRead => {
                        let _ = notif_tx.send(NotifCommand::MarkRead);
                    }
                    BackendCommand::ActivateNotificationApp(id) => {
                        let (riga, n) = data.lock().map(|mut g| {
                            let riga = crate::t3::da_riga(&g, id);
                            if let Some(t) = &riga {
                                crate::t3::vista(&mut g, t);
                            }
                            (riga, g.notifications.items.iter().find(|i| i.id == id).cloned())
                        }).unwrap_or_default();
                        match riga {
                            Some(t) if crate::attese::e_di_qui(&t) => crate::attese::vai(&t, &data),
                            Some(t) => {
                                if let Some(l) = crate::t3::collegamento(&t) {
                                    crate::t3::apri(&l);
                                }
                            }
                            None => {}
                        }
                        if let Some(n) = n {
                            let _ = notif_tx.send(NotifCommand::Dismiss(id));
                            let data = data.clone();
                            // Il programma può essere lento a rispondere
                            thread::spawn(move || {
                                if !crate::avvisi::apri(&n.app_id, &n.attiva, n.protocollo, shell_open) {
                                    set_toast(&data, tf("{} non si può aprire da qui", &[&n.app_name]));
                                }
                            });
                        }
                    }
                    BackendCommand::OpenActionCenter => {
                        send_win_combo(b'N' as u16);
                    }
                    BackendCommand::SetPinned(pinned) => {
                        let mut cfg_copy = None;
                        if let Ok(mut guard) = data.lock() {
                            guard.config.pinned = pinned;
                            guard.action_toast = if pinned {
                                tr("Notch fissato").to_string()
                            } else {
                                tr("Chiusura automatica attiva").to_string()
                            };
                            guard.toast_seq = guard.toast_seq.wrapping_add(1);
                            cfg_copy = Some(guard.config.clone());
                        }
                        if let Some(c) = cfg_copy {
                            config::save_config(&c);
                        }
                    }
                    BackendCommand::Avvio(si) => {
                        let vero = config::set_autostart(si);
                        if let Ok(mut g) = data.lock() {
                            g.config.autostart = vero;
                        }
                        crate::sveglia();
                    }
                    BackendCommand::Finestra(chi) => crate::finestre::vai(chi, &data),
                    BackendCommand::ApriFile(cosa) => {
                        shell_open(&cosa);
                    }
                    BackendCommand::Apri(cosa) => {
                        if crate::attese::e_di_qui(&cosa) {
                            crate::attese::vai(&cosa, &data);
                        } else if cosa.starts_with("t3code://") || Some(cosa.as_str()) == crate::t3::programma() {
                            crate::t3::apri(&cosa);
                        } else if cosa.ends_with(":\\") {
                            unsafe {
                                let _ = AllowSetForegroundWindow(u32::MAX);
                            }
                            shell_open(&cosa);
                        } else {
                            let cosa = crate::appunti::salva_schermata(&cosa).map_or(cosa, |p| p.to_string_lossy().into_owned());
                            // Un file scaricato si mostra nella cartella, non si esegue
                            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{cosa}\"")).spawn();
                        }
                    }
                }
            }
        });
    }

    crate::aggiorna::avvia(aggiorna, cmd_tx.clone());
    cmd_tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_le_previsioni() {
        let ore: Vec<String> = (0..48).map(|i| format!("2026-12-{:02}T{:02}:00", 30 + i / 24, i % 24)).collect();
        let v = serde_json::json!({
            "current": { "time": "2026-12-30T09:15", "temperature_2m": 4.4, "relative_humidity_2m": 80, "wind_speed_10m": 7.0, "weather_code": 45, "is_day": 1 },
            "hourly": { "time": ore, "temperature_2m": (0..48).collect::<Vec<_>>(), "weather_code": vec![3; 48], "is_day": vec![1; 48] },
            "daily": { "time": ["2026-12-30", "2026-12-31", "2027-01-01"], "weather_code": [45, 61, 0], "temperature_2m_min": [1.0, 2.0, -3.4], "temperature_2m_max": [5.0, 6.0, 7.0] },
        });
        let w = leggi_meteo(&v, "Roma".into()).unwrap();
        assert_eq!((w.temp_c, w.min_c, w.max_c, w.ore.len()), (4, 1, 5, ORE));
        assert_eq!((w.ore[0], w.ore[7].0), ((10, 3, true, 10), 0));
        // Mercoledì 30: domani è giovedì, poi venerdì
        assert_eq!(w.giorni[..], [(4, 61, 2, 6), (5, 0, -3, 7)]);
        // Senza previsioni resta il meteo di adesso
        let solo = serde_json::json!({ "current": v["current"], "daily": v["daily"] });
        assert!(leggi_meteo(&solo, String::new()).is_some_and(|w| w.ore.is_empty()));
    }

    #[test]
    fn legge_la_temperatura_da_afterburner() {
        let mut b = vec![0u8; 32 + 2 * 1324];
        for (o, v) in [(0, 0x4D41_484Du32), (8, 32), (12, 2), (16, 1324), (20, 1000)] {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        let e = 32 + 1324;
        b[e..e + 15].copy_from_slice(b"CPU temperature");
        b[e + 1300..e + 1304].copy_from_slice(&56.4f32.to_le_bytes());
        assert_eq!(cerca_temperatura(&b, 1005), Some(56));
        assert_eq!(cerca_temperatura(&b, 2000), None, "valori fermi: Afterburner chiuso");
        assert_eq!(cerca_temperatura(&b[..500], 1005), None);
        println!("dal vivo: {:?}", temperatura_cpu());
    }

    #[test]
    fn shorten_gpu_name_strips_vendor_prefix() {
        assert_eq!(shorten_gpu_name("NVIDIA GeForce RTX 5070"), "RTX 5070");
        assert_eq!(shorten_gpu_name("NVIDIA RTX A4000"), "RTX A4000");
        assert_eq!(shorten_gpu_name("Custom GPU"), "Custom GPU");
    }

    #[test]
    fn push_history_caps_at_history_len() {
        let mut v = Vec::new();
        for i in 0..50 {
            push_history(&mut v, i as f32);
        }
        assert_eq!(v.len(), HISTORY_LEN);
        assert_eq!(v[0], (50 - HISTORY_LEN) as f32);
        assert_eq!(*v.last().unwrap(), 49.0);
    }

    #[test]
    fn nvml_live_smoke_check() {
        if let Some(client) = NvmlClient::try_load() {
            let stats = client.poll().expect("NVML poll should succeed");
            assert!(stats.available);
            assert!(stats.temp_c > 0 && stats.temp_c < 120);
            assert!(stats.vram_total_gb > 1.0);
        }
    }

    #[test]
    fn network_and_disks_smoke_check() {
        let disks = read_disks();
        assert!(!disks.is_empty());
        assert_eq!(disks[0].mount, "C:");
        assert!(disks[0].total_gb > 50.0);
        assert!(disks.is_sorted_by(|a, b| a.mount < b.mount) && disks.iter().all(|d| d.free_gb <= d.total_gb));
        println!("{disks:?}");

        let net = read_network_octets();
        assert!(net.is_some());
    }
}

