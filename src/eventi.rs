//! Attività dal vivo: piccoli avvisi per le cose che succedono mentre si usa il PC (brano nuovo, cuffie,
//! controller, chiavette, download, microfono...) e le spie di microfono e webcam in uso.
//! Un solo thread leggero; le letture più care si fanno ogni uno o due secondi.
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use windows::core::PCWSTR;
use windows::Win32::Devices::HumanInterfaceDevice::HidD_GetProductString;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD,
    RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};
use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUTDEVICELIST, RIDI_DEVICEINFO, RIDI_DEVICENAME,
    RID_DEVICE_INFO, RIM_TYPEHID,
};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

use crate::lingua::{decimale, tf, tr};
use crate::finestre::Chi;
use crate::state::{ActiveTab, SharedData};
use crate::theme::{ARANCIO, ACCENTO, VERDE, ROSSO, VIOLA};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tipo {
    Brano,
    Audio,
    Controller,
    ControllerVia,
    Disco,
    DiscoVia,
    Scaricato,
    MicAcceso,
    MicSpento,
    Maiusc,
    MaiuscVia,
    Sblocco,
    UsaMic,
    UsaCam,
    T3Finito,
    T3Errore,
    T3Aspetta,
    Partita,
    Allarme,
    Schermata,
    /// Letto dallo schermo e messo negli appunti
    Testo,
    TestoNo,
    /// Un agente IA sta per finire la quota
    Quota,
    InCarica,
    Staccata,
    /// Batteria quasi a terra
    Scarica,
    /// C'è una versione nuova di Island
    Aggiorna,
    Aggiornato,
}

impl Tipo {
    /// Avvisi sullo stesso argomento: il nuovo prende il posto del vecchio invece di mettersi in fila.
    pub fn gruppo(self) -> u8 {
        match self {
            Tipo::Brano => 0,
            Tipo::Audio => 1,
            Tipo::Controller | Tipo::ControllerVia => 2,
            Tipo::Disco | Tipo::DiscoVia => 3,
            Tipo::Scaricato => 4,
            Tipo::MicAcceso | Tipo::MicSpento => 5,
            Tipo::Maiusc | Tipo::MaiuscVia => 6,
            Tipo::Sblocco => 7,
            Tipo::UsaMic => 8,
            Tipo::UsaCam => 9,
            Tipo::T3Finito | Tipo::T3Errore | Tipo::T3Aspetta => 10,
            Tipo::Partita => 11,
            Tipo::Allarme => 12,
            Tipo::Schermata => 13,
            Tipo::Quota => 14,
            Tipo::InCarica | Tipo::Staccata | Tipo::Scarica => 15,
            Tipo::Aggiorna | Tipo::Aggiornato => 16,
            Tipo::Testo | Tipo::TestoNo => 17,
        }
    }

    /// Ha un suo interruttore: non dipende da "Attività dal vivo".
    pub fn proprio(self) -> bool {
        matches!(self.gruppo(), 10..=12 | 14..=17)
    }

    /// Acceso nelle impostazioni?
    pub fn voluto(self, a: &crate::state::Avvisa) -> bool {
        match self.gruppo() {
            0 => a.brani,
            1..=3 => a.dispositivi,
            4 => a.scaricati,
            5 | 6 => a.tasti,
            7 => a.saluto,
            8 | 9 => a.privacy,
            13 => a.schermate,
            _ => true,
        }
    }

    /// Merita di scendere anche sopra a un gioco: non volume, brani e Bloc Maiusc.
    pub fn in_gioco(self) -> bool {
        self.gruppo() != 16 && (self.proprio() || matches!(self.gruppo(), 2 | 5 | 13))
    }

    /// Per quanti secondi vale ancora la pena mostrarlo (es. eravamo nascosti dietro a un gioco).
    pub fn scade(self) -> u64 {
        if self.proprio() && self.gruppo() != 17 { 900 } else { 4 }
    }

    /// Una riga sola, più stretto.
    pub fn breve(self) -> bool {
        matches!(self, Tipo::MicAcceso | Tipo::MicSpento | Tipo::Maiusc | Tipo::MaiuscVia)
    }

    pub fn durata(self) -> f32 {
        match self {
            Tipo::Scaricato => 4.5,
            Tipo::T3Finito | Tipo::T3Errore => 7.0,
            Tipo::T3Aspetta | Tipo::Partita => 12.0,
            Tipo::Allarme | Tipo::Quota | Tipo::Scarica | Tipo::Aggiorna | Tipo::Aggiornato => 8.0,
            Tipo::Schermata => 6.0,
            Tipo::Testo | Tipo::TestoNo => 4.0,
            Tipo::Brano | Tipo::Audio | Tipo::Disco | Tipo::Controller | Tipo::Sblocco => 3.0,
            _ if self.breve() => 1.5,
            _ => 2.4,
        }
    }

