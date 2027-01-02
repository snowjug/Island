//! Ripiano dei file: si trascinano sul notch, restano lì e si riprendono da un'altra parte.
//! Il ripiano ricorda solo dove sono i file, senza spostarli. Fanno eccezione quelli che non esistono ancora sul
//! disco o che stanno per sparire (immagini prese da un browser, allegati, archivi aperti): di questi tiene una copia.
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use windows::core::{implement, w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{
    CoCreateInstance, IDataObject, IStream, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
    TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, CF_HDROP, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, DragQueryFileW, IDropTargetHelper, ILFree, SHCreateShellItemArrayFromIDLists,
    SHDoDragDrop, SHParseDisplayName, FILEGROUPDESCRIPTORW, HDROP,
};

use crate::state::SharedData;

/// Più di così diventa un magazzino.
pub const MASSIMO: usize = 30;
/// Limite per i file senza un posto sul disco, che vanno copiati.
const PESO_MASSIMO: usize = 256 * 1024 * 1024;

static PROSSIMO: AtomicU64 = AtomicU64::new(1);
/// Mentre si trascina fuori, il ripiano non deve riprendersi i suoi stessi file.
static USCITA: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub id: u64,
    pub percorso: String,
    pub nome: String,
}

impl Voce {
    fn nuova(percorso: String) -> Self {
        let nome = Path::new(&percorso).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| percorso.clone());
        Self { id: PROSSIMO.fetch_add(1, Ordering::Relaxed), percorso, nome }
    }

    /// Cose che eseguono codice: con un clic si mostrano nella cartella, non si avviano per sbaglio.
    pub fn eseguibile(&self) -> bool {
        let e = Path::new(&self.percorso).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "jar", "cpl", "msc", "pif", "appx", "msix", "appinstaller", "scf", "chm"]
            .contains(&e.as_str())
    }
}

// ── Elenco ───────────────────────────────────────────────────────────────────

fn base() -> Option<PathBuf> {
    crate::pacchetto::dati()
}

fn deposito() -> Option<PathBuf> {
    Some(base()?.join("Ripiano"))
}

fn salva(voci: &[Voce]) {
    let Some(f) = base().map(|b| b.join("ripiano.json")) else { return };
    let v: Vec<&str> = voci.iter().map(|v| v.percorso.as_str()).collect();
    if let Ok(j) = serde_json::to_string_pretty(&v) {
        let t = f.with_extension("json.tmp");
        if std::fs::write(&t, j).is_ok() {
            let _ = std::fs::rename(&t, &f);
        }
    }
}

/// Sparito davvero, e non solo su un'unità scollegata.
fn sparito(p: &str) -> bool {
    let p = Path::new(p);
    !p.exists() && p.ancestors().last().is_some_and(|r| r.exists())
}

pub fn carica() -> Vec<Voce> {
    let (v, si_legge) = base().map_or((Vec::new(), false), |b| leggi_elenco(&b.join("ripiano.json")));
    let voci: Vec<Voce> = v.into_iter().filter(|p| !sparito(p)).take(MASSIMO).map(Voce::nuova).collect();
    // Di un elenco che non si legge non si sa quali copie servono: non se ne butta nessuna
    if let Some(d) = deposito().filter(|_| si_legge) {
        pulisci(&d, &voci, Duration::from_secs(24 * 3600));
    }
    voci
}

/// I percorsi salvati, e se si è riusciti a leggerli. Un elenco rovinato si tiene da parte: il prossimo
/// salvataggio lo coprirebbe.
fn leggi_elenco(f: &Path) -> (Vec<String>, bool) {
    // Un antivirus o un backup possono tenerlo occupato un attimo
    let letto = (0..10).find_map(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        match std::fs::read(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => None,
            r => Some(r.ok()),
        }
    });
    match letto {
        // Non c'è ancora
        Some(None) => (Vec::new(), true),
        Some(Some(b)) => match serde_json::from_slice(&b) {
            Ok(v) => (v, true),
            Err(_) => {
                let _ = std::fs::copy(f, f.with_extension("json.rotto"));
                (Vec::new(), false)
            }
        },
        None => (Vec::new(), false),
    }
}

