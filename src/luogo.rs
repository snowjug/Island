//! La città del meteo: si sceglie dal menu, la cerca Open-Meteo e resta in `meteo.json`.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::lingua::tr;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Luogo {
    pub nome: String,
    pub lat: f64,
    pub lon: f64,
}

static CAMBIATO: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static APERTA: AtomicBool = AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|b| PathBuf::from(b).join("LiquidNotch").join("meteo.json"))
}

pub fn carica() -> Option<Luogo> {
    let s = std::fs::read_to_string(file()?).ok()?;
    let l: Luogo = serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()?;
    (l.lat.abs() <= 90.0 && l.lon.abs() <= 180.0).then_some(l)
}

fn salva(l: &Luogo) -> std::io::Result<()> {
    let f = file().ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(f, serde_json::to_string_pretty(l)?)?;
    if let Ok(mut c) = CAMBIATO.0.lock() {
        *c = true;
    }
    CAMBIATO.1.notify_all();
    Ok(())
}

/// Dorme fino al prossimo aggiornamento, o finché non si sceglie un'altra città.
pub fn aspetta(quanto: Duration) {
    if let Ok(g) = CAMBIATO.0.lock() {
        if let Ok((mut g, _)) = CAMBIATO.1.wait_timeout_while(g, quanto, |c| !*c) {
            *g = false;
        }
    }
}

fn leggi(v: &serde_json::Value) -> Option<Luogo> {
    let r = v.get("results")?.get(0)?;
    Some(Luogo { nome: r.get("name")?.as_str()?.into(), lat: r.get("latitude")?.as_f64()?, lon: r.get("longitude")?.as_f64()? })
}

fn cerca(nome: &str) -> Result<Luogo, &'static str> {
    let v: serde_json::Value = ureq::get("https://geocoding-api.open-meteo.com/v1/search")
        .timeout(Duration::from_secs(7))
        .query("name", nome)
        .query("count", "1")
        .query("language", if crate::lingua::italiano() { "it" } else { "en" })
        .call()
        .map_err(|_| tr("Non riesco a collegarmi, riprova"))?
        .into_json()
        .map_err(|_| tr("Risposta non valida, riprova"))?;
    leggi(&v).ok_or(tr("Città non trovata: prova il nome completo"))
}

// ── Finestrella ──────────────────────────────────────────────────────────────

const ID_TESTO: i32 = 101;
const ID_ESITO: i32 = 102;

struct Modello(Vec<u16>);

impl Modello {
    fn u32(&mut self, v: u32) {
        self.0.extend([v as u16, (v >> 16) as u16]);
    }
    fn testo(&mut self, s: &str) {
        self.0.extend(s.encode_utf16().chain([0]));
    }
    /// `classe`: 0x80 pulsante, 0x81 campo di testo, 0x82 scritta.
    fn voce(&mut self, classe: u16, stile: u32, q: [u16; 4], id: i32, t: &str) {
        if self.0.len() % 2 == 1 {
            self.0.push(0);
        }
        self.u32(stile | WS_CHILD.0 | WS_VISIBLE.0);
        self.u32(0);
        self.0.extend(q);
        self.0.extend([id as u16, 0xFFFF, classe]);
        self.testo(t);
        self.0.push(0);
    }
}

fn modello() -> Vec<u32> {
    let mut m = Modello(Vec::new());
    m.u32(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | (DS_SETFONT | DS_MODALFRAME | DS_CENTER | DS_SETFOREGROUND) as u32);
    m.u32(WS_EX_TOPMOST.0);
    m.0.extend([5, 0, 0, 210, 82, 0, 0]);
    m.testo(tr("Città del meteo"));
    m.0.push(9);
    m.testo("Segoe UI");
    m.voce(0x82, 0, [10, 9, 190, 10], -1, tr("Di quale città vuoi vedere il meteo?"));
    m.voce(0x81, WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32, [10, 22, 190, 14], ID_TESTO, "");
    m.voce(0x82, 0, [10, 41, 190, 10], ID_ESITO, "");
    m.voce(0x80, WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32, [96, 60, 50, 14], IDOK.0, tr("Salva"));
    m.voce(0x80, WS_TABSTOP.0, [150, 60, 50, 14], IDCANCEL.0, tr("Annulla"));
    // In un Vec<u32> perché il modello va allineato
    m.0.chunks(2).map(|c| c[0] as u32 | (c.get(1).copied().unwrap_or(0) as u32) << 16).collect()
}

