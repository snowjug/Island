//! Clic che portano al programma: trova la sua finestra e la mette davanti. Lavora solo dopo un clic.
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{w, GUID, HSTRING};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationSelectionItemPattern, IUIAutomationTreeWalker,
    UIA_DocumentControlTypeId, UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow, PROPERTYKEY};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

use crate::attese::porta_davanti;
use crate::gioco::percorso_processo;
use crate::lingua::tf;
use crate::monitors::{set_toast, shell_open};
use crate::state::SharedData;

/// A chi porta un clic.
#[derive(Clone, Debug, PartialEq)]
pub enum Chi {
    /// Chi sta suonando: come si chiama per Windows, e il brano, per trovare la scheda giusta del browser
    Lettore { app: String, titolo: String },
    /// Una riga di "Programmi"
    Programma(Arc<str>),
    /// Una riga del mixer
    Pid(u32, String),
    /// Chi usa microfono o webcam, come lo scrive Windows nel registro
    Usa { chiave: String, webcam: bool },
}

struct Finestra {
    h: HWND,
    pid: u32,
    titolo: String,
    app: String,
    percorso: String,
}

/// Le finestre vere, dalla più in alto: con un titolo, senza padrone, non fantasmi di app sospese.
fn tutte() -> Vec<(HWND, u32, String)> {
    unsafe extern "system" fn ognuna(h: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<(HWND, u32, String)>);
        if !IsWindowVisible(h).as_bool() || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return TRUE;
        }
        let mut t = [0u16; 512];
        let n = GetWindowTextW(h, &mut t).max(0) as usize;
        let mut c = [0u16; 64];
        let nc = GetClassNameW(h, &mut c).max(0) as usize;
        let classe = String::from_utf16_lossy(&c[..nc]);
        if n == 0 || classe == "Progman" {
            return TRUE;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Le app dello Store stanno dentro a una cornice di Windows: conta chi c'è dentro
        if classe == "ApplicationFrameWindow" {
            let mut nascosta = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut nascosta as *mut _ as *mut _, 4);
            match FindWindowExW(h, None, w!("Windows.UI.Core.CoreWindow"), None) {
                Ok(d) if nascosta == 0 => {
                    GetWindowThreadProcessId(d, Some(&mut pid));
                }
                _ => return TRUE,
            }
        }
        if pid != std::process::id() {
            v.push((h, pid, String::from_utf16_lossy(&t[..n])));
        }
        TRUE
    }
    let mut v = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(ognuna), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// I processi che hanno una finestra da mostrare.
pub fn con_finestra() -> HashSet<u32> {
    tutte().into_iter().map(|f| f.1).collect()
}

/// System.AppUserModel.ID
const NOME_APP: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };

fn aperte() -> Vec<Finestra> {
    tutte().into_iter().map(|(h, pid, titolo)| {
        let app = unsafe {
            SHGetPropertyStoreForWindow::<_, IPropertyStore>(h).and_then(|s| s.GetValue(&NOME_APP)).map(|v| v.to_string()).unwrap_or_default()
        };
        Finestra { h, pid, titolo, app, percorso: percorso_processo(pid).unwrap_or_default() }
    }).collect()
}

/// Quella finestra è di quel programma? `id` è il nome che gli dà Windows: "Spotify.exe", "Helium.DU5NRN…", "Editore.App_abc!App".
fn e_di(id: &str, app: &str, percorso: &str) -> bool {
    let (id, app, p) = (id.to_lowercase(), app.to_lowercase(), percorso.to_lowercase());
    if id.is_empty() {
        return false;
    }
    if id == app {
        return true;
    }
    if let Some((pacchetto, _)) = id.split_once('!') {
        let nome = pacchetto.rsplit_once('_').map_or(pacchetto, |n| n.0);
        return p.contains(&format!("\\windowsapps\\{nome}_"));
    }
    if id.ends_with(".exe") {
        return id.contains('\\') && p == id || p.rsplit('\\').next() == id.rsplit('\\').next();
    }
    // Un nome inventato dal programma: di solito contiene quello della sua cartella. Il file no: tanti browser sono chrome.exe
    const COMUNI: [&str; 6] = ["squirrel", "microsoft", "windows", "google", "music", "desktop"];
    id.split('.').filter(|t| t.len() > 3 && !COMUNI.contains(t))
        .any(|t| p.split('\\').any(|s| s == t))
}