    pub fn tinta(self) -> Option<[u8; 3]> {
        match self {
            Tipo::Brano => None,
            Tipo::Audio | Tipo::Scaricato | Tipo::Schermata | Tipo::Testo | Tipo::Aggiorna => Some(ACCENTO),
            Tipo::Controller => Some(VIOLA),
            Tipo::Disco | Tipo::Sblocco | Tipo::Maiusc | Tipo::UsaCam => Some(VERDE),
            Tipo::MicAcceso | Tipo::UsaMic => Some(ARANCIO),
            Tipo::T3Finito => Some(VERDE),
            Tipo::T3Aspetta | Tipo::Quota | Tipo::Scarica => Some(ARANCIO),
            Tipo::InCarica | Tipo::Aggiornato => Some(VERDE),
            Tipo::Staccata => Some(ACCENTO),
            Tipo::Partita => Some(VIOLA),
            Tipo::MicSpento | Tipo::T3Errore | Tipo::Allarme => Some(ROSSO),
            Tipo::ControllerVia | Tipo::DiscoVia | Tipo::MaiuscVia | Tipo::TestoNo => Some([150, 150, 165]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Evento {
    pub id: u64,
    pub tipo: Tipo,
    pub titolo: String,
    pub sotto: String,
    /// Cosa aprire con un clic (file, unità, conversazione) o chi è stato: vedi `dove`.
    pub apri: String,
    pub quando: Instant,
    /// Anteprima al posto dell'icona
    pub mini: Option<(u64, Arc<crate::appunti::Miniatura>)>,
}

/// Dove porta un clic su un avviso.
#[derive(Clone, Debug, PartialEq)]
pub enum Dove {
    /// Si chiude e basta: non c'è altro da vedere
    Niente,
    Scheda(ActiveTab),
    /// Il Centro con le uscite audio e il volume delle app
    Uscite,
    Programmi,
    Aggiornamenti,
    Novita,
    /// Chi sta suonando
    Lettore,
    Finestra(Chi),
    Apri(String),
    Impostazioni(&'static str),
}

impl Evento {
    pub fn dove(&self) -> Dove {
        match self.tipo {
            Tipo::Brano => Dove::Lettore,
            Tipo::Audio => Dove::Uscite,
            Tipo::MicAcceso | Tipo::MicSpento => Dove::Scheda(ActiveTab::ControlCenter),
            Tipo::UsaMic | Tipo::UsaCam => Dove::Finestra(Chi::Usa { chiave: self.apri.clone(), webcam: self.tipo == Tipo::UsaCam }),
            Tipo::Allarme => Dove::Programmi,
            Tipo::Partita => Dove::Scheda(ActiveTab::Monitor),
            Tipo::Quota => Dove::Scheda(ActiveTab::Agenti),
            Tipo::InCarica | Tipo::Staccata | Tipo::Scarica => Dove::Impostazioni("ms-settings:batterysaver"),
            Tipo::Aggiorna => Dove::Aggiornamenti,
            Tipo::Aggiornato => Dove::Novita,
            Tipo::Sblocco => Dove::Scheda(ActiveTab::Casa),
            Tipo::Testo if !self.apri.is_empty() => Dove::Scheda(ActiveTab::Appunti),
            _ if !self.apri.is_empty() => Dove::Apri(self.apri.clone()),
            _ => Dove::Niente,
        }
    }

    pub fn misura(&self) -> (f32, f32) {
        let n = self.titolo.chars().count().max(self.sotto.chars().count() * 9 / 10) as f32;
        if self.tipo.breve() {
            ((74.0 + n * 7.4).clamp(170.0, 280.0), 38.0)
        } else {
            let coda = match self.tipo { Tipo::Brano => 34.0, Tipo::Schermata => 16.0, _ => 0.0 };
            ((92.0 + coda + n * 7.4).clamp(236.0, 372.0), 54.0)
        }
    }
}

pub fn annuncia(data: &SharedData, tipo: Tipo, titolo: impl Into<String>, sotto: impl Into<String>, apri: impl Into<String>) {
    annuncia_con(data, tipo, titolo, sotto, apri, None);
}

pub fn annuncia_con(
    data: &SharedData, tipo: Tipo, titolo: impl Into<String>, sotto: impl Into<String>, apri: impl Into<String>,
    mini: Option<(u64, Arc<crate::appunti::Miniatura>)>,
) {
    if let Ok(mut g) = data.lock() {
        if !tipo.proprio() && !(g.config.avvisi && tipo.voluto(&g.config.avvisa)) {
            return;
        }
        g.eventi_seq += 1;
        let id = g.eventi_seq;
        g.eventi.push(Evento { id, tipo, titolo: titolo.into(), sotto: sotto.into(), apri: apri.into(), quando: Instant::now(), mini });
        let troppi = g.eventi.len().saturating_sub(6);
        g.eventi.drain(..troppi);
    }
    crate::sveglia();
}

pub fn largo(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

/// Un testo del registro, sotto l'utente corrente.
pub fn testo_registro(chiave: &str, valore: &str) -> Option<String> {
    let (c, v) = (largo(chiave), largo(valore));
    let mut b = [0u16; 1024];
    let mut l = std::mem::size_of_val(&b) as u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(c.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut l)).ok().ok()?;
    }
    Some(fino_a_zero(&b)).filter(|s| !s.is_empty())
}

pub fn sottochiavi(chiave: &str) -> Vec<String> {
    let Some(k) = apri_chiave(HKEY_CURRENT_USER, chiave) else { return Vec::new() };
    let mut v = Vec::new();
    for i in 0.. {
        let mut b = [0u16; 256];
        let mut l = b.len() as u32;
        let e = unsafe { RegEnumKeyExW(k, i, windows::core::PWSTR(b.as_mut_ptr()), &mut l, None, windows::core::PWSTR::null(), None, None) };
        if e.is_err() {
            break;
        }
        v.push(fino_a_zero(&b));
    }
    unsafe {
        let _ = RegCloseKey(k);
    }
    v
}

fn fino_a_zero(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).trim().to_string()
}

// ── Unità ────────────────────────────────────────────────────────────────────

fn nome_unita(radice: &str) -> Option<String> {
    let w = largo(radice);
    unsafe {
        // 2 = rimovibile, 3 = disco. Rete, CD e unità virtuali strane non interessano.
        if !matches!(GetDriveTypeW(PCWSTR(w.as_ptr())), 2 | 3) {
            return None;
        }
        let mut nome = [0u16; 64];
        GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut nome), None, None, None, None).ok()?;
        let n = fino_a_zero(&nome);
        Some(if n.is_empty() { tr("Unità USB").into() } else { n })
    }
}

// ── Download ─────────────────────────────────────────────────────────────────

fn cartella_download() -> Option<PathBuf> {
    cartella(&FOLDERID_Downloads)
}

pub fn cartella(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.map(PathBuf::from)
    }
}

