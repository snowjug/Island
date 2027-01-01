use std::os::windows::process::CommandExt;
use std::process::Command;
use std::thread;
use std::time::Duration;

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Threading::{CreateMutexW, CREATE_NO_WINDOW, DETACHED_PROCESS};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    LoadIconW, PostMessageW, SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, IDI_APPLICATION,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::lingua::{tf, tr};
use crate::state::{AppConfig, TrayMenuEvent};

const MUTEX_NAME: windows::core::PCWSTR = w!("Local\\LiquidNotch_SingleInstance_Mutex_v2");

const ID_IMPOSTAZIONI: u32 = 1001;
const ID_VISIBILE: u32 = 1002;
const ID_FISSA: u32 = 1003;
const ID_RIAVVIA: u32 = 1004;
const ID_ESCI: u32 = 1005;
const ID_AGGIORNA: u32 = 1006;

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_invalid() {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let is_restart = std::env::args().any(|a| a == "--restart");
    let max_attempts = if is_restart { 100 } else { 1 };

    for attempt in 0..max_attempts {
        unsafe {
            if let Ok(handle) = CreateMutexW(None, false, MUTEX_NAME) {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    if attempt + 1 < max_attempts {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    return None;
                }
                return Some(SingleInstanceGuard { handle });
            }
        }
        return None;
    }
    None
}

/// Programmatically builds a sleek 32x32 ARGB Liquid Glass capsule icon for the system tray.
pub fn create_tray_icon() -> Option<HICON> {
    const SIZE: i32 = 32;
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color: HBITMAP =
            CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(hbm_color);
            return None;
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize);
        // Draw a crisp rounded Dynamic Island pill centered in 32x32 with luminous cyan-blue rim
        let cx = 15.5_f32;
        let cy = 15.5_f32;
        let half_w = 13.0_f32;
        let half_h = 7.2_f32;
        let radius = 6.8_f32;

        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = (x as f32 - cx).abs() - (half_w - radius);
                let dy = (y as f32 - cy).abs() - (half_h - radius);
                let qx = dx.max(0.0);
                let qy = dy.max(0.0);
                let sdf = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - radius;

                let idx = ((y * SIZE + x) * 4) as usize;
                if sdf > 1.2 {
                    pixels[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                } else {
                    let cov = (1.0 - ((sdf + 0.5) / 1.5).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    let (mut r, mut g, mut b) = (10.0_f32, 13.0_f32, 22.0_f32);

                    // Top subtle specular sheen
                    if y < 15 && sdf < -1.0 {
                        let sheen = ((15.0 - y as f32) / 9.0).clamp(0.0, 1.0) * 0.24;
                        r += 160.0 * sheen;
                        g += 200.0 * sheen;
                        b += 255.0 * sheen;
                    }

                    // Glowing cyan dot on left + soft pill accent on right inside the capsule
                    let dot_d = ((x as f32 - 10.5).powi(2) + (y as f32 - 15.5).powi(2)).sqrt();
                    if dot_d < 3.0 {
                        let d_cov = (1.0 - (dot_d - 1.8).max(0.0) / 1.2).clamp(0.0, 1.0);
                        r = r * (1.0 - d_cov) + 56.0 * d_cov;
                        g = g * (1.0 - d_cov) + 189.0 * d_cov;
                        b = b * (1.0 - d_cov) + 248.0 * d_cov;
                    }
                    // Tiny equalizer bars on right
                    for (bi, (bx, bh)) in [(19, 3.0_f32), (22, 4.5_f32), (25, 2.5_f32)]
                        .into_iter()
                        .enumerate()
                    {
                        let _ = bi;
                        if (x - bx).abs() <= 0 && (y as f32 - cy).abs() <= bh {
                            r = 225.0;
                            g = 242.0;
                            b = 255.0;
                        }
                    }

                    // Luminous Fresnel glass rim around border
                    if sdf > -1.7 {
                        let rim = (1.0 - (sdf + 0.7).abs() / 1.1).clamp(0.0, 1.0);
                        r = r * (1.0 - rim * 0.75) + 130.0 * (rim * 0.75);
                        g = g * (1.0 - rim * 0.75) + 218.0 * (rim * 0.75);
                        b = b * (1.0 - rim * 0.75) + 255.0 * (rim * 0.75);
                    }

                    let a = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
                    pixels[idx] = b.round().clamp(0.0, 255.0) as u8;
                    pixels[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
                    pixels[idx + 2] = r.round().clamp(0.0, 255.0) as u8;
                    pixels[idx + 3] = a;
                }
            }
        }

        let mask_bits = [0u8; (SIZE * SIZE / 8) as usize];
        let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr() as *const _));

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        icon
    }
}

pub fn tray_add(hwnd: HWND, callback_msg: u32) {
    unsafe {
        let mut tip = [0u16; 128];
        for (i, c) in tr("LiquidNotch: tasto destro per le opzioni")
            .encode_utf16()
            .enumerate()
        {
            if i < 127 {
                tip[i] = c;
            }
        }

        let custom_icon = create_tray_icon();
        let icon = custom_icon
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
            .unwrap_or_default();

        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: callback_msg,
            hIcon: icon,
            szTip: tip,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        // Shell_NotifyIconW copies the icon internally on Windows, so destroy our temporary handle.
        if let Some(h) = custom_icon {
            let _ = DestroyIcon(h);
        }
    }
}

pub fn tray_remove(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn tray_context_menu(
    hwnd: HWND,
    user_hidden: bool,
    cfg: &AppConfig,
    nuova: Option<&str>,
) -> Option<TrayMenuEvent> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;

        let voce = |id: u32, testo: &str, segno: bool| {
            let f = if segno { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, f, id as usize, &HSTRING::from(testo));
        };
        let riga = || {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        };
        if let Some(v) = nuova {
            voce(ID_AGGIORNA, &tf("Aggiorna alla {}...", &[&v]), false);
            riga();
        }
        voce(ID_IMPOSTAZIONI, tr("Impostazioni..."), false);
        riga();
        voce(ID_VISIBILE, if user_hidden { tr("Mostra LiquidNotch") } else { tr("Nascondi LiquidNotch") }, false);
        voce(ID_FISSA, tr("Tieni aperto"), cfg.pinned);
        riga();
        voce(ID_RIAVVIA, tr("Riavvia"), false);
        voce(ID_ESCI, tr("Esci"), false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);

        let cmd = TrackPopupMenu(
            menu,
            TPM_BOTTOMALIGN | TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match cmd.0 as u32 {
            ID_IMPOSTAZIONI => Some(TrayMenuEvent::Impostazioni),
            ID_AGGIORNA => Some(TrayMenuEvent::Aggiorna),
            ID_VISIBILE => Some(TrayMenuEvent::ToggleVisible),
            ID_FISSA => Some(TrayMenuEvent::TogglePin),
            ID_RIAVVIA => Some(TrayMenuEvent::Restart),
            ID_ESCI => Some(TrayMenuEvent::Exit),
            _ => None,
        }
    }
}

pub fn restart_self() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .arg("--restart")
            .creation_flags(CREATE_NO_WINDOW.0 | DETACHED_PROCESS.0)
            .spawn();
    }
}