/// "C:#Cartella#App.exe" oppure il nome di un pacchetto: così Windows segna chi usa microfono e webcam.
fn usa(chiave: &str, app: &str, percorso: &str) -> bool {
    if chiave.contains('#') {
        return chiave.replace('#', "\\").eq_ignore_ascii_case(percorso);
    }
    !chiave.is_empty() && (app.to_lowercase().starts_with(&format!("{}!", chiave.to_lowercase())) || e_di(&format!("{chiave}!"), "", percorso))
}

/// Il brano fa parte del titolo? Le schede ci mettono intorno altro: "(2) Titolo - YouTube".
fn parla_di(testo: &str, titolo: &str) -> bool {
    let t = titolo.trim().to_lowercase();
    !t.is_empty() && testo.to_lowercase().contains(&t)
}

/// Cerca tra le schede del browser quella che suona. Nelle pagine non ci entra: sarebbero migliaia di elementi.
fn scheda(finestre: &[Finestra], titolo: &str) -> Option<(HWND, IUIAutomationElement)> {
    unsafe fn scendi(w: &IUIAutomationTreeWalker, e: &IUIAutomationElement, titolo: &str, resta: &mut u32, fine: Instant) -> Option<IUIAutomationElement> {
        let mut figlio = w.GetFirstChildElement(e).ok();
        while let Some(f) = figlio {
            if *resta == 0 || Instant::now() > fine {
                return None;
            }
            *resta -= 1;
            let tipo = f.CurrentControlType().unwrap_or_default();
            if tipo == UIA_TabItemControlTypeId {
                if f.CurrentName().is_ok_and(|n| parla_di(&n.to_string(), titolo)) {
                    return Some(f);
                }
            } else if tipo != UIA_DocumentControlTypeId {
                if let Some(t) = scendi(w, &f, titolo, resta, fine) {
                    return Some(t);
                }
            }
            figlio = w.GetNextSiblingElement(&f).ok();
        }
        None
    }
    unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let w = ui.ControlViewWalker().ok()?;
        let (mut resta, fine) = (900, Instant::now() + Duration::from_millis(900));
        finestre.iter().find_map(|f| {
            Some((f.h, scendi(&w, &ui.ElementFromHandle(f.h).ok()?, titolo, &mut resta, fine)?))
        })
    }
}

fn scegli((h, scheda): (HWND, IUIAutomationElement)) -> Option<HWND> {
    unsafe {
        scheda.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok()?.Select().ok()?;
    }
    Some(h)
}

/// Chi è nascosto vicino all'orologio torna fuori se lo si riapre.
fn riapri(app: &str) -> bool {
    let c = format!("shell:AppsFolder\\{app}");
    let esiste = !app.is_empty() && unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(&c), None).is_ok() };
    esiste && shell_open(&c)
}

