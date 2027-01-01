//! Aggiornamenti: una volta al giorno si guarda su GitHub se è uscita una versione nuova e lo si dice.
//! Scaricare e sostituire il programma succede solo con un clic, e se qualcosa va storto resta quello di prima.
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ring::digest::{digest, SHA256};
use serde_json::Value;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForMultipleObjects, CREATE_NO_WINDOW, DETACHED_PROCESS, EVENT_MODIFY_STATE,
};

use crate::eventi::{annuncia, Tipo};
use crate::lingua::{tf, tr};
use crate::state::{BackendCommand, SharedData};

const QUESTA: &str = env!("CARGO_PKG_VERSION");
const ULTIMA: &str = "https://api.github.com/repos/snowjug/Island/releases/latest";
/// Si scarica solo da qui
const FILE: &str = "https://github.com/snowjug/Island/releases/download/";
const PAGINE: &str = "https://github.com/snowjug/Island/releases";
const ZIP: &str = "Island.zip";
const EXE: &str = "Island.exe";
const TROPPO: usize = 64 << 20;

const OGNI: Duration = Duration::from_secs(24 * 3600);
const RIPROVA: Duration = Duration::from_secs(3600);

/// La versione nuova lo accende quando funziona: fino ad allora quella vecchia non se ne va.
const VIA: PCWSTR = w!("Local\\IslandNotch_Updated");
/// Quanto le si lascia per farlo
const PAZIENZA: u32 = 45_000;
/// Con questo riparte la versione vecchia; dopo c'è quella che non è partita
const NON_PARTITA: &str = "--non-partita";