/// Butta le copie fatte dal ripiano e non più in elenco, passato un giorno: chi le ha ricevute potrebbe
/// starle ancora leggendo.
fn pulisci(dir: &Path, voci: &[Voce], eta: Duration) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = f.path();
        let vecchio = f.metadata().and_then(|m| m.modified()).ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_some_and(|e| e >= eta);
        if vecchio && p.is_dir() && !voci.iter().any(|v| Path::new(&v.percorso).starts_with(&p)) {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

fn modifica(data: &SharedData, f: impl FnOnce(&mut Vec<Voce>)) {
    if let Ok(mut g) = data.lock() {
        let prima = g.ripiano.clone();
        f(&mut g.ripiano);
        if g.ripiano != prima {
            salva(&g.ripiano);
        }
    }
    crate::sveglia();
}

fn unisci(voci: &mut Vec<Voce>, nuovi: Vec<String>) {
    for p in nuovi {
        // Già presente: torna in cima invece di raddoppiare
        voci.retain(|v| !v.percorso.eq_ignore_ascii_case(&p));
        voci.insert(0, Voce::nuova(p));
    }
    voci.truncate(MASSIMO);
}

pub fn togli(data: &SharedData, id: u64) {
    modifica(data, |v| v.retain(|x| x.id != id));
}

pub fn svuota(data: &SharedData) {
    modifica(data, |v| v.clear());
}

/// Toglie dall'elenco i file cancellati o spostati altrove. In un thread: un disco di rete può far aspettare.
pub fn controlla(data: &SharedData) {
    controlla_fra(data, &[0]);
}

fn controlla_fra(data: &SharedData, attese: &'static [u64]) {
    let d = data.clone();
    std::thread::spawn(move || for ms in attese {
        std::thread::sleep(Duration::from_millis(*ms));
        let voci = d.lock().map(|g| g.ripiano.clone()).unwrap_or_default();
        let via: Vec<u64> = voci.iter().filter(|v| sparito(&v.percorso)).map(|v| v.id).collect();
        if !via.is_empty() {
            modifica(&d, |v| v.retain(|x| !via.contains(&x.id)));
        }
    });
}

// ── Entrata ──────────────────────────────────────────────────────────────────

fn formato(cf: u16, indice: i32, tymed: u32) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: indice, tymed }
}

fn cf_descrittore() -> u16 {
    unsafe { RegisterClipboardFormatW(w!("FileGroupDescriptorW")) as u16 }
}

fn cf_contenuto() -> u16 {
    unsafe { RegisterClipboardFormatW(w!("FileContents")) as u16 }
}

fn ha_file(o: &IDataObject) -> bool {
    unsafe {
        o.QueryGetData(&formato(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32)).is_ok()
            || o.QueryGetData(&formato(cf_descrittore(), -1, TYMED_HGLOBAL.0 as u32)).is_ok()
    }
}

fn percorsi(o: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut m) = o.GetData(&formato(CF_HDROP.0, -1, TYMED_HGLOBAL.0 as u32)) else { return Vec::new() };
        let h = HDROP(m.u.hGlobal.0);
        let n = DragQueryFileW(h, u32::MAX, None);
        let mut v = Vec::new();
        for i in 0..n.min(MASSIMO as u32) {
            let l = DragQueryFileW(h, i, None) as usize;
            let mut b = vec![0u16; l + 1];
            DragQueryFileW(h, i, Some(&mut b));
            v.push(String::from_utf16_lossy(&b[..l]));
        }
        ReleaseStgMedium(&mut m);
        v
    }
}