unsafe extern "system" fn finestra(h: HWND, m: u32, wp: WPARAM, _: LPARAM) -> isize {
    match m {
        WM_INITDIALOG => {
            if let Some(l) = carica() {
                let _ = SetDlgItemTextW(h, ID_TESTO, &windows::core::HSTRING::from(l.nome));
            }
            1
        }
        WM_COMMAND if (wp.0 & 0xFFFF) as i32 == IDCANCEL.0 => {
            let _ = EndDialog(h, 0);
            1
        }
        WM_COMMAND if (wp.0 & 0xFFFF) as i32 == IDOK.0 => {
            let mut b = [0u16; 120];
            let n = GetDlgItemTextW(h, ID_TESTO, &mut b) as usize;
            let nome = String::from_utf16_lossy(&b[..n]);
            if nome.trim().is_empty() {
                return 1;
            }
            let _ = SetDlgItemTextW(h, ID_ESITO, &windows::core::HSTRING::from(tr("Cerco...")));
            let ok = GetDlgItem(h, IDOK.0).unwrap_or_default();
            let _ = EnableWindow(ok, false);
            let esito = cerca(nome.trim()).and_then(|l| salva(&l).map_err(|_| tr("Non riesco a salvare la scelta")));
            let _ = EnableWindow(ok, true);
            match esito {
                Ok(()) => {
                    let _ = EndDialog(h, 1);
                }
                Err(e) => {
                    let _ = SetDlgItemTextW(h, ID_ESITO, &windows::core::HSTRING::from(e));
                    let _ = SetFocus(GetDlgItem(h, ID_TESTO).unwrap_or_default());
                }
            }
            1
        }
        _ => 0,
    }
}

/// Apre la finestrella in un thread suo, così il notch non si ferma. Una alla volta.
pub fn chiedi() {
    if APERTA.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        mostra();
        APERTA.store(false, Ordering::Relaxed);
    });
}

fn mostra() -> isize {
    let t = modello();
    unsafe {
        let _ = LoadLibraryW(w!("comctl32.dll")); // con il manifesto, porta lo stile moderno
        let inst = GetModuleHandleW(None).unwrap_or_default();
        DialogBoxIndirectParamW(inst, t.as_ptr() as *const DLGTEMPLATE, None, Some(finestra), LPARAM(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_la_risposta_di_open_meteo() {
        let v = serde_json::json!({"results": [{"name": "Milano", "latitude": 45.46427, "longitude": 9.18951}]});
        assert_eq!(leggi(&v), Some(Luogo { nome: "Milano".into(), lat: 45.46427, lon: 9.18951 }));
        assert_eq!(leggi(&serde_json::json!({"generationtime_ms": 0.05})), None);
    }

    /// Dal vivo, con la rete: `LOCALAPPDATA` va puntato su una cartella di prova.
    #[test]
    #[ignore]
    fn finestra_dal_vivo() {
        let t = std::thread::spawn(mostra);
        std::thread::sleep(Duration::from_millis(700));
        unsafe {
            let h = FindWindowW(None, w!("Città del meteo")).expect("finestra aperta");
            let salva = |s: &str| {
                let _ = SetDlgItemTextW(h, ID_TESTO, &windows::core::HSTRING::from(s));
                SendMessageW(h, WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(0));
            };
            salva("Zzqxwv");
            let mut b = [0u16; 120];
            let n = GetDlgItemTextW(h, ID_ESITO, &mut b) as usize;
            assert!(String::from_utf16_lossy(&b[..n]).starts_with("Città non trovata"));
            std::thread::sleep(Duration::from_millis(2500)); // il tempo di una foto
            salva("Milano");
        }
        assert_eq!(t.join().unwrap(), 1);
        assert_eq!(carica().unwrap().nome, "Milano");
    }
}