pub fn incompleto(nome: &str) -> bool {
    let n = nome.to_lowercase();
    n == "desktop.ini" || n.starts_with('~') || n.starts_with('.')
        || [".crdownload", ".part", ".partial", ".tmp", ".download", ".opdownload", ".aria2", ".!ut"].iter().any(|e| n.ends_with(e))
}

/// Un file che il browser sta ancora scrivendo.
fn parziale(nome: &str) -> bool {
    let n = nome.to_lowercase();
    [".crdownload", ".part", ".partial", ".download", ".opdownload", ".aria2", ".!ut"].iter().any(|e| n.ends_with(e))
}

/// Il nome che avrà alla fine. Vuoto se il browser non l'ha ancora deciso ("Non confermato 81223.crdownload").
fn nome_finale(nome: &str, altri: &HashSet<String>) -> String {
    let n = nome.rsplit_once('.').map_or(nome, |x| x.0);
    // Firefox scrive "foto.k3Jx9QaZ.zip.part" accanto a un "foto.zip" vuoto
    let p: Vec<&str> = n.split('.').collect();
    if p.len() >= 3 && p[p.len() - 2].len() == 8 && p[p.len() - 2].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        let senza = format!("{}.{}", p[..p.len() - 2].join("."), p[p.len() - 1]);
        if altri.contains(&senza) {
            return senza;
        }
    }
    let numerato = !n.contains('.') && n.rsplit_once(' ').is_some_and(|(_, c)| c.len() >= 4 && c.bytes().all(|b| b.is_ascii_digit()));
    if numerato { String::new() } else { n.to_string() }
}

/// Un download che sta crescendo.
#[derive(Clone, Debug, PartialEq)]
pub struct Scarico {
    /// Vuoto finché il browser non sa come chiamarlo
    pub nome: String,
    pub percorso: String,
    pub byte: u64,
    pub al_secondo: f32,
}

