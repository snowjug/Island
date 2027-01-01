use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

use serde_json::Value;

use crate::state::AppConfig;

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("IslandNotch");

fn config_path() -> Option<PathBuf> {
    Some(crate::pacchetto::dati()?.join("config.json"))
}

/// Chi aveva LiquidNotch, o passa allo Store da Island scaricato, ritrova le sue scelte: si copiano e quelle di
/// prima restano dov'erano. Solo al primo avvio.
fn eredita(nuova: &Path, vecchie: &[PathBuf]) {
    if nuova.join("config.json").exists() {
        return;
    }
    let Some(da) = vecchie.iter().find(|d| d.join("config.json").is_file()) else { return };
    if fs::create_dir_all(nuova).is_ok() {
        // Le impostazioni per ultime: se qualcosa va storto si riprova la volta dopo
        for f in ["meteo.json", "config.json"] {
            let _ = fs::copy(da.join(f), nuova.join(f));
        }
    }
}

/// Mai avviato prima su questo PC.
pub fn primo_avvio() -> bool {
    config_path().is_some_and(|p| !p.exists())
}

pub fn load_config() -> AppConfig {
    if let (Some(nuova), Some(locale)) = (crate::pacchetto::dati(), crate::pacchetto::locale()) {
        eredita(&nuova, &[locale.join(crate::pacchetto::CARTELLA), locale.join("LiquidNotch")]);
    }
    let mut cfg = config_path().map(|p| leggi_config(&p)).unwrap_or_default();
    // Chi parte da zero trova quello che ha già scelto in Windows; dopo decide l'interruttore del notch
    if primo_avvio() {
        cfg.animazioni = animazioni_di_windows();
    }
    cfg.sistema_valori();
    cfg.autostart = is_autostart_enabled();
    cfg
}

/// Impostazioni di Windows, Accessibilità, Effetti visivi, Effetti di animazione.
fn animazioni_di_windows() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut si = windows::Win32::Foundation::BOOL(1);
    let letto = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut si as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    letto.is_err() || si.as_bool()
}

/// Le scelte dell'utente non si perdono mai per un aggiornamento: di un file che non torna si salva tutto il salvabile,
/// e se è rovinato si riparte dal salvataggio prima.
fn leggi_config(p: &Path) -> AppConfig {
    let leggi = |p: &Path| {
        // Un antivirus o un backup possono tenerlo occupato un attimo
        (0..10).find_map(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            match fs::read(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => None,
                r => Some(r.ok()),
            }
        }).flatten()
    };
    let capisci = |b: Vec<u8>| serde_json::from_str::<Value>(std::str::from_utf8(&b).ok()?.trim_start_matches('\u{feff}')).ok().filter(Value::is_object);
    let Some(byte) = leggi(p) else {
        return AppConfig::default();
    };
    if let Some(v) = capisci(byte) {
        return una_per_una(v);
    }
    // Il prossimo salvataggio lo sovrascriverebbe
    let _ = fs::copy(p, p.with_extension("json.rotto"));
    leggi(&prima(p)).and_then(capisci).map(una_per_una).unwrap_or_default()
}

fn prima(p: &Path) -> PathBuf {
    p.with_extension("json.prima")
}

/// Un valore che questa versione non conosce torna a quello di partenza, da solo: gli altri restano.
fn una_per_una(letta: Value) -> AppConfig {
    if let Ok(c) = serde_json::from_value(letta.clone()) {
        return c;
    }
    // 0 = quanto il pannello, come quando manca del tutto
    let mut buona = AppConfig { scala_pillola: 0, ..Default::default() };
    if let Value::Object(voci) = letta {
        for (k, v) in voci {
            prova(&mut buona, &[k], v);
        }
    }
    buona
}

fn prova(c: &mut AppConfig, dove: &[String], v: Value) {
    let Ok(mut tutto) = serde_json::to_value(&*c) else { return };
    let Some(posto) = dove.iter().try_fold(&mut tutto, |t, k| t.get_mut(k)) else { return };
    match v {
        Value::Object(voci) if posto.is_object() => {
            for (k, v) in voci {
                prova(c, &[dove, &[k]].concat(), v);
            }
        }
        // Di un elenco si tengono le voci che si capiscono
        Value::Array(voci) if posto.is_array() => {
            let mut tenute = Vec::new();
            for v in voci {
                tenute.push(v);
                let mut t = serde_json::to_value(&*c).unwrap_or_default();
                if let Some(p) = dove.iter().try_fold(&mut t, |t, k| t.get_mut(k)) {
                    *p = Value::Array(tenute.clone());
                }
                if serde_json::from_value::<AppConfig>(t).is_err() {
                    tenute.pop();
                }
            }
            *posto = Value::Array(tenute);
            if let Ok(n) = serde_json::from_value(tutto) {
                *c = n;
            }
        }
        v => {
            *posto = v;
            if let Ok(n) = serde_json::from_value(tutto) {
                *c = n;
            }
        }
    }
}

