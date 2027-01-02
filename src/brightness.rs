use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::IO::DeviceIoControl;

use crate::state::SharedData;

#[derive(Clone, Copy, Debug)]
pub enum BrightnessCommand {
    Set(f32),
    Adjust(f32),
}

/// Chi regola la luce dello schermo del notch: il monitor stesso (DDC/CI) o, sul portatile, il driver video.
enum Luce {
    Monitor(DdcMonitor),
    Portatile(Pannello),
}

impl Luce {
    fn apri() -> Option<(Self, f32)> {
        if crate::schermi::interno() {
            if let Some((p, livello)) = Pannello::apri().and_then(|p| p.leggi().map(|l| (p, l))) {
                return Some((Self::Portatile(p), livello));
            }
        }
        DdcMonitor::apri().map(|(m, l)| (Self::Monitor(m), l))
    }

    fn read_level(&mut self) -> Option<f32> {
        match self {
            Self::Monitor(m) => m.read_level(),
            Self::Portatile(p) => p.leggi(),
        }
    }

    fn write_level(&self, level: f32) -> bool {
        match self {
            Self::Monitor(m) => m.write_level(level),
            Self::Portatile(p) => p.scrivi(level),
        }
    }
}

/// IOCTL_VIDEO_QUERY_SUPPORTED_BRIGHTNESS, _QUERY_DISPLAY_BRIGHTNESS e _SET_DISPLAY_BRIGHTNESS
const LIVELLI: u32 = 0x0023_0494;
const LEGGI: u32 = 0x0023_0498;
const SCRIVI: u32 = 0x0023_049C;

/// Lo schermo del portatile non parla DDC/CI: la sua luce, in percentuale, la regola il driver video.
struct Pannello {
    h: HANDLE,
    livelli: Vec<u8>,
}

/// 1 attaccato alla corrente, 2 a batteria: come DISPLAYPOLICY_AC e DISPLAYPOLICY_DC.
fn alimentazione() -> u8 {
    let mut s = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut s) };
    if s.ACLineStatus == 0 { 2 } else { 1 }
}

/// Il livello che il pannello accetta più vicino a quello voluto.
fn vicino(livelli: &[u8], voluto: f32) -> u8 {
    let v = (voluto.clamp(0.0, 1.0) * 100.0).round() as u8;
    livelli.iter().copied().min_by_key(|l| l.abs_diff(v)).unwrap_or(v)
}

impl Pannello {
    fn apri() -> Option<Self> {
        let h = unsafe {
            CreateFileW(w!(r"\\.\LCD"), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
        }.ok()?;
        let mut p = Self { h, livelli: Vec::new() };
        let mut b = [0u8; 256];
        let n = p.chiedi(LIVELLI, &[], &mut b)?;
        p.livelli = b[..n].to_vec();
        Some(p)
    }

    fn chiedi(&self, cosa: u32, dentro: &[u8], fuori: &mut [u8]) -> Option<usize> {
        let mut n = 0;
        unsafe {
            DeviceIoControl(self.h, cosa, Some(dentro.as_ptr().cast()), dentro.len() as u32, Some(fuori.as_mut_ptr().cast()), fuori.len() as u32, Some(&mut n), None)
        }.ok()?;
        Some((n as usize).min(fuori.len()))
    }

    /// Quello della corrente o quello della batteria, secondo come si sta andando.
    fn leggi(&self) -> Option<f32> {
        let mut b = [0u8; 3];
        (self.chiedi(LEGGI, &[], &mut b)? == 3).then(|| (b[alimentazione() as usize].min(100)) as f32 / 100.0)
    }

    fn scrivi(&self, level: f32) -> bool {
        let v = vicino(&self.livelli, level);
        self.chiedi(SCRIVI, &[alimentazione(), v, v], &mut []).is_some()
    }
}

impl Drop for Pannello {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}

struct DdcMonitor {
    monitors: Vec<PHYSICAL_MONITOR>,
    min: u32,
    max: u32,
}

impl DdcMonitor {
    /// Quello su cui sta il notch
    fn apri() -> Option<(Self, f32)> {
        unsafe {
            let hmon = crate::schermi::attuale();
            let mut count = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
                return None;
            }
            let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).is_err() {
                return None;
            }