impl Scarico {
    pub fn come_va(&self) -> String {
        if self.al_secondo < 1024.0 { peso(self.byte) } else { format!("{} · {}/s", peso(self.byte), peso(self.al_secondo as u64)) }
    }
}

/// Quanto è cresciuto un file non finito.
struct Crescita {
    byte: u64,
    guardato: Instant,
    /// Da quando cresce, e l'ultima volta che l'ha fatto
    cresce: Option<(Instant, Instant)>,
    al_secondo: f32,
}

impl Crescita {
    fn nuova(byte: u64, ora: Instant) -> Self {
        Self { byte, guardato: ora, cresce: None, al_secondo: 0.0 }
    }

    fn passo(&mut self, byte: u64, ora: Instant) {
        let dt = ora.duration_since(self.guardato).as_secs_f32().max(0.05);
        let v = byte.saturating_sub(self.byte) as f32 / dt;
        self.al_secondo = if self.cresce.is_none() { v } else { self.al_secondo + (v - self.al_secondo) * 0.3 };
        if byte > self.byte {
            self.cresce = Some((self.cresce.map_or(self.guardato, |c| c.0), ora));
        }
        (self.byte, self.guardato) = (byte, ora);
    }

    /// Quelli che finiscono subito non meritano una bolla. Quelli in pausa o abbandonati nemmeno.
    fn in_corso(&self, ora: Instant) -> bool {
        self.cresce.is_some_and(|(da, a)| a.duration_since(da) >= Duration::from_millis(1900) && ora.duration_since(a) < Duration::from_secs(8))
    }
}

fn file_in(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .filter(|n| !incompleto(n) || parziale(n))
        .collect()
}

/// I browser marchiano i file scaricati: così non si annunciano copie ed estrazioni.
fn viene_da_internet(f: &Path) -> bool {
    let mut s = f.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    std::fs::metadata(s).is_ok()
}

fn peso(b: u64) -> String {
    let m = b as f64 / 1_048_576.0;
    if m >= 1024.0 {
        decimale(format!("{:.1} GB", m / 1024.0))
    } else if m >= 1.0 {
        format!("{m:.0} MB")
    } else {
        format!("{} KB", (b / 1024).max(1))
    }
}

struct Scaricati {
    dir: PathBuf,
    mtime: Option<SystemTime>,
    noti: HashSet<String>,
    attesa: HashMap<String, Instant>,
    parziali: HashMap<String, Crescita>,
}

impl Scaricati {
    fn nuovo(dir: PathBuf) -> Self {
        let mtime = std::fs::metadata(&dir).and_then(|m| m.modified()).ok();
        let mut s = Self { noti: HashSet::new(), dir, mtime, attesa: HashMap::new(), parziali: HashMap::new() };
        s.noti = s.rileggi();
        s
    }

    /// I file finiti; quelli a metà si tengono d'occhio a parte.
    fn rileggi(&mut self) -> HashSet<String> {
        let (a_meta, finiti): (HashSet<_>, HashSet<_>) = file_in(&self.dir).into_iter().partition(|n| parziale(n));
        self.parziali.retain(|n, _| a_meta.contains(n));
        for n in a_meta {
            let b = std::fs::metadata(self.dir.join(&n)).map_or(0, |m| m.len());
            self.parziali.entry(n).or_insert_with(|| Crescita::nuova(b, Instant::now()));
        }
        finiti
    }

    /// Quelli in corso adesso, dal più grosso. Va chiamata dopo `controlla`, che li trova.
    fn in_corso(&mut self, ora: Instant) -> Vec<Scarico> {
        let mut v = Vec::new();
        for (n, c) in &mut self.parziali {
            let p = self.dir.join(n);
            // La cartella dice una dimensione vecchia: va chiesta al file
            let Ok(b) = std::fs::metadata(&p).map(|m| m.len()) else { continue };
            c.passo(b, ora);
            if c.in_corso(ora) {
                v.push(Scarico { nome: nome_finale(n, &self.noti), percorso: p.to_string_lossy().into_owned(), byte: b, al_secondo: c.al_secondo });
            }
        }
        v.sort_by(|a, b| b.byte.cmp(&a.byte).then_with(|| a.percorso.cmp(&b.percorso)));
        v
    }