/// Il nome arriva da un altro programma: se ne tiene solo l'ultima parte, senza caratteri vietati.
pub fn nome_sicuro(n: &str) -> String {
    let n = n.rsplit(['\\', '/']).next().unwrap_or("");
    let n: String = n.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).take(120).collect();
    let n = n.trim().trim_end_matches(['.', ' ']).to_string();
    let radice = n.split('.').next().unwrap_or("").to_uppercase();
    let riservato = ["CON", "PRN", "AUX", "NUL"].contains(&radice.as_str())
        || (radice.len() == 4 && (radice.starts_with("COM") || radice.starts_with("LPT")) && radice.ends_with(|c: char| c.is_ascii_digit()));
    match (n.is_empty(), riservato) {
        (true, _) => "file".into(),
        (_, true) => format!("_{n}"),
        _ => n,
    }
}

/// Una sottocartella nuova per ogni arrivo: niente file sovrascritti.
fn posto_nuovo() -> Option<PathBuf> {
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis();
    let d = deposito()?.join(format!("{t}-{}", PROSSIMO.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn leggi_flusso(s: &IStream) -> Option<Vec<u8>> {
    let mut tutto = Vec::new();
    let mut b = vec![0u8; 1 << 18];
    loop {
        let mut letti = 0u32;
        let e = unsafe { s.Read(b.as_mut_ptr() as *mut c_void, b.len() as u32, Some(&mut letti)) };
        if e.is_err() || tutto.len() + letti as usize > PESO_MASSIMO {
            return None;
        }
        if letti == 0 {
            return Some(tutto);
        }
        tutto.extend_from_slice(&b[..letti as usize]);
    }
}

/// File che esistono solo dentro il programma da cui arrivano: immagini del browser, allegati di posta.
fn virtuali(o: &IDataObject) -> Vec<String> {
    let mut nomi: Vec<(String, Option<usize>)> = Vec::new();
    unsafe {
        let Ok(mut m) = o.GetData(&formato(cf_descrittore(), -1, TYMED_HGLOBAL.0 as u32)) else { return Vec::new() };
        let h = m.u.hGlobal;
        let p = GlobalLock(h) as *const FILEGROUPDESCRIPTORW;
        if !p.is_null() {
            let testa = std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd);
            let uno = std::mem::size_of_val(&(*p).fgd[0]);
            let ci_stanno = GlobalSize(h).saturating_sub(testa) / uno;
            let n = (std::ptr::addr_of!((*p).cItems).read_unaligned() as usize).min(ci_stanno).min(MASSIMO);
            for i in 0..n {
                let d = std::ptr::addr_of!((*p).fgd[0]).add(i).read_unaligned();
                let nome = d.cFileName;
                let l = nome.iter().position(|c| *c == 0).unwrap_or(nome.len());
                let (alto, basso, flag) = (d.nFileSizeHigh, d.nFileSizeLow, d.dwFlags);
                // 0x40 = FD_FILESIZE
                let dim = (flag & 0x40 != 0).then_some(((alto as u64) << 32 | basso as u64) as usize);
                nomi.push((nome_sicuro(&String::from_utf16_lossy(&nome[..l])), dim));
            }
            let _ = GlobalUnlock(h);
        }
        ReleaseStgMedium(&mut m);
    }
    let mut fatti = Vec::new();
    for (i, (nome, dim)) in nomi.into_iter().enumerate() {
        let f = formato(cf_contenuto(), i as i32, (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32);
        let dati = unsafe {
            let Ok(mut m) = o.GetData(&f) else { continue };
            let d = contenuto(&m, dim);
            ReleaseStgMedium(&mut m);
            d
        };
        let Some(dati) = dati.filter(|d| !d.is_empty()) else { continue };
        let Some(p) = posto_nuovo().map(|d| d.join(&nome)) else { continue };
        if std::fs::write(&p, dati).is_ok() {
            // Viene da fuori: resta marchiato come scaricato, così Windows avvisa prima di aprirlo
            let mut zona = p.as_os_str().to_owned();
            zona.push(":Zone.Identifier");
            let _ = std::fs::write(zona, "[ZoneTransfer]\r\nZoneId=3\r\n");
            fatti.push(p.to_string_lossy().into_owned());
        }
    }
    fatti
}

unsafe fn contenuto(m: &STGMEDIUM, dim: Option<usize>) -> Option<Vec<u8>> {
    if m.tymed == TYMED_ISTREAM.0 as u32 {
        let s: &ManuallyDrop<Option<IStream>> = &m.u.pstm;
        let s = s.as_ref()?;
        // Alcuni programmi lasciano il cursore in fondo
        let _ = s.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None);
        return leggi_flusso(s);
    }
    if m.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    let h = m.u.hGlobal;
    // La memoria è arrotondata per eccesso: la misura vera sta nel descrittore
    let n = dim.unwrap_or(usize::MAX).min(GlobalSize(h));
    let p = GlobalLock(h) as *const u8;
    if p.is_null() || n > PESO_MASSIMO {
        return None;
    }
    let v = std::slice::from_raw_parts(p, n).to_vec();
    let _ = GlobalUnlock(h);
    Some(v)
}

/// I programmi che estraggono al volo (archivi, posta) cancellano il file appena finito il trascinamento.
fn metti_al_sicuro(p: String) -> String {
    let temp = std::env::temp_dir().to_string_lossy().to_lowercase();
    let f = Path::new(&p);
    if !p.to_lowercase().starts_with(&temp) || !f.is_file() || std::fs::metadata(f).map_or(true, |m| m.len() as usize > PESO_MASSIMO) {
        return p;
    }
    let Some(dest) = posto_nuovo().zip(f.file_name()).map(|(d, n)| d.join(n)) else { return p };
    if std::fs::copy(f, &dest).is_ok() { dest.to_string_lossy().into_owned() } else { p }
}

/// Tutto ciò che si può prendere dall'oggetto trascinato.
pub fn raccogli(o: &IDataObject) -> Vec<String> {
    let v: Vec<String> = percorsi(o).into_iter().map(metti_al_sicuro).collect();
    if v.is_empty() { virtuali(o) } else { v }
}

#[implement(IDropTarget)]
struct Bersaglio {
    hwnd: HWND,
    data: SharedData,
    aiuto: Option<IDropTargetHelper>,
    buono: AtomicBool,
}

/// Il ripiano prende sempre una copia o un riferimento: mai "sposta", che farebbe cancellare l'originale.
fn effetto(ammessi: DROPEFFECT, buono: bool) -> DROPEFFECT {
    match buono {
        true if ammessi.0 & DROPEFFECT_COPY.0 != 0 => DROPEFFECT_COPY,
        true if ammessi.0 & DROPEFFECT_LINK.0 != 0 => DROPEFFECT_LINK,
        _ => DROPEFFECT_NONE,
    }
}

impl IDropTarget_Impl for Bersaglio_Impl {
    fn DragEnter(&self, o: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> windows::core::Result<()> {
        // Col ripiano tolto non si vedrebbe più dove sono finiti
        let buono = !USCITA.load(Ordering::Relaxed) && o.is_some_and(ha_file) && self.data.lock().is_ok_and(|g| g.config.schede.ripiano);
        self.buono.store(buono, Ordering::Relaxed);
        unsafe {
            *eff = effetto(*eff, buono);
            if let Some(a) = &self.aiuto {
                let _ = a.DragEnter(self.hwnd, o, &POINT { x: pt.x, y: pt.y }, *eff);
            }
        }
        if buono {
            crate::trascina(crate::Trascina::Entra, pt.x, pt.y);
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> windows::core::Result<()> {
        let buono = self.buono.load(Ordering::Relaxed);
        unsafe {
            *eff = effetto(*eff, buono);
            if let Some(a) = &self.aiuto {
                let _ = a.DragOver(&POINT { x: pt.x, y: pt.y }, *eff);
            }
        }
        if buono {
            crate::trascina(crate::Trascina::Muove, pt.x, pt.y);
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        if let Some(a) = &self.aiuto {
            let _ = unsafe { a.DragLeave() };
        }
        if self.buono.swap(false, Ordering::Relaxed) {
            crate::trascina(crate::Trascina::Esce, 0, 0);
        }
        Ok(())
    }

    fn Drop(&self, o: Option<&IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, eff: *mut DROPEFFECT) -> windows::core::Result<()> {
        let buono = self.buono.swap(false, Ordering::Relaxed);
        unsafe {
            *eff = effetto(*eff, buono);
            if let Some(a) = &self.aiuto {
                let _ = a.Drop(o, &POINT { x: pt.x, y: pt.y }, *eff);
            }
        }
        if !buono {
            return Ok(());
        }
        let nuovi = o.map(raccogli).unwrap_or_default();
        let presi = !nuovi.is_empty();
        if presi {
            modifica(&self.data, |v| unisci(v, nuovi));
        } else {
            unsafe { *eff = DROPEFFECT_NONE };
        }
        crate::trascina(if presi { crate::Trascina::Lascia } else { crate::Trascina::Esce }, pt.x, pt.y);
        Ok(())
    }
}

pub fn registra(hwnd: HWND, data: SharedData) {
    unsafe {
        if OleInitialize(None).is_err() {
            return;
        }
        let aiuto = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let b: IDropTarget = Bersaglio { hwnd, data, aiuto, buono: AtomicBool::new(false) }.into();
        let _ = RegisterDragDrop(hwnd, &b);
    }
}

// ── Uscita ───────────────────────────────────────────────────────────────────

/// Lo stesso oggetto che userebbe Esplora file, così lo accettano tutti i programmi.
pub fn oggetto(percorsi: &[String]) -> Option<IDataObject> {
    unsafe {
        let mut liste: Vec<*const ITEMIDLIST> = Vec::new();
        for p in percorsi {
            let mut l = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(HSTRING::from(p.as_str()).as_ptr()), None, &mut l, 0, None).is_ok() && !l.is_null() {
                liste.push(l);
            }
        }
        let o = (!liste.is_empty())
            .then(|| SHCreateShellItemArrayFromIDLists(&liste).and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)).ok())
            .flatten();
        for l in liste {
            ILFree(Some(l));
        }
        o
    }
}

/// Trascina fuori e aspetta che si lasci il mouse. Chi viene preso da un altro programma esce dal ripiano.
/// Da chiamare senza lo stato dell'interfaccia in prestito: nel frattempo la finestra continua a lavorare.
pub fn porta_fuori(hwnd: HWND, data: &SharedData, voci: &[Voce]) {
    let p: Vec<String> = voci.iter().map(|v| v.percorso.clone()).collect();
    let Some(o) = oggetto(&p) else {
        controlla(data);
        return;
    };
    USCITA.store(true, Ordering::Relaxed);
    let ammessi = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0);
    let esito = unsafe { SHDoDragDrop(hwnd, &o, None, ammessi) };
    USCITA.store(false, Ordering::Relaxed);
    if esito.is_ok_and(|e| e != DROPEFFECT_NONE) {
        modifica(data, |v| v.retain(|x| !voci.iter().any(|y| y.id == x.id)));
    } else {
        // Esplora file, quando sposta, risponde "niente" e finisce per conto suo: si guarda se il file è sparito
        controlla_fra(data, &[150, 1200, 5000, 20000]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cartella(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("notch-ripiano-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn i_nomi_da_fuori_non_scappano_dalla_cartella() {
        assert_eq!(nome_sicuro("..\\..\\Avvio\\cattivo.exe"), "cattivo.exe");
        assert_eq!(nome_sicuro("../x/foto?.png"), "foto_.png");
        assert_eq!(nome_sicuro("a.txt:Zone.Identifier"), "a.txt_Zone.Identifier");
        for v in ["", "..", "a/..", " . "] {
            assert_eq!(nome_sicuro(v), "file", "{v:?}");
        }
        assert_eq!(nome_sicuro("con.txt"), "_con.txt");
        assert_eq!(nome_sicuro("conto.txt"), "conto.txt");
    }

    #[test]
    fn doppioni_e_limite() {
        let mut v = Vec::new();
        unisci(&mut v, vec!["C:\\a.txt".into(), "C:\\b.txt".into()]);
        unisci(&mut v, vec!["c:\\A.txt".into()]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].nome, "A.txt");
        unisci(&mut v, (0..50).map(|i| format!("C:\\{i}")).collect());
        assert_eq!(v.len(), MASSIMO);
    }

    #[test]
    fn mai_sposta() {
        let tutti = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0);
        assert_eq!(effetto(tutti, true), DROPEFFECT_COPY);
        assert_eq!(effetto(DROPEFFECT_MOVE, true), DROPEFFECT_NONE);
        assert_eq!(effetto(tutti, false), DROPEFFECT_NONE);
    }

    #[test]
    fn giro_completo_con_file_veri() {
        // Esce come da Esplora file e rientra: cartelle diverse, accenti e spazi compresi
        unsafe {
            let _ = OleInitialize(None);
        }
        let (a, b) = (cartella("a"), cartella("b"));
        let (f1, f2) = (a.join("perché no.txt"), b.join("due.txt"));
        std::fs::write(&f1, "uno").unwrap();
        std::fs::write(&f2, "due").unwrap();
        let p: Vec<String> = [&f1, &f2].iter().map(|f| f.to_string_lossy().into_owned()).collect();
        let o = oggetto(&p).expect("oggetto da trascinare");
        assert!(ha_file(&o));
        let mut letti: Vec<String> = percorsi(&o).iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
        letti.sort();
        assert_eq!(letti, ["due", "uno"]);
        assert!(oggetto(&["Z:\\non\\esiste.txt".into()]).is_none());
        assert!(!sparito(&p[0]));
        std::fs::remove_dir_all(&a).unwrap();
        std::fs::remove_dir_all(&b).unwrap();
        assert!(sparito(&p[0]));
        assert!(!sparito("Q:\\chiavetta staccata\\x.txt") || Path::new("Q:\\").exists());
    }

    #[test]
    fn la_pulizia_tocca_solo_le_copie_non_in_elenco() {
        let d = cartella("pulizia");
        for n in ["tieni", "butta"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            std::fs::write(d.join(n).join("x.txt"), "x").unwrap();
        }
        let voci = [Voce::nuova(d.join("tieni").join("x.txt").to_string_lossy().into_owned())];
        pulisci(&d, &voci, Duration::from_secs(3600));
        assert!(d.join("butta").exists(), "troppo recente");
        pulisci(&d, &voci, Duration::ZERO);
        assert!(d.join("tieni").exists() && !d.join("butta").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn un_elenco_che_non_si_legge_non_e_vuoto() {
        let d = cartella("elenco");
        let f = d.join("ripiano.json");
        assert_eq!(leggi_elenco(&f), (Vec::new(), true), "non c'è ancora");
        std::fs::write(&f, r#"["C:\\a.txt"]"#).unwrap();
        assert_eq!(leggi_elenco(&f), (vec!["C:\\a.txt".into()], true));
        std::fs::write(&f, [0u8; 64]).unwrap();
        assert_eq!(leggi_elenco(&f), (Vec::new(), false));
        assert_eq!(std::fs::read(d.join("ripiano.json.rotto")).unwrap(), [0u8; 64]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn eseguibili_riconosciuti() {
        assert!(Voce::nuova("C:\\x\\Setup.EXE".into()).eseguibile());
        assert!(!Voce::nuova("C:\\x\\foto.png".into()).eseguibile());
    }
}