#[derive(Clone, PartialEq, Debug)]
pub struct Uscita {
    pub versione: String,
    zip: String,
    /// SHA-256 dello zip, come lo dichiara GitHub
    impronta: String,
    peso: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Guaio {
    Rete,
    /// Lo zip è arrivato rovinato, o non è quello che ci si aspetta
    Zip,
    /// Nella cartella del programma non si può scrivere
    Cartella,
    /// La versione nuova non parte
    Avvio,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Stato {
    #[default]
    Fermo,
    Cerco,
    /// Controllato: non c'è niente di nuovo
    Attuale,
    /// Percentuale scaricata
    Scarico(u8),
    Fallito(Guaio),
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Novita {
    pub stato: Stato,
    /// Una versione più nuova di questa
    pub uscita: Option<Uscita>,
}

impl Novita {
    pub fn al_lavoro(&self) -> bool {
        matches!(self.stato, Stato::Cerco | Stato::Scarico(_))
    }
}

/// La pagina di una versione, con le sue novità.
pub fn pagina(versione: &str) -> String {
    format!("{PAGINE}/tag/v{versione}")
}

fn numeri(v: &str) -> Option<[u32; 3]> {
    let mut n = v.trim_start_matches('v').split('.').map(|x| x.parse().ok());
    let r = [n.next()??, n.next()??, n.next()??];
    n.next().is_none().then_some(r)
}

fn piu_nuova(a: &str, b: &str) -> bool {
    matches!((numeri(a), numeri(b)), (Some(a), Some(b)) if a > b)
}

/// Quello che GitHub racconta dell'ultima versione. Senza lo zip e la sua impronta non se ne fa niente.
fn leggi(v: &Value) -> Option<Uscita> {
    let versione = v.get("tag_name")?.as_str()?.trim_start_matches('v').to_string();
    numeri(&versione)?;
    let f = v.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(Value::as_str) == Some(ZIP))?;
    let zip = f.get("browser_download_url")?.as_str().filter(|u| u.starts_with(&origine("LN_FILE", FILE)))?.to_string();
    let impronta = f.get("digest")?.as_str()?.strip_prefix("sha256:").filter(|s| s.len() == 64)?.to_lowercase();
    let peso = f.get("size")?.as_u64().filter(|p| (1..=TROPPO as u64).contains(p))? as usize;
    Some(Uscita { versione, zip, impronta, peso })
}

fn chiedi(url: &str) -> Result<ureq::Response, Guaio> {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .user_agent(concat!("Island/", env!("CARGO_PKG_VERSION")))
        .build()
        .get(url)
        .call()
        .map_err(|_| Guaio::Rete)
}

/// Il banco può far finta di essere GitHub.
fn origine(variabile: &str, vera: &str) -> String {
    #[cfg(feature = "banco")]
    if let Ok(u) = std::env::var(variabile) {
        return u;
    }
    let _ = variabile;
    vera.to_string()
}

fn ultima() -> Result<Uscita, Guaio> {
    let v: Value = chiedi(&origine("LN_ULTIMA", ULTIMA))?.into_json().map_err(|_| Guaio::Rete)?;
    leggi(&v).ok_or(Guaio::Rete)
}

fn scrivi(data: &SharedData, f: impl FnOnce(&mut Novita)) {
    if let Ok(mut g) = data.lock() {
        f(&mut g.novita);
    }
    crate::sveglia();
}

/// Uno alla volta: dice se tocca a noi.
fn prenota(data: &SharedData, s: Stato) -> bool {
    data.lock().is_ok_and(|mut g| !g.novita.al_lavoro() && { g.novita.stato = s; true })
}

/// Err = non si è potuto sapere.
fn controlla(data: &SharedData) -> Result<(), ()> {
    if !prenota(data, Stato::Cerco) {
        return Ok(());
    }
    let r = ultima();
    let esito = r.as_ref().map(|_| ()).map_err(|_| ());
    scrivi(data, |n| match r {
        Ok(u) => {
            n.uscita = Some(u).filter(|u| piu_nuova(&u.versione, QUESTA));
            n.stato = match &n.uscita {
                Some(u) if non_partita().as_ref() == Some(&u.versione) => Stato::Fallito(Guaio::Avvio),
                Some(_) => Stato::Fermo,
                None => Stato::Attuale,
            };
        }
        Err(g) => n.stato = Stato::Fallito(g),
    });
    esito
}

/// "Controlla" nelle impostazioni.
pub fn controlla_adesso(data: SharedData) {
    std::thread::spawn(move || {
        let _ = controlla(&data);
    });
}

fn scarica(u: &Uscita, mut quanto: impl FnMut(u8)) -> Result<Vec<u8>, Guaio> {
    let mut flusso = chiedi(&u.zip)?.into_reader();
    let mut zip = Vec::with_capacity(u.peso);
    let mut pezzo = vec![0u8; 64 << 10];
    let mut detto = 0;
    loop {
        match flusso.read(&mut pezzo) {
            Ok(0) => break,
            Ok(n) => zip.extend_from_slice(&pezzo[..n]),
            Err(_) => return Err(Guaio::Rete),
        }
        if zip.len() > u.peso {
            return Err(Guaio::Zip);
        }
        let p = (zip.len() * 100 / u.peso) as u8;
        if p != detto {
            detto = p;
            quanto(p);
        }
    }
    if zip.len() < u.peso {
        return Err(Guaio::Rete);
    }
    let impronta: String = digest(&SHA256, &zip).as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if impronta == u.impronta { Ok(zip) } else { Err(Guaio::Zip) }
}

fn n16(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

fn n32(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// Il programma dentro lo zip, cercato nell'indice in fondo.
fn estrai(zip: &[u8]) -> Option<Vec<u8>> {
    let coda = (0..=zip.len().checked_sub(22)?).rev().take(70_000).find(|&i| zip[i..].starts_with(b"PK\x05\x06"))?;
    let mut i = n32(zip, coda + 16)?;
    for _ in 0..n16(zip, coda + 10)? {
        if !zip.get(i..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (modo, stretto, largo) = (n16(zip, i + 10)?, n32(zip, i + 20)?, n32(zip, i + 24)?);
        let (nome, extra, nota) = (n16(zip, i + 28)?, n16(zip, i + 30)?, n16(zip, i + 32)?);
        let titolo = String::from_utf8_lossy(zip.get(i + 46..i + 46 + nome)?).replace('\\', "/");
        if titolo.rsplit('/').next() != Some(EXE) {
            i += 46 + nome + extra + nota;
            continue;
        }
        let testa = n32(zip, i + 42)?;
        let da = testa + 30 + n16(zip, testa + 26)? + n16(zip, testa + 28)?;
        let dati = zip.get(da..da.checked_add(stretto)?)?;
        if largo > TROPPO {
            return None;
        }
        let mut exe = Vec::with_capacity(largo);
        match modo {
            0 => exe.extend_from_slice(dati),
            8 => {
                flate2::read::DeflateDecoder::new(dati).take(largo as u64 + 1).read_to_end(&mut exe).ok()?;
            }
            _ => return None,
        }
        return (exe.len() == largo && programma(&exe)).then_some(exe);
    }
    None
}

/// Un programma per Windows a 64 bit.
fn programma(b: &[u8]) -> bool {
    b.starts_with(b"MZ") && n32(b, 0x3C).is_some_and(|i| b.get(i..i + 6) == Some(b"PE\0\0\x64\x86"))
}

fn accanto(exe: &Path, coda: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(coda);
    s.into()
}

fn vecchio(exe: &Path) -> PathBuf {
    accanto(exe, ".previous-version")
}

/// Mette il programma nuovo al posto di quello in uso, che cambia nome: Windows non lascia sovrascriverlo.
fn scambia(exe: &Path, nuovo: &[u8]) -> Result<(), Guaio> {
    let (pronto, prima) = (accanto(exe, ".new-version"), vecchio(exe));
    let scritto = std::fs::File::create(&pronto).and_then(|mut f| {
        std::io::Write::write_all(&mut f, nuovo)?;
        f.sync_all()
    });
    let _ = std::fs::remove_file(&prima);
    let fatto = scritto.is_ok() && std::fs::rename(exe, &prima).is_ok() && {
        let entrato = std::fs::rename(&pronto, exe).is_ok();
        if !entrato {
            let _ = std::fs::rename(&prima, exe);
        }
        entrato
    };
    if !fatto {
        let _ = std::fs::remove_file(&pronto);
        return Err(Guaio::Cartella);
    }
    Ok(())
}

/// La versione nuova non parte: torna quella di prima.
fn annulla(exe: &Path) {
    if vecchio(exe).exists() && std::fs::remove_file(exe).is_ok() {
        let _ = std::fs::rename(vecchio(exe), exe);
    }
}

fn tutto(data: &SharedData, u: &Uscita) -> Result<(), Guaio> {
    let exe = std::env::current_exe().map_err(|_| Guaio::Cartella)?;
    let zip = scarica(u, |p| scrivi(data, |n| n.stato = Stato::Scarico(p)))?;
    scambia(&exe, &estrai(&zip).ok_or(Guaio::Zip)?)?;
    let via = unsafe { CreateEventW(None, true, false, VIA) }.map_or(0, |h| h.0 as isize);
    match avvia_programma(&exe, &[]) {
        Ok(nuova) => {
            if let Ok(mut g) = GUARDIA.lock() {
                *g = Some(Guardia { nuova, via, exe, versione: u.versione.clone() });
            }
            crate::esci();
            Ok(())
        }
        Err(_) => {
            annulla(&exe);
            Err(Guaio::Avvio)
        }
    }
}

/// Parte e aspetta da solo che questo sia uscito.
fn avvia_programma(exe: &Path, altro: &[&str]) -> std::io::Result<Child> {
    Command::new(exe).arg("--restart").args(altro).creation_flags(CREATE_NO_WINDOW.0 | DETACHED_PROCESS.0).spawn()
}

struct Guardia {
    nuova: Child,
    via: isize,
    exe: PathBuf,
    versione: String,
}

static GUARDIA: Mutex<Option<Guardia>> = Mutex::new(None);

/// L'ultima cosa che fa la versione vecchia, con le finestre già chiuse: guarda che la nuova stia in piedi.
/// Se si chiude o non dà segni di vita rimette a posto il programma di prima e lo fa ripartire.
pub fn veglia() {
    let Some(mut g) = GUARDIA.lock().ok().and_then(|mut g| g.take()) else { return };
    let chi = [HANDLE(g.via as *mut _), HANDLE(g.nuova.as_raw_handle())];
    if g.via == 0 || unsafe { WaitForMultipleObjects(&chi, false, PAZIENZA) } == WAIT_OBJECT_0 {
        return;
    }
    let _ = g.nuova.kill();
    let _ = g.nuova.wait();
    // Il file può restare occupato ancora un attimo
    for _ in 0..25 {
        annulla(&g.exe);
        if !vecchio(&g.exe).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = avvia_programma(&g.exe, &[NON_PARTITA, &g.versione]);
}

/// Alla versione vecchia, se sta aspettando: qui funziona tutto, può andarsene.
fn da_il_via() {
    std::thread::sleep(Duration::from_secs(2));
    if (0..10).any(|_| crate::risponde()) {
        unsafe {
            if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, VIA) {
                let _ = SetEvent(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// La versione che si è provato a mettere e non è partita.
fn non_partita() -> Option<String> {
    std::env::args().skip_while(|a| a != NON_PARTITA).nth(1)
}

/// "Aggiorna" nelle impostazioni: scarica, sostituisce e riparte.
pub fn installa(data: SharedData) {
    let Some(u) = data.lock().ok().and_then(|g| g.novita.uscita.clone()) else { return };
    if !prenota(&data, Stato::Scarico(0)) {
        return;
    }
    std::thread::spawn(move || {
        if let Err(g) = tutto(&data, &u) {
            scrivi(&data, |n| n.stato = Stato::Fallito(g));
        }
    });
}

/// Dopo un aggiornamento: lo dice, e quando si è visto che questa versione sta in piedi butta quella di prima.
fn appena_aggiornato(data: &SharedData) {
    let Ok(prima) = std::env::current_exe().map(|e| vecchio(&e)) else { return };
    if prima.exists() {
        std::thread::sleep(Duration::from_secs(2));
        annuncia(data, Tipo::Aggiornato, tf("Aggiornato alla {}", &[&QUESTA]), tr("Clicca per vedere le novità"), "");
        std::thread::sleep(Duration::from_secs(26));
        let _ = std::fs::remove_file(prima);
    }
}

pub fn avvia(data: SharedData, cmd: Sender<BackendCommand>) {
    // Dallo Store arriva un pacchetto che non si può riscrivere: le versioni nuove le porta lui
    if crate::pacchetto::impacchettato() {
        return;
    }
    std::thread::spawn(move || {
        da_il_via();
        appena_aggiornato(&data);
        let mut prossimo = Instant::now() + Duration::from_secs(20);
        if let Some(v) = non_partita() {
            prossimo = Instant::now();
            annuncia(&data, Tipo::Aggiorna, tf("La {} non è partita", &[&v]), tr("È tornata quella di prima"), "");
        }
        loop {
            std::thread::sleep(Duration::from_secs(10));
            let Ok((acceso, zitto)) = data.lock().map(|g| (g.config.aggiornamenti, g.silenzio)) else { return };
            if !acceso {
                continue;
            }
            if Instant::now() >= prossimo {
                prossimo = Instant::now() + if controlla(&data).is_ok() { OGNI } else { RIPROVA };
            }
            // Una volta per versione, e non mentre si gioca
            if zitto || crate::IN_GIOCO.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            let da_dire = data.lock().ok().and_then(|g| {
                g.novita.uscita.as_ref().filter(|u| !g.novita.al_lavoro() && u.versione != g.config.annunciata).map(|u| u.versione.clone())
            });
            if let Some(v) = da_dire {
                annuncia(&data, Tipo::Aggiorna, tf("È uscita la {}", &[&v]), tr("Clicca per aggiornare"), "");
                crate::cambia_config(&data, &cmd, |c| c.annunciata = v);
            }
        }
    });
}

#[cfg(feature = "banco")]
pub fn finta(versione: &str, stato: Stato) -> Novita {
    Novita { stato, uscita: Some(Uscita { versione: versione.into(), zip: String::new(), impronta: String::new(), peso: 1 }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn risposta() -> Value {
        json!({ "tag_name": "v1.2.0", "assets": [
            { "name": "altro.txt", "size": 3 },
            { "name": ZIP, "size": 100, "digest": format!("sha256:{}", "AB".repeat(32)), "browser_download_url": format!("{FILE}v1.2.0/Island.zip") },
        ]})
    }

    #[test]
    fn solo_versioni_piu_nuove() {
        assert!(piu_nuova("1.10.0", "1.9.9") && piu_nuova("2.0.0", "1.9.9") && piu_nuova("v1.1.2", "1.1.1"));
        assert!(!piu_nuova("1.1.1", "1.1.1") && !piu_nuova("1.1.0", "1.1.1") && !piu_nuova("boh", "1.1.1") && !piu_nuova("1.2", "1.1.1"));
        assert!(numeri(QUESTA).is_some());
    }

    #[test]
    fn si_fida_solo_di_quello_che_riconosce() {
        let u = leggi(&risposta()).unwrap();
        assert_eq!((u.versione.as_str(), u.peso, u.impronta), ("1.2.0", 100, "ab".repeat(32)));
        let cambia = |chiave: &str, v: Value| {
            let mut r = risposta();
            r["assets"][1][chiave] = v;
            leggi(&r)
        };
        assert!(cambia("browser_download_url", json!("https://example.com/Island.zip")).is_none());
        assert!(cambia("digest", Value::Null).is_none());
        assert!(cambia("size", json!(TROPPO + 1)).is_none());
        assert!(cambia("name", json!("x.zip")).is_none());
        assert!(leggi(&json!({ "message": "rate limit" })).is_none());
    }

    fn finto_exe() -> Vec<u8> {
        let mut b = vec![7u8; 5000];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x86].copy_from_slice(b"PE\0\0\x64\x86");
        b
    }

    /// Uno zip come lo fa Compress-Archive: due file, il nome con la barra rovescia.
    fn finto_zip(exe: &[u8]) -> Vec<u8> {
        let (mut z, mut indice) = (Vec::new(), Vec::new());
        for (nome, dati) in [(r"Island\README.txt", &b"ciao"[..]), (r"Island\Island.exe", exe)] {
            let mut c = Vec::new();
            flate2::read::DeflateEncoder::new(dati, flate2::Compression::fast()).read_to_end(&mut c).unwrap();
            let da = z.len() as u32;
            let misure = [(c.len() as u32).to_le_bytes(), (dati.len() as u32).to_le_bytes()].concat();
            let n = (nome.len() as u16).to_le_bytes();
            z.extend([&b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0"[..], &misure, &n, &[0, 0], nome.as_bytes(), &c].concat());
            indice.extend([&b"PK\x01\x02\x14\0\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0"[..], &misure, &n, &[0; 12], &da.to_le_bytes(), nome.as_bytes()].concat());
        }
        let da = z.len() as u32;
        z.extend(&indice);
        z.extend([&b"PK\x05\x06\0\0\0\0\x02\0\x02\0"[..], &(indice.len() as u32).to_le_bytes(), &da.to_le_bytes(), &[0, 0]].concat());
        z
    }

    #[test]
    fn trova_il_programma_nello_zip() {
        let exe = finto_exe();
        let z = finto_zip(&exe);
        assert_eq!(estrai(&z).unwrap(), exe);
        assert!(estrai(&finto_zip(b"non sono un programma")).is_none());
        // Un file rotto in qualunque punto non fa cadere niente
        for n in 0..z.len() {
            let _ = estrai(&z[..n]);
            let mut rotto = z.clone();
            rotto[n] ^= 0xFF;
            let _ = estrai(&rotto);
        }
    }

    #[test]
    fn scambia_e_torna_indietro() {
        let d = std::env::temp_dir().join(format!("island-aggiorna-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join(EXE);
        std::fs::write(&exe, "uno").unwrap();
        let letto = || std::fs::read_to_string(&exe).unwrap();
        scambia(&exe, b"due").unwrap();
        assert_eq!((letto(), std::fs::read_to_string(vecchio(&exe)).unwrap()), ("due".into(), "uno".into()));
        annulla(&exe);
        assert_eq!(letto(), "uno");
        assert!(!vecchio(&exe).exists());
        // Senza niente a cui tornare resta quello che c'è
        annulla(&exe);
        assert_eq!(letto(), "uno");
        // Il nuovo non si può scrivere: quello di prima non si tocca
        std::fs::create_dir(accanto(&exe, ".new-version")).unwrap();
        assert_eq!(scambia(&exe, b"tre"), Err(Guaio::Cartella));
        assert_eq!(letto(), "uno");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Con la rete: `cargo test -- --ignored la_versione_vera`
    #[test]
    #[ignore]
    fn la_versione_vera_si_scarica() {
        let u = ultima().unwrap();
        let mut detti = Vec::new();
        let zip = scarica(&u, |p| detti.push(p)).unwrap();
        assert!(estrai(&zip).unwrap().len() > 1 << 20);
        assert!(detti.is_sorted() && detti.last() == Some(&100));
        assert_eq!(scarica(&Uscita { impronta: "0".repeat(64), ..u }, |_| ()), Err(Guaio::Zip));
    }
}