    fn controlla(&mut self) -> Vec<(String, PathBuf, u64)> {
        // La cartella si rilegge solo quando cambia
        let mtime = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        if mtime != self.mtime {
            self.mtime = mtime;
            let ora = self.rileggi();
            for n in ora.difference(&self.noti) {
                self.attesa.insert(n.clone(), Instant::now());
            }
            self.attesa.retain(|n, _| ora.contains(n));
            self.noti = ora;
        }
        let mut pronti = Vec::new();
        let dir = &self.dir;
        self.attesa.retain(|n, da| {
            let p = dir.join(n);
            let b = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if b > 0 && viene_da_internet(&p) {
                pronti.push((n.clone(), p, b));
                return false;
            }
            da.elapsed() < Duration::from_secs(20)
        });
        pronti
    }
}

// ── Controller ───────────────────────────────────────────────────────────────

fn nome_controller(percorso: &str, vid: u32, pid: u32) -> String {
    match (vid, pid) {
        (0x054C, 0x0CE6) => return "DualSense".into(),
        (0x054C, 0x0DF2) => return "DualSense Edge".into(),
        (0x054C, 0x05C4 | 0x09CC) => return "DualShock 4".into(),
        (0x045E, _) => return tr("Controller Xbox").into(),
        (0x057E, 0x2009) => return "Switch Pro Controller".into(),
        _ => {}
    }
    let w = largo(percorso);
    unsafe {
        let Ok(h) = CreateFileW(PCWSTR(w.as_ptr()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, HANDLE::default()) else {
            return "Controller".into();
        };
        let mut b = [0u16; 126];
        let ok = HidD_GetProductString(h, b.as_mut_ptr() as *mut c_void, std::mem::size_of_val(&b) as u32).as_bool();
        let _ = CloseHandle(h);
        let n = fino_a_zero(&b);
        if ok && !n.is_empty() { n } else { "Controller".into() }
    }
}

/// Percorso del dispositivo → nome, solo per joystick e gamepad.
fn controller(noti: &HashMap<String, String>) -> Option<HashMap<String, String>> {
    unsafe {
        let dim = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
        let mut n = 0u32;
        GetRawInputDeviceList(None, &mut n, dim);
        let mut v = vec![RAWINPUTDEVICELIST::default(); n as usize + 4];
        n = v.len() as u32;
        let letti = GetRawInputDeviceList(Some(v.as_mut_ptr()), &mut n, dim);
        if letti == u32::MAX {
            return None;
        }
        let mut out = HashMap::new();
        for d in &v[..letti as usize] {
            if d.dwType != RIM_TYPEHID {
                continue;
            }
            let mut info = RID_DEVICE_INFO { cbSize: std::mem::size_of::<RID_DEVICE_INFO>() as u32, ..Default::default() };
            let mut l = info.cbSize;
            if GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, Some(&mut info as *mut _ as *mut c_void), &mut l) as i32 <= 0 {
                continue;
            }
            let hid = info.Anonymous.hid;
            if hid.usUsagePage != 1 || !matches!(hid.usUsage, 4 | 5) {
                continue;
            }
            let mut b = [0u16; 512];
            let mut l = b.len() as u32;
            if GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICENAME, Some(b.as_mut_ptr() as *mut c_void), &mut l) as i32 <= 0 {
                continue;
            }
            let p = fino_a_zero(&b);
            let nome = noti.get(&p).cloned().unwrap_or_else(|| nome_controller(&p, hid.dwVendorId, hid.dwProductId));
            out.insert(p, nome);
        }
        Some(out)
    }
}

// ── Microfono e webcam in uso ────────────────────────────────────────────────

fn apri_chiave(padre: HKEY, nome: &str) -> Option<HKEY> {
    let w = largo(nome);
    let mut k = HKEY::default();
    unsafe { RegOpenKeyExW(padre, PCWSTR(w.as_ptr()), 0, KEY_READ, &mut k).is_ok().then_some(k) }
}