pub fn vai(chi: Chi, data: &SharedData) {
    let data = data.clone();
    std::thread::spawn(move || {
        let _com = crate::Com::nuovo(COINIT_MULTITHREADED);
        let mut v = aperte();
        let (trovata, nome) = match &chi {
            Chi::Lettore { app, titolo } => {
                v.retain(|f| e_di(app, &f.app, &f.percorso));
                let h = v.iter().find(|f| parla_di(&f.titolo, titolo)).map(|f| f.h)
                    .or_else(|| scheda(&v, titolo).and_then(scegli))
                    .or_else(|| v.iter().find(|f| f.app.eq_ignore_ascii_case(app)).or(v.first()).map(|f| f.h));
                if h.is_none() && riapri(app) {
                    return;
                }
                (h, crate::monitors::media::clean_app_name(app))
            }
            Chi::Programma(nome) => {
                let pid = crate::processi::di(nome);
                (v.iter().find(|f| pid.contains(&f.pid)).map(|f| f.h), nome.to_string())
            }
            Chi::Pid(pid, nome) => {
                // Il suono dei browser esce da un processo senza finestre, dello stesso programma
                let p = percorso_processo(*pid).unwrap_or_default();
                let h = v.iter().find(|f| f.pid == *pid).or_else(|| v.iter().find(|f| !p.is_empty() && f.percorso.eq_ignore_ascii_case(&p)));
                (h.map(|f| f.h), nome.clone())
            }
            Chi::Usa { chiave, webcam } => {
                let h = v.iter().find(|f| usa(chiave, &f.app, &f.percorso)).map(|f| f.h);
                if h.is_none() {
                    // Sta lavorando di nascosto: almeno la pagina in cui glielo si può togliere
                    shell_open(if *webcam { "ms-settings:privacy-webcam" } else { "ms-settings:privacy-microphone" });
                    return;
                }
                (h, String::new())
            }
        };
        match trovata {
            Some(h) => porta_davanti(h),
            None => set_toast(&data, tf("{} non ha finestre aperte", &[&nome])),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELIUM: &str = r"C:\Users\x\AppData\Local\imput\Helium\Application\chrome.exe";

    #[test]
    fn riconosce_la_finestra_di_chi_suona() {
        assert!(e_di("Helium.DU5NRNOUCEJ44", "Helium.DU5NRNOUCEJ44", "") && e_di("Helium.DU5NRNOUCEJ44", "", HELIUM));
        assert!(e_di("Spotify.exe", "", r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe"));
        assert!(e_di("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "", r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.2_x64__zpdnekdrzrea0\Spotify.exe"));
        assert!(e_di("com.squirrel.Discord.Discord", "", r"C:\Users\x\AppData\Local\Discord\app-1.0\Discord.exe"));
        for (id, p) in [("", HELIUM), ("Chrome", HELIUM), ("Spotify.exe", HELIUM), ("com.squirrel.Slack.Slack", r"C:\Users\x\AppData\Local\Discord\app-1.0\Discord.exe"), ("A.B_x!C", HELIUM)] {
            assert!(!e_di(id, "", p), "{id} {p}");
        }
    }

    #[test]
    fn riconosce_chi_usa_il_microfono() {
        assert!(usa("C:#App#Discord.exe", "", r"C:\App\discord.exe") && !usa("C:#App#Discord.exe", "", r"C:\Altra\Discord.exe"));
        assert!(usa("Microsoft.WindowsCamera_8wekyb3d8bbwe", "Microsoft.WindowsCamera_8wekyb3d8bbwe!App", ""));
        assert!(usa("Microsoft.WindowsCamera_8wekyb3d8bbwe", "", r"C:\Program Files\WindowsApps\Microsoft.WindowsCamera_2026.1_x64__8wekyb3d8bbwe\WindowsCamera.exe"));
        assert!(!usa("", "", "") && !usa("Microsoft.Altro_8wekyb3d8bbwe", "Microsoft.WindowsCamera_8wekyb3d8bbwe!App", ""));
    }

    #[test]
    fn la_scheda_giusta_ha_il_brano_nel_nome() {
        assert!(parla_di("(2) Come un solo uomo - YouTube", "Come Un Solo Uomo ") && !parla_di("YouTube", "Come Un Solo Uomo") && !parla_di("YouTube", " "));
    }

    /// Guarda e basta: APP=… TITOLO=… cargo test -- --ignored --nocapture cerca_la_scheda
    #[test]
    #[ignore]
    fn cerca_la_scheda() {
        let _com = crate::Com::nuovo(COINIT_MULTITHREADED);
        let (app, titolo) = (std::env::var("APP").unwrap_or_default(), std::env::var("TITOLO").unwrap_or_default());
        let mut v = aperte();
        v.retain(|f| e_di(&app, &f.app, &f.percorso));
        for f in &v {
            println!("finestra {:?} app {:?} nel titolo {}", f.titolo, f.app, parla_di(&f.titolo, &titolo));
        }
        let t = Instant::now();
        let s = scheda(&v, &titolo).map(|s| unsafe { (s.1.CurrentName().unwrap_or_default(), s.1.GetCurrentPattern(UIA_SelectionItemPatternId).is_ok()) });
        println!("scheda {s:?} in {:?}", t.elapsed());
    }

    #[test]
    fn elenca_le_finestre_senza_cadere() {
        let _com = crate::Com::nuovo(COINIT_MULTITHREADED);
        let v = aperte();
        assert!(v.iter().all(|f| !f.titolo.is_empty() && f.pid != std::process::id()));
        assert_eq!(con_finestra().len(), v.iter().map(|f| f.pid).collect::<HashSet<_>>().len());
    }
}