            let mut min = 0u32;
            let mut cur = 0u32;
            let mut max = 0u32;
            if GetMonitorBrightness(monitors[0].hPhysicalMonitor, &mut min, &mut cur, &mut max)
                == 0
                || max <= min
            {
                let _ = DestroyPhysicalMonitors(&monitors);
                return None;
            }

            let level = normalize_brightness(cur, min, max);
            Some((Self { monitors, min, max }, level))
        }
    }

    fn read_level(&mut self) -> Option<f32> {
        unsafe {
            let mut min = 0u32;
            let mut cur = 0u32;
            let mut max = 0u32;
            if GetMonitorBrightness(
                self.monitors[0].hPhysicalMonitor,
                &mut min,
                &mut cur,
                &mut max,
            ) == 0
                || max <= min
            {
                return None;
            }
            self.min = min;
            self.max = max;
            Some(normalize_brightness(cur, min, max))
        }
    }

    fn write_level(&self, level: f32) -> bool {
        let raw = denormalize_brightness(level, self.min, self.max);
        unsafe { SetMonitorBrightness(self.monitors[0].hPhysicalMonitor, raw) != 0 }
    }
}

impl Drop for DdcMonitor {
    fn drop(&mut self) {
        if !self.monitors.is_empty() {
            unsafe {
                let _ = DestroyPhysicalMonitors(&self.monitors);
            }
        }
    }
}

pub fn normalize_brightness(cur: u32, min: u32, max: u32) -> f32 {
    if max <= min {
        return 0.0;
    }
    ((cur.saturating_sub(min)) as f32 / (max - min) as f32).clamp(0.0, 1.0)
}

pub fn denormalize_brightness(level: f32, min: u32, max: u32) -> u32 {
    if max <= min {
        return min;
    }
    let clamped = level.clamp(0.0, 1.0);
    min + (clamped * (max - min) as f32).round() as u32
}