fn quando(k: HKEY, app: &str, valore: &str) -> Option<u64> {
    let (a, v) = (largo(app), largo(valore));
    let (mut n, mut l) = (0u64, 8u32);
    unsafe {
        RegGetValueW(k, PCWSTR(a.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_QWORD, None, Some(&mut n as *mut _ as *mut c_void), Some(&mut l))
            .is_ok()
            .then_some(n)
    }
}

pub fn nome_da_chiave(chiave: &str) -> String {
    if let Some(exe) = chiave.rsplit('#').next().filter(|_| chiave.contains('#')) {
        return crate::monitors::nome_programma(exe);
    }
    // Pacchetto dello Store: "Microsoft.WindowsCamera_8wekyb3d8bbwe"
    let n = chiave.split('_').next().unwrap_or(chiave);
    let n = n.rsplit('.').next().unwrap_or(n);
    n.strip_prefix("Windows").filter(|s| !s.is_empty()).unwrap_or(n).to_string()
}

/// Il notch stesso non conta: Windows lo segna col percorso dell'eseguibile, o col nome del pacchetto.
/// Il nome da solo non basta: anche un altro programma può chiamarsi Island.
fn sono_io(app: &str) -> bool {
    let app = app.to_lowercase();
    let mio = std::env::current_exe().ok().map(|p| p.to_string_lossy().replace('\\', "#").to_lowercase());
    mio.is_some_and(|m| m == app) || app.contains("islandnotch")
}

/// Chi sta usando la risorsa, come lo scrive Windows. Le voci più vecchie dell'accensione sono residui di spegnimenti bruschi.
fn in_uso(risorsa: &str, accensione: u64) -> Option<String> {
    let base = format!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{risorsa}");
    for ramo in [base.clone(), format!("{base}\\NonPackaged")] {
        let Some(k) = apri_chiave(HKEY_CURRENT_USER, &ramo) else { continue };
        let mut trovato = None;
        for i in 0.. {
            let mut b = [0u16; 512];
            let mut l = b.len() as u32;
            let e = unsafe { RegEnumKeyExW(k, i, windows::core::PWSTR(b.as_mut_ptr()), &mut l, None, windows::core::PWSTR::null(), None, None) };
            if e.is_err() {
                break;
            }
            let app = fino_a_zero(&b);
            if quando(k, &app, "LastUsedTimeStop") == Some(0) && quando(k, &app, "LastUsedTimeStart").is_some_and(|t| t > accensione) {
                if !sono_io(&app) {
                    trovato = Some(app);
                    break;
                }
            }
        }
        unsafe {
            let _ = RegCloseKey(k);
        }
        if trovato.is_some() {
            return trovato;
        }
    }
    None
}

// ── Il giro ──────────────────────────────────────────────────────────────────

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        // Prima si lascia assestare tutto: quello che c'è già all'avvio non è una novità
        std::thread::sleep(Duration::from_secs(4));
        let accensione = {
            let ora = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
            // FILETIME: decimi di microsecondo dal 1601
            (ora + 11_644_473_600_000 - unsafe { GetTickCount64() }) * 10_000
        };
        let maiusc = || unsafe { GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0 };
        let mut caps = maiusc();
        let mut unita = unsafe { GetLogicalDrives() };
        let mut nomi: HashMap<char, String> = HashMap::new();
        let mut scaricati = cartella_download().map(Scaricati::nuovo);
        let mut pad = controller(&HashMap::new()).unwrap_or_default();
        let (mut brano, mut candidato) = (String::new(), (String::new(), 0u8));
        let (mut uscita, mut mic_muto) = (String::new(), None);
        let mut giro = 0u32;
        let mut batteria = crate::batteria::leggi();
        if let Ok(mut g) = data.lock() {
            g.batteria = batteria;
        }
        loop {
            giro = giro.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(125));

            let c = maiusc();
            if c != caps {
                caps = c;
                let (t, s) = if c { (Tipo::Maiusc, tr("Bloc Maiusc attivo")) } else { (Tipo::MaiuscVia, tr("Bloc Maiusc disattivo")) };
                annuncia(&data, t, s, "", "");
            }

            if giro % 2 == 0 {
                let Ok((titolo, artista, suona, dev, mic)) = data.lock().map(|g| {
                    (g.media.title.clone(), g.media.artist.clone(), g.media.playing, g.audio.active_device_name.clone(), g.mic.available.then_some(g.mic.muted))
                }) else {
                    return;
                };
                // Il titolo deve restare fermo un attimo: i lettori lo aggiornano a pezzi
                if suona && !titolo.is_empty() && titolo != brano {
                    if candidato.0 == titolo {
                        candidato.1 += 1;
                    } else {
                        candidato = (titolo.clone(), 0);
                    }
                    if candidato.1 >= 2 {
                        if !brano.is_empty() {
                            annuncia(&data, Tipo::Brano, titolo.clone(), artista, "");
                        }
                        brano = titolo;
                    }
                }
                if !dev.is_empty() && dev != uscita {
                    if !uscita.is_empty() {
                        annuncia(&data, Tipo::Audio, dev.clone(), tr("Uscita audio"), "");
                    }
                    uscita = dev;
                }
                if let Some(m) = mic {
                    if mic_muto.is_some_and(|p| p != m) {
                        let (t, s) = if m { (Tipo::MicSpento, tr("Microfono spento")) } else { (Tipo::MicAcceso, tr("Microfono acceso")) };
                        annuncia(&data, t, s, "", "");
                    }
                    mic_muto = Some(m);
                }
            }

            if giro % 8 == 0 {
                let ora = unsafe { GetLogicalDrives() };
                for i in 0..26u32 {
                    let (bit, lettera) = (1 << i, (b'A' + i as u8) as char);
                    let radice = format!("{lettera}:\\");
                    if ora & bit != 0 && unita & bit == 0 {
                        if let Some(n) = nome_unita(&radice) {
                            annuncia(&data, Tipo::Disco, n.clone(), tf("Collegata come {}:", &[&lettera]), radice);
                            nomi.insert(lettera, n);
                        }
                    } else if ora & bit == 0 && unita & bit != 0 {
                        if let Some(n) = nomi.remove(&lettera) {
                            annuncia(&data, Tipo::DiscoVia, n, tr("Scollegata"), "");
                        }
                    }
                }
                unita = ora;
                for (nome, percorso, b) in scaricati.as_mut().map(|s| s.controlla()).unwrap_or_default() {
                    annuncia(&data, Tipo::Scaricato, nome, tf("Scaricato · {}", &[&peso(b)]), percorso.to_string_lossy());
                }
                let in_corso = scaricati.as_mut().map(|s| s.in_corso(Instant::now())).unwrap_or_default();
                let cambiati = data.lock().is_ok_and(|mut g| {
                    let quali = |v: &[Scarico]| v.iter().map(|s| s.percorso.clone()).collect::<Vec<_>>();
                    let diversi = quali(&g.scarichi) != quali(&in_corso);
                    g.scarichi = in_corso;
                    diversi
                });
                if cambiati {
                    crate::sveglia();
                }
            }

            // Sui PC fissi non c'è niente da guardare
            if let (true, Some(prima)) = (giro % 8 == 6, batteria) {
                if let Some(ora) = crate::batteria::leggi().filter(|o| *o != prima) {
                    batteria = Some(ora);
                    let vuole = data.lock().is_ok_and(|mut g| {
                        g.batteria = batteria;
                        g.config.avvisa.batteria
                    });
                    crate::sveglia();
                    if let Some(t) = crate::batteria::novita(prima, ora).filter(|_| vuole) {
                        let s = match t { Tipo::InCarica => tr("In carica"), Tipo::Staccata => tr("A batteria"), _ => tr("Batteria quasi scarica") };
                        annuncia(&data, t, s, format!("{}%", ora.pct), "");
                    }
                }
            }

            if giro % 16 == 4 {
                if let Some(ora) = controller(&pad) {
                    if let Some((_, n)) = ora.iter().find(|(p, _)| !pad.contains_key(*p)) {
                        annuncia(&data, Tipo::Controller, n.clone(), tr("Collegato"), "");
                    } else if let Some((_, n)) = pad.iter().find(|(p, _)| !ora.contains_key(*p)) {
                        annuncia(&data, Tipo::ControllerVia, n.clone(), tr("Scollegato"), "");
                    }
                    pad = ora;
                }
            }

            if giro % 16 == 12 {
                let chi = [in_uso("microphone", accensione), in_uso("webcam", accensione)];
                let ora = [0, 1].map(|i: usize| chi[i].as_deref().map(nome_da_chiave));
                let prima = data.lock().map(|g| g.in_uso.clone()).unwrap_or_default();
                if ora != prima {
                    if let Ok(mut g) = data.lock() {
                        g.in_uso = ora.clone();
                    }
                    crate::sveglia();
                    for (i, (t, s)) in [(Tipo::UsaMic, tr("Sta usando il microfono")), (Tipo::UsaCam, tr("Sta usando la webcam"))].into_iter().enumerate() {
                        if let Some(n) = ora[i].as_ref().filter(|_| ora[i] != prima[i]) {
                            annuncia(&data, t, n.clone(), s, chi[i].clone().unwrap_or_default());
                        }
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
    fn riconosce_i_download_a_meta() {
        for n in ["Non confermato 123.crdownload", "film.mkv.part", "a.TMP", "desktop.ini", "~$doc.docx"] {
            assert!(incompleto(n), "{n}");
        }
        assert!(!incompleto("foto.partenza.jpg"));
    }

    #[test]
    fn ogni_avviso_porta_al_posto_giusto() {
        let dove = |tipo, apri: &str| Evento { id: 1, tipo, titolo: String::new(), sotto: String::new(), apri: apri.into(), quando: Instant::now(), mini: None }.dove();
        assert_eq!(dove(Tipo::Brano, ""), Dove::Lettore);
        assert_eq!(dove(Tipo::Audio, ""), Dove::Uscite);
        assert_eq!(dove(Tipo::Allarme, ""), Dove::Programmi);
        assert_eq!(dove(Tipo::UsaCam, "C:#a.exe"), Dove::Finestra(Chi::Usa { chiave: "C:#a.exe".into(), webcam: true }));
        for t in [Tipo::Disco, Tipo::Scaricato, Tipo::Schermata, Tipo::T3Finito, Tipo::T3Errore, Tipo::T3Aspetta] {
            assert_eq!(dove(t, "x"), Dove::Apri("x".into()), "{t:?}");
        }
        // Qui non c'è niente da aprire: niente pannello a caso
        for t in [Tipo::Maiusc, Tipo::MaiuscVia, Tipo::DiscoVia, Tipo::Controller, Tipo::ControllerVia] {
            assert_eq!(dove(t, ""), Dove::Niente, "{t:?}");
        }
    }

    #[test]
    fn nomi_leggibili_dal_registro() {
        assert_eq!(nome_da_chiave("C:#Users#X#AppData#Local#Discord#app-1.0.9259#Discord.exe"), "Discord");
        assert_eq!(nome_da_chiave("Microsoft.WindowsCamera_8wekyb3d8bbwe"), "Camera");
    }

    #[test]
    fn annuncia_solo_i_file_presi_da_internet() {
        let d = std::env::temp_dir().join(format!("notch-prova-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("vecchio.txt"), "x").unwrap();
        let mut s = Scaricati::nuovo(d.clone());
        std::fs::write(d.join("copiato.txt"), "x").unwrap();
        std::fs::write(d.join("gioco.zip.crdownload"), "x").unwrap();
        s.mtime = None;
        assert!(s.controlla().is_empty());
        std::fs::rename(d.join("gioco.zip.crdownload"), d.join("gioco.zip")).unwrap();
        std::fs::write(d.join("gioco.zip:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        s.mtime = None;
        let v: Vec<String> = s.controlla().into_iter().map(|x| x.0).collect();
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(v, ["gioco.zip"]);
        assert!(s.controlla().is_empty());
    }

    #[test]
    fn segue_i_download_che_crescono() {
        let d = std::env::temp_dir().join(format!("notch-cresce-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Uno abbandonato mesi fa: non cresce e non si vede mai
        std::fs::write(d.join("vecchio.iso.crdownload"), [0; 50]).unwrap();
        let mut s = Scaricati::nuovo(d.clone());
        assert!(s.noti.is_empty(), "quelli a metà non sono file finiti");
        let f = d.join("gioco.zip.crdownload");
        std::fs::write(&f, []).unwrap();
        s.mtime = None;
        s.controlla();
        let t0 = Instant::now();
        let mut a = |sec: u64, mb: usize| {
            std::fs::write(&f, vec![0; mb << 20]).unwrap();
            s.in_corso(t0 + Duration::from_secs(sec))
        };
        assert!(a(1, 2).is_empty(), "appena partito");
        assert!(a(2, 4).is_empty() || a(3, 6).len() == 1);
        let v = a(4, 8);
        assert_eq!((v.len(), v[0].nome.as_str(), v[0].byte), (1, "gioco.zip", 8 << 20));
        assert!((1.5e6..2.8e6).contains(&v[0].al_secondo), "{}", v[0].al_secondo);
        // In pausa: resta ancora un attimo, poi se ne va
        assert_eq!(a(8, 8).len(), 1);
        assert!(a(13, 8).is_empty());
        assert_eq!(a(14, 9).len(), 1, "ripreso");
        std::fs::remove_file(&f).unwrap();
        assert!(s.in_corso(t0 + Duration::from_secs(15)).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn il_nome_che_avra_alla_fine() {
        let altri = HashSet::from(["foto.zip".to_string()]);
        let n = |s| nome_finale(s, &altri);
        assert_eq!(n("gioco.zip.crdownload"), "gioco.zip");
        assert_eq!(n("Non confermato 812233.crdownload"), "");
        assert_eq!(n("Unconfirmed 81223.crdownload"), "");
        assert_eq!(n("foto.k3Jx9QaZ.zip.part"), "foto.zip");
        assert_eq!(n("ubuntu.24.04.iso.part"), "ubuntu.24.04.iso");
        assert_eq!(n("Vacanze 2026.zip.crdownload"), "Vacanze 2026.zip");
    }
}
