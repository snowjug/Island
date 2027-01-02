//! VLC 3 non si annuncia ai comandi multimediali di Windows: lo si riconosce dal titolo della sua finestra
//! ("brano - VLC media player"), se suona lo dice il suo canale audio, e lo si comanda coi tasti multimediali.
use windows::core::Interface;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::Media::Audio::{
    eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_APPCOMMAND,
};

/// I numeri di APPCOMMAND dei tasti multimediali.
pub const SUCCESSIVO: isize = 11;
pub const PRECEDENTE: isize = 12;
pub const PLAY_PAUSA: isize = 14;

#[derive(Clone, Debug)]
pub struct Vlc {
    pub finestra: isize,
    pub titolo: String,
    pub suona: bool,
    pub exe: String,
}

/// Quello che sta riproducendo, dal titolo della finestra. Il nome del programma in coda è tradotto, "VLC" no.
fn dal_titolo(t: &str) -> Option<&str> {
    t.rsplit_once(" - ").filter(|(nome, coda)| !nome.trim().is_empty() && coda.contains("VLC")).map(|(nome, _)| nome.trim())
}

/// Il VLC aperto con qualcosa dentro, se c'è. COM dev'essere già avviato.
pub fn trova() -> Option<Vlc> {
    unsafe extern "system" fn ognuna(h: HWND, l: LPARAM) -> BOOL {
        let trovate = &mut *(l.0 as *mut Vec<(isize, u32, String)>);
        if IsWindowVisible(h).as_bool() {
            let mut t = [0u16; 512];
            let n = GetWindowTextW(h, &mut t).max(0) as usize;
            if let Some(nome) = dal_titolo(&String::from_utf16_lossy(&t[..n])) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                trovate.push((h.0 as isize, pid, nome.to_string()));
            }
        }
        TRUE
    }
    let mut trovate: Vec<(isize, u32, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(ognuna), LPARAM(&mut trovate as *mut _ as isize));
    }
    // Un titolo così può averlo chiunque: conta che sia proprio VLC
    trovate.into_iter().find_map(|(finestra, pid, titolo)| {
        let exe = crate::gioco::percorso_processo(pid).filter(|p| p.to_lowercase().ends_with(r"\vlc.exe"))?;
        Some(Vlc { finestra, titolo, exe, suona: suona(pid).unwrap_or(false) })
    })
}

/// Suona se ha un canale attivo, su qualunque uscita: in pausa VLC lo ferma.
fn suona(pid: u32) -> Option<bool> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let uscite = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
        Some((0..uscite.GetCount().ok()?).filter_map(|i| uscite.Item(i).ok()).any(|d| suona_su(&d, pid).unwrap_or(false)))
    }
}

unsafe fn suona_su(uscita: &IMMDevice, pid: u32) -> Option<bool> {
    let mgr: IAudioSessionManager2 = uscita.Activate(CLSCTX_ALL, None).ok()?;
    let canali = mgr.GetSessionEnumerator().ok()?;
    Some((0..canali.GetCount().ok()?).filter_map(|i| canali.GetSession(i).ok()).any(|c| {
        c.GetState().is_ok_and(|s| s == AudioSessionStateActive) && c.cast::<IAudioSessionControl2>().is_ok_and(|c| c.GetProcessId().is_ok_and(|p| p == pid))
    }))
}

pub fn comando(finestra: isize, cosa: isize) {
    unsafe {
        let _ = SendMessageTimeoutW(HWND(finestra as *mut _), WM_APPCOMMAND, WPARAM(finestra as usize), LPARAM(cosa << 16), SMTO_ABORTIFHUNG, 500, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dal_titolo_si_capisce_cosa_suona() {
        assert_eq!(dal_titolo("Clair de lune - VLC media player"), Some("Clair de lune"));
        assert_eq!(dal_titolo("Artista - Brano - Lettore multimediale VLC"), Some("Artista - Brano"));
        for t in ["VLC media player", " - VLC media player", "Blocco note - appunti.txt", ""] {
            assert_eq!(dal_titolo(t), None, "{t}");
        }
    }

    /// Con VLC aperto che suona: `cargo test vlc_dal_vivo -- --ignored`
    #[test]
    #[ignore = "serve VLC aperto che suona"]
    fn vlc_dal_vivo() {
        let _com = crate::Com::nuovo(windows::Win32::System::Com::COINIT_MULTITHREADED);
        let dopo = || std::thread::sleep(std::time::Duration::from_millis(800));
        let v = trova().expect("VLC non trovato");
        assert!(v.suona, "{v:?}");
        comando(v.finestra, PLAY_PAUSA);
        dopo();
        assert!(!trova().expect("VLC in pausa").suona);
        comando(v.finestra, PLAY_PAUSA);
        dopo();
        assert!(trova().expect("VLC ripartito").suona);
    }
}