pub fn save_config(cfg: &AppConfig) {
    let Some(path) = config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    scrivi_config(&path, cfg);
}

fn scrivi_config(path: &Path, cfg: &AppConfig) {
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let tmp = path.with_extension("json.tmp");
        // Sul disco davvero, prima di prendere il posto dell'altro: può saltare la corrente
        let scritto = fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()
        });
        if scritto.is_ok() {
            let _ = fs::copy(path, prima(path));
            if fs::rename(&tmp, path).is_err() {
                let _ = fs::write(path, &json);
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

pub fn is_autostart_enabled() -> bool {
    if crate::pacchetto::impacchettato() {
        return crate::pacchetto::avvio_acceso();
    }
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut cb_data: u32 = 0;
        let exists = RegQueryValueExW(hkey, RUN_VALUE_NAME, None, None, None, Some(&mut cb_data))
            .is_ok()
            && cb_data > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart(enabled: bool) -> bool {
    if crate::pacchetto::impacchettato() {
        crate::pacchetto::avvio(enabled);
        return is_autostart_enabled();
    }
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey).is_err() {
            return is_autostart_enabled();
        }
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                let _ = RegSetValueExW(hkey, RUN_VALUE_NAME, 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, RUN_VALUE_NAME);
        }
        let _ = RegCloseKey(hkey);
    }
    is_autostart_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::NotchStyle;

    #[test]
    fn chi_aveva_liquidnotch_ritrova_le_scelte() {
        let dir = std::env::temp_dir().join(format!("island-eredita-{}", std::process::id()));
        let [nuova, store, vecchia] = ["IslandNotch", "pacchetto", "LiquidNotch"].map(|n| dir.join(n));
        fs::create_dir_all(&vecchia).unwrap();
        fs::write(vecchia.join("config.json"), "{\"scala\": 120}").unwrap();
        fs::write(vecchia.join("meteo.json"), "{}").unwrap();
        eredita(&nuova, &[nuova.clone(), vecchia.clone()]);
        assert_eq!(leggi_config(&nuova.join("config.json")).scala, 120);
        assert!(nuova.join("meteo.json").is_file() && vecchia.join("config.json").is_file());
        // Una volta sola: le scelte nuove non si sovrascrivono
        fs::write(nuova.join("config.json"), "{\"scala\": 130}").unwrap();
        eredita(&nuova, std::slice::from_ref(&vecchia));
        assert_eq!(leggi_config(&nuova.join("config.json")).scala, 130);
        // Passando allo Store vale prima Island scaricato, poi LiquidNotch
        eredita(&store, &[nuova.clone(), vecchia]);
        assert_eq!(leggi_config(&store.join("config.json")).scala, 130);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_config_rotta_si_mette_da_parte() {
        let dir = std::env::temp_dir().join(format!("island-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (p, rotta) = (dir.join("config.json"), dir.join("config.json.rotto"));
        fs::write(&p, serde_json::to_string(&AppConfig { pinned: true, ..Default::default() }).unwrap()).unwrap();
        assert!(leggi_config(&p).pinned);
        assert!(!rotta.exists());
        fs::write(&p, "{\"pinned\": tr").unwrap();
        assert!(!leggi_config(&p).pinned);
        assert_eq!(fs::read_to_string(&rotta).unwrap(), "{\"pinned\": tr");
        // Salta la corrente mentre si scrive: si riparte dal salvataggio prima
        fs::remove_file(&p).unwrap();
        scrivi_config(&p, &AppConfig { scala: 110, ..Default::default() });
        scrivi_config(&p, &AppConfig { scala: 130, ..Default::default() });
        assert_eq!(leggi_config(&p).scala, 130);
        fs::write(&p, [0u8; 900]).unwrap();
        assert_eq!(leggi_config(&p).scala, 110);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Le impostazioni della 1.2.1, e in fondo quelle arrivate dopo, tutte diverse da quelle di partenza. Chi aggiorna deve ritrovarle una per una:
    /// se questa prova fallisce si è cambiato nome o significato a qualcosa, e va convertito in `sistema_valori`.
    const DELLA_1_2_1: &str = r#"{"style":"BezelNotch","glass_theme":"Crystal","pinned":true,"autostart":true,"hide_in_fullscreen":false,"capturable":true,
        "avvisi":false,"t3":false,"appunti":false,"partite":false,"allarme_gpu":70,"allarme_cpu":75,"lingua":"Italiano","ore12":true,"fahrenheit":true,
        "apri_con_clic":true,"scorciatoia":2,"scala":120,"in_vista":["Rete","Agente"],"agente":"Claude","quota_rimasta":false,"musica_davanti":false,
        "parole":true,"bolla":{"timer":false,"notifiche":false,"t3":false,"ripiano":false},"luminosita":true,
        "schede":{"casa":false,"media":false,"sistema":false,"timer":false,"ripiano":false,"agenti":false},"banner":false,"durata":"Lunga",
        "avvisa":{"brani":false,"dispositivi":false,"scaricati":false,"tasti":false,"privacy":false,"schermate":false,"saluto":false,"agenti":false,"attesa":false,"batteria":true},
        "prestazioni":"Risparmio","vetro_vivo":false,"antigravity":false,"animazioni":false,"aggiornamenti":false,"annunciata":"1.2.1",
        "chiedono":false,"rispondi":false,"rispondi_codex":true,"testo":false,"scorciatoia_testo":1,"scorciatoia_notifiche":2,"scorciatoia_microfono":1,"scorciatoia_aspetta":2}"#;

    #[test]
    fn un_aggiornamento_non_tocca_le_scelte() {
        let vecchia: Value = serde_json::from_str(DELLA_1_2_1).unwrap();
        let partenza = serde_json::to_value(AppConfig::default()).unwrap();
        let mut c = una_per_una(vecchia.clone());
        c.sistema_valori();
        let nuova = serde_json::to_value(&c).unwrap();
        for (k, v) in vecchia.as_object().unwrap() {
            assert_ne!(&partenza[k], v, "{k}: qui serve un valore diverso da quello di partenza");
            match v.as_object() {
                // Dentro ci possono essere voci nuove: contano quelle che c'erano
                Some(o) => o.iter().for_each(|(k2, v)| assert_eq!(&nuova[k][k2], v, "{k}.{k2} si è perso")),
                None => assert_eq!(&nuova[k], v, "{k} si è perso"),
            }
        }
        assert_eq!(c.scala_pillola, 120, "prima la dimensione era una sola");
    }

    #[test]
    fn un_valore_sconosciuto_non_porta_via_gli_altri() {
        let c = una_per_una(serde_json::from_str(r#"{"scala":130,"lingua":"Klingon","durata":7,"in_vista":["Rete","Oroscopo","Ram"],"schede":{"media":false,"timer":"boh"},"mai_visto":{"a":1},"ore12":true}"#).unwrap());
        assert_eq!((c.scala, c.lingua, c.durata, c.ore12), (130, Default::default(), Default::default(), true));
        assert_eq!(c.in_vista, [crate::voci::Voce::Rete, crate::voci::Voce::Ram]);
        assert_eq!(c.scala_pillola, 0, "da un file vecchio la pillola prende la misura del pannello");
        assert!(!c.schede.media && c.schede.timer);
    }

    #[test]
    fn config_serde_roundtrip() {
        let cfg = AppConfig {
            style: NotchStyle::FloatingPill,
            pinned: true,
            autostart: false,
            hide_in_fullscreen: false,
            glass_theme: crate::state::GlassTheme::Smoked,
            capturable: true,
            avvisi: false,
            allarme_gpu: 70,
            ..Default::default()
        };
        let s = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(parsed.style, NotchStyle::FloatingPill);
        assert!(parsed.pinned);
        assert!(!parsed.hide_in_fullscreen);
        assert_eq!(parsed.glass_theme, crate::state::GlassTheme::Smoked);
        assert!(parsed.capturable);
        assert!(!parsed.avvisi);
        assert_eq!((parsed.allarme_gpu, parsed.allarme_cpu), (70, 90));
    }

    #[test]
    fn config_parse_tolerates_utf8_bom() {
        let json = "\u{feff}{\"capturable\": true}";
        let parsed: AppConfig = serde_json::from_str(json.trim_start_matches('\u{feff}')).unwrap();
        assert!(parsed.capturable);
    }

    #[test]
    fn config_partial_json_uses_defaults() {
        let parsed: AppConfig = serde_json::from_str(r#"{"pinned": true}"#).unwrap();
        assert_eq!(parsed.style, NotchStyle::FloatingPill);
        assert!(parsed.pinned);
        assert!(parsed.hide_in_fullscreen);
        assert_eq!(parsed.glass_theme, crate::state::GlassTheme::Smoked);
        assert!(!parsed.capturable);
        assert!(parsed.avvisi);
        assert!(parsed.schede.media && parsed.avvisa.brani && parsed.vetro_vivo);
        assert_eq!(parsed.scala, 100);
    }

    #[test]
    fn valori_fuori_misura() {
        let mut c: AppConfig = serde_json::from_str(r#"{"scala": 900, "allarme_gpu": 30, "allarme_cpu": -4, "scorciatoia": 200, "schede": {"media": false}}"#).unwrap();
        c.sistema_valori();
        assert_eq!((c.scala, c.allarme_gpu, c.allarme_cpu, c.scorciatoia), (150, 60, 0, 0));
        assert!(!c.schede.media && c.schede.timer);
    }
}
