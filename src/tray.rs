use std::os::windows::process::CommandExt;
use std::process::Command;
use std::thread;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, CREATE_NO_WINDOW, DETACHED_PROCESS};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, GetSystemMetrics,
    LoadIconW, LoadImageW, PostMessageW, SetForegroundWindow, TrackPopupMenu, HICON, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXSMICON, SM_CYSMICON,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::lingua::{tf, tr};
use crate::state::{AppConfig, TrayMenuEvent};

const MUTEX_NAME: windows::core::PCWSTR = w!("Local\\IslandNotch_SingleInstance");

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

/// L'icona dell'eseguibile (`risorse/icona.ico`), nella misura che Windows usa accanto all'orologio.
pub fn create_tray_icon() -> Option<HICON> {
    unsafe {
        let mio = GetModuleHandleW(None).ok()?;
        let (x, y) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        // 1 è il numero che winresource dà all'icona
        LoadImageW(mio, PCWSTR(1 as *const u16), IMAGE_ICON, x, y, LR_DEFAULTCOLOR).ok().map(|h| HICON(h.0))
    }
}

pub fn tray_add(hwnd: HWND, callback_msg: u32) {
    unsafe {
        let mut tip = [0u16; 128];
        for (i, c) in tr("Island: tasto destro per le opzioni")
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
        voce(ID_VISIBILE, if user_hidden { tr("Mostra Island") } else { tr("Nascondi Island") }, false);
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