pub fn spawn_brightness_worker(data: SharedData, rx: Receiver<BrightnessCommand>) {
    thread::spawn(move || {
        let mut luce: Option<Luce> = None;
        let mut current_level: f32 = 0.5;
        let mut pending_target: Option<f32> = None;
        let mut last_write = crate::fa(Duration::from_secs(1));
        let mut last_sync = Instant::now();
        let mut last_open_try = crate::fa(Duration::from_secs(30));
        let mut schermo = crate::schermi::attuale();

        loop {
            // Con la barra tolta il monitor non si interroga proprio: certi rallentano a ogni domanda
            if !data.lock().is_ok_and(|g| g.config.luminosita) {
                luce = None;
                pending_target = None;
                last_sync = crate::fa(Duration::from_secs(20));
                match rx.recv_timeout(Duration::from_secs(1)) {
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => continue,
                }
            }
            // Il notch è passato su un altro schermo: la barra adesso è di quello
            let qui = crate::schermi::attuale();
            if qui != schermo {
                schermo = qui;
                (luce, pending_target) = (None, None);
                (last_sync, last_open_try) = (crate::fa(Duration::from_secs(20)), crate::fa(Duration::from_secs(30)));
                if let Ok(mut g) = data.lock() {
                    g.brightness.available = false;
                }
            }
            // Short wait when a debounced hardware write is pending, long quiet wait at rest (~0% CPU)
            let wait = if pending_target.is_some() {
                Duration::from_millis(20)
            } else if luce.is_none() && last_sync.elapsed() >= Duration::from_secs(15) {
                Duration::from_millis(1)
            } else {
                Duration::from_secs(2)
            };

            let first_cmd = match rx.recv_timeout(wait) {
                Ok(cmd) => Some(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };

            // Coalesce all queued commands immediately so dragging stays 60fps smooth
            let mut got_cmd = false;
            let mut next_level = pending_target.unwrap_or(current_level);
            if let Some(cmd) = first_cmd {
                got_cmd = true;
                match cmd {
                    BrightnessCommand::Set(v) => next_level = v.clamp(0.0, 1.0),
                    BrightnessCommand::Adjust(d) => next_level = (next_level + d).clamp(0.0, 1.0),
                }
                while let Ok(more) = rx.try_recv() {
                    match more {
                        BrightnessCommand::Set(v) => next_level = v.clamp(0.0, 1.0),
                        BrightnessCommand::Adjust(d) => {
                            next_level = (next_level + d).clamp(0.0, 1.0)
                        }
                    }
                }
            }

            if got_cmd {
                let changed = (next_level - current_level).abs() > 0.002;
                current_level = next_level;
                pending_target = Some(next_level);
                if let Ok(mut guard) = data.lock() {
                    if guard.brightness.available {
                        guard.brightness.level = next_level;
                        if changed {
                            guard.brightness.hud_seq = guard.brightness.hud_seq.wrapping_add(1);
                        }
                    }
                }
            }

            // Flush debounced DDC/CI write (max ~22Hz so monitor I2C never clogs)
            if let Some(target) = pending_target {
                if last_write.elapsed() >= Duration::from_millis(45) {
                    if luce.is_none() && last_open_try.elapsed() >= Duration::from_secs(5) {
                        last_open_try = Instant::now();
                        if let Some((l, _)) = Luce::apri() {
                            luce = Some(l);
                        }
                    }
                    if let Some(ref l) = luce {
                        if !l.write_level(target) {
                            // Monitor handle stale (e.g. woke from sleep): reopen once and retry
                            luce = None;
                            if let Some((fresh, _)) = Luce::apri() {
                                let _ = fresh.write_level(target);
                                luce = Some(fresh);
                            }
                        }
                    }
                    last_write = Instant::now();
                    last_sync = Instant::now();
                    pending_target = None;
                }
            } else if last_sync.elapsed() >= Duration::from_secs(15) {
                // Periodic sync in case brightness changed via physical monitor OSD
                last_sync = Instant::now();
                if luce.is_none() {
                    if let Some((l, level)) = Luce::apri() {
                        luce = Some(l);
                        current_level = level;
                        if let Ok(mut guard) = data.lock() {
                            guard.brightness.available = true;
                            guard.brightness.level = level;
                        }
                    }
                } else if let Some(ref mut l) = luce {
                    if let Some(level) = l.read_level() {
                        current_level = level;
                        if let Ok(mut guard) = data.lock() {
                            guard.brightness.available = true;
                            guard.brightness.level = level;
                        }
                    } else {
                        luce = None;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_normalization_handles_non_100_max() {
        // Real Odyssey G5 monitor range: 0..50
        assert!((normalize_brightness(45, 0, 50) - 0.90).abs() < 1e-4);
        assert_eq!(denormalize_brightness(0.90, 0, 50), 45);
        assert_eq!(denormalize_brightness(0.0, 0, 50), 0);
        assert_eq!(denormalize_brightness(1.0, 0, 50), 50);
    }

    #[test]
    fn ddc_live_read_smoke_check() {
        // Read-only DDC/CI check (does not alter user's current brightness)
        if let Some((_mon, level)) = DdcMonitor::apri() {
            assert!((0.0..=1.0).contains(&level));
        }
    }

    #[test]
    fn il_pannello_sceglie_un_livello_che_ha() {
        let pochi = [0, 20, 40, 60, 80, 100];
        assert_eq!([vicino(&pochi, 0.29), vicino(&pochi, 0.31), vicino(&pochi, 1.4), vicino(&[], 0.5)], [20, 40, 100, 50]);
        // Solo lettura; su un fisso non c'è
        if let Some(l) = Pannello::apri().and_then(|p| p.leggi()) {
            assert!((0.0..=1.0).contains(&l));
        }
    }

    /// Cambia la luce di un passo e la rimette: `cargo test pannello_dal_vivo -- --ignored`
    #[test]
    #[ignore = "cambia per un attimo la luminosità del portatile"]
    fn pannello_dal_vivo() {
        let p = Pannello::apri().expect("pannello");
        let prima = p.leggi().expect("lettura");
        let altro = if prima < 0.5 { prima + 0.05 } else { prima - 0.05 };
        assert!(p.scrivi(altro));
        thread::sleep(Duration::from_millis(500));
        let ora = p.leggi();
        assert!(p.scrivi(prima));
        assert!(ora.is_some_and(|o| (o - altro).abs() < 0.02), "{prima} {altro} {ora:?}");
    }
}
