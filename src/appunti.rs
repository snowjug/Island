//! Gli ultimi testi e immagini copiati. Restano solo in memoria: chiuso il notch, spariscono.
//! Quello che un gestore di password segna come riservato non viene nemmeno letto.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};

use windows::Win32::Storage::Compression::*;

use crate::lingua::tr;
use crate::state::SharedData;

const CF_DIB: u32 = 8;
const CF_TESTO: u32 = 13;
const CF_FILE: u32 = 15;
const MASSIMO: usize = 24;
const TESTO_MASSIMO: usize = 512 * 1024;
/// Le immagini pesano: oltre questo totale escono le più vecchie.
const PESO_IMMAGINI: usize = 96 * 1024 * 1024;

/// BGRA, già piccola.
#[derive(Debug)]
pub struct Miniatura {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

#[derive(Clone, Debug)]
pub enum Cosa {
    Testo(Arc<str>),
    /// Compressa: uno screenshot intero sono decine di MB
    Immagine { dib: Arc<Vec<u8>>, mini: Arc<Miniatura>, w: u32, h: u32 },
}

#[derive(Clone, Debug)]
pub struct Ritaglio {
    pub id: u64,
    pub anteprima: Arc<str>,
    pub cosa: Cosa,
    pub quando: Instant,
}

impl Ritaglio {
    fn peso(&self) -> usize {
        if let Cosa::Immagine { dib, .. } = &self.cosa { dib.len() } else { 0 }
    }

    fn uguale(&self, c: &Cosa) -> bool {
        match (&self.cosa, c) {
            (Cosa::Testo(a), Cosa::Testo(b)) => a == b,
            (Cosa::Immagine { dib: a, .. }, Cosa::Immagine { dib: b, .. }) => a == b,
            _ => false,
        }
    }
}

enum Ordine {
    Leggi,
    Rimetti(u64),
    Copia(Arc<str>),
}

static FILA: OnceLock<Mutex<mpsc::Sender<Ordine>>> = OnceLock::new();
static PROSSIMO: AtomicU64 = AtomicU64::new(1);

fn manda(o: Ordine) {
    if let Some(t) = FILA.get().and_then(|f| f.lock().ok()) {
        let _ = t.send(o);
    }
}

/// Dalla finestra: qualcuno ha copiato qualcosa.
pub fn cambiati() {
    manda(Ordine::Leggi);
}

/// Rimette negli appunti una cosa copiata prima.
pub fn rimetti(id: u64) {
    manda(Ordine::Rimetti(id));
}

/// Mette negli appunti un testo nostro.
pub fn copia(t: String) {
    manda(Ordine::Copia(t.into()));
}

pub fn togli(data: &SharedData, id: u64) {
    if let Ok(mut g) = data.lock() {
        g.appunti.retain(|a| a.id != id);
    }
}

pub fn svuota(data: &SharedData) {
    if let Ok(mut g) = data.lock() {
        g.appunti.clear();
    }
}

pub fn avvia(hwnd: HWND, data: SharedData) {
    let (tx, rx) = mpsc::channel();
    let _ = FILA.set(Mutex::new(tx));
    unsafe {
        let _ = AddClipboardFormatListener(hwnd);
    }
    let h = hwnd.0 as isize;
    std::thread::spawn(move || {
        for o in rx {
            match o {
                Ordine::Leggi => {
                    // Chi copia scrive un formato alla volta
                    std::thread::sleep(Duration::from_millis(60));
                    let accesi = data.lock().map(|g| g.config.appunti).unwrap_or(false);
                    let immagine = unsafe { IsClipboardFormatAvailable(CF_DIB).is_ok() };
                    if !accesi && !immagine {
                        continue;
                    }
                    let letta = leggi();
                    if immagine {
                        let mini = match &letta {
                            Some(Cosa::Immagine { mini, .. }) => Some((PROSSIMO.fetch_add(1, Ordering::Relaxed), mini.clone())),
                            _ => None,
                        };
                        let d = data.clone();
                        std::thread::spawn(move || schermata(&d, mini));
                    }
                    if let Some(c) = letta.filter(|_| accesi) {
                        if let Ok(mut g) = data.lock() {
                            aggiungi(&mut g.appunti, c);
                        }
                        crate::sveglia();
                    }
                }
                Ordine::Rimetti(id) => {
                    let c = data.lock().ok().and_then(|g| g.appunti.iter().find(|a| a.id == id).map(|a| a.cosa.clone()));
                    if let Some(c) = c {
                        scrivi(HWND(h as *mut _), &c);
                    }
                }
                Ordine::Copia(t) => {
                    scrivi(HWND(h as *mut _), &Cosa::Testo(t));
                }
            }
        }
    });
}

fn cartella_schermate() -> Option<PathBuf> {
    crate::eventi::cartella(&windows::Win32::UI::Shell::FOLDERID_Screenshots)
}

/// Dove lo Strumento di cattura tiene le copie provvisorie.
fn cartella_provvisoria() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Packages\Microsoft.ScreenSketch_8wekyb3d8bbwe\TempState\Snips"))
}

fn appena_nata(dir: Option<PathBuf>) -> Option<PathBuf> {
    std::fs::read_dir(dir?).ok()?.flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .max()
        .filter(|(t, _)| t.elapsed().map_or(true, |e| e < Duration::from_secs(5)))
        .map(|(_, p)| p)
}

/// Un'immagine negli appunti e un file appena nato: è uno screenshot. Windows lo direbbe con una notifica,
/// che però si perde quando le notifiche sono spente.
fn schermata(data: &SharedData, mini: Option<(u64, Arc<Miniatura>)>) {
    static ULTIMA: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut trovata = None;
    for i in 0..20 {
        if let Some(p) = appena_nata(cartella_schermate()) {
            trovata = Some((p, true));
            break;
        }
        // La copia provvisoria arriva per prima: un attimo per vedere se viene anche salvata
        if let Some(p) = appena_nata(cartella_provvisoria()) {
            trovata = Some((p, false));
            if i >= 7 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some((p, salvata)) = trovata else { return };
    if let Ok(mut u) = ULTIMA.lock() {
        if u.as_ref() == Some(&p) {
            return;
        }
        *u = Some(p.clone());
    }
    let sotto = if salvata { tr("Salvato in Immagini · clic per vederlo") } else { tr("Negli appunti · clic per salvarlo") };
    crate::eventi::annuncia_con(data, crate::eventi::Tipo::Schermata, tr("Screenshot fatto"), sotto, p.to_string_lossy(), mini);
}

/// Se è una copia provvisoria la mette in Immagini, accanto alle altre. Dice dove sta il file da mostrare.
pub fn salva_schermata(p: &str) -> Option<PathBuf> {
    let p = Path::new(p);
    if p.parent() != cartella_provvisoria().as_deref() {
        return None;
    }
    let dir = cartella_schermate()?;
    std::fs::create_dir_all(&dir).ok()?;
    let b = dir.join(p.file_name()?);
    if !b.exists() {
        std::fs::copy(p, &b).ok()?;
    }
    Some(b)
}

fn aggiungi(v: &mut Vec<Ritaglio>, cosa: Cosa) {
    if let Some(i) = v.iter().position(|a| a.uguale(&cosa)) {
        // Ricopiata: torna in cima
        let mut a = v.remove(i);
        a.quando = Instant::now();
        v.insert(0, a);
        return;
    }
    let anteprima = match &cosa {
        Cosa::Testo(t) => anteprima(t),
        Cosa::Immagine { w, h, .. } => format!("{w} × {h}"),
    };
    v.insert(0, Ritaglio { id: PROSSIMO.fetch_add(1, Ordering::Relaxed), anteprima: anteprima.into(), cosa, quando: Instant::now() });
    v.truncate(MASSIMO);
    let mut peso = 0;
    v.retain(|a| {
        peso += a.peso();
        a.peso() == 0 || peso <= PESO_IMMAGINI
    });
}

/// Le prime righe, senza rientri e spazi doppi.
pub fn anteprima(t: &str) -> String {
    let mut s = String::new();
    for r in t.lines().map(str::trim).filter(|r| !r.is_empty()).take(7) {
        if !s.is_empty() {
            s.push('\n');
        }
        s.extend(r.chars().take(150));
        if s.chars().count() > 260 {
            break;
        }
    }
    s
}

fn apri(h: HWND) -> bool {
    // Un altro programma può tenerli occupati per un attimo
    (0..10).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(25));
        }
        unsafe { OpenClipboard(h).is_ok() }
    })
}

fn formato(n: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(n) }
}

unsafe fn byte(f: u32, massimo: usize) -> Option<Vec<u8>> {
    let h = HGLOBAL(GetClipboardData(f).ok()?.0);
    let n = GlobalSize(h);
    if n == 0 || n > massimo {
        return None;
    }
    let p = GlobalLock(h) as *const u8;
    if p.is_null() {
        return None;
    }
    let v = std::slice::from_raw_parts(p, n).to_vec();
    let _ = GlobalUnlock(h);
    Some(v)
}

unsafe fn riservato() -> bool {
    let c_e = |n| IsClipboardFormatAvailable(formato(n)).is_ok();
    if c_e(w!("ExcludeClipboardContentFromMonitorProcessing")) || c_e(w!("Clipboard Viewer Ignore")) {
        return true;
    }
    let f = formato(w!("CanIncludeInClipboardHistory"));
    IsClipboardFormatAvailable(f).is_ok() && byte(f, 64).is_none_or(|b| b.iter().take(4).all(|x| *x == 0))
}

fn leggi() -> Option<Cosa> {
    if !apri(HWND::default()) {
        return None;
    }
    let c = unsafe {
        if riservato() || IsClipboardFormatAvailable(CF_FILE).is_ok() {
            None
        } else if IsClipboardFormatAvailable(CF_TESTO).is_ok() {
            byte(CF_TESTO, TESTO_MASSIMO * 2).map(|b| {
                let v: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
                String::from_utf16_lossy(&v)
            }).filter(|t| !t.trim().is_empty()).map(|t| Cosa::Testo(t.into()))
        } else {
            byte(CF_DIB, PESO_IMMAGINI).map(|d| Cosa::Immagine { dib: Arc::new(d), mini: Arc::new(Miniatura { w: 0, h: 0, px: Vec::new() }), w: 0, h: 0 })
        }
    };
    unsafe {
        let _ = CloseClipboard();
    }
    // La miniatura si fa dopo aver liberato gli appunti
    match c? {
        Cosa::Immagine { dib, .. } => {
            let (mini, w, h) = miniatura(&dib)?;
            Some(Cosa::Immagine { dib: Arc::new(comprimi(&dib)?), mini: Arc::new(mini), w, h })
        }
        t => Some(t),
    }
}

/// Con la compressione di Windows: pochi millisecondi, e stesso ingresso stessa uscita, così i doppioni si riconoscono.
fn comprimi(d: &[u8]) -> Option<Vec<u8>> {
    let mut h = COMPRESSOR_HANDLE::default();
    unsafe {
        CreateCompressor(COMPRESS_ALGORITHM_XPRESS_HUFF, None, &mut h).ok()?;
        // Nel caso peggiore cresce di poco
        let mut v = vec![0u8; d.len() + d.len() / 64 + 4096];
        let mut n = 0;
        let r = Compress(h, Some(d.as_ptr() as *const _), d.len(), Some(v.as_mut_ptr() as *mut _), v.len(), &mut n);
        let _ = CloseCompressor(h);
        r.ok()?;
        v.truncate(n);
        v.shrink_to_fit();
        Some(v)
    }
}

fn espandi(c: &[u8]) -> Option<Vec<u8>> {
    let mut h = DECOMPRESSOR_HANDLE::default();
    unsafe {
        CreateDecompressor(COMPRESS_ALGORITHM_XPRESS_HUFF, None, &mut h).ok()?;
        let mut n = 0;
        // La prima chiamata dice solo quanto spazio serve
        let _ = Decompress(h, Some(c.as_ptr() as *const _), c.len(), None, 0, Some(&mut n));
        let mut v = vec![0u8; n];
        let r = Decompress(h, Some(c.as_ptr() as *const _), c.len(), Some(v.as_mut_ptr() as *mut _), n, Some(&mut n));
        let _ = CloseDecompressor(h);
        r.ok()?;
        (n > 0).then_some(v)
    }
}

/// Rimpicciolisce un DIB a 24 o 32 bit facendo la media dei punti.
fn miniatura(d: &[u8]) -> Option<(Miniatura, u32, u32)> {
    let u32_a = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let testa = u32_a(0)? as usize;
    let (w, h) = (u32_a(4)? as i32, u32_a(8)? as i32);
    let bit = u16::from_le_bytes(d.get(14..16)?.try_into().ok()?) as usize;
    let compressione = u32_a(16)?;
    let colori = u32_a(32)? as usize;
    if testa < 40 || w <= 0 || h == 0 || h == i32::MIN || w > 32768 || h.abs() > 32768 || !(bit == 24 || bit == 32) || !(compressione == 0 || compressione == 3) {
        return None;
    }
    let inizio = testa + if compressione == 3 && testa == 40 { 12 } else { 0 } + colori.min(256) * 4;
    let (lw, lh) = (w as usize, h.unsigned_abs() as usize);
    let riga = (lw * bit).div_ceil(32) * 4;
    let p = d.get(inizio..)?;
    if p.len() < riga * lh {
        return None;
    }
    let k = (260.0 / lw as f32).min(260.0 / lh as f32).min(1.0);
    let (mw, mh) = (((lw as f32 * k) as usize).max(1), ((lh as f32 * k) as usize).max(1));
    let mut px = Vec::with_capacity(mw * mh * 4);
    for y in 0..mh {
        let (y0, y1) = (y * lh / mh, ((y + 1) * lh / mh).max(y * lh / mh + 1));
        for x in 0..mw {
            let (x0, x1) = (x * lw / mw, ((x + 1) * lw / mw).max(x * lw / mw + 1));
            let (mut s, mut n) = ([0u32; 3], 0u32);
            for yy in (y0..y1).step_by(((y1 - y0) / 4).max(1)) {
                let r = if h > 0 { lh - 1 - yy } else { yy } * riga;
                for xx in (x0..x1).step_by(((x1 - x0) / 4).max(1)) {
                    let i = r + xx * bit / 8;
                    (0..3).for_each(|c| s[c] += p[i + c] as u32);
                    n += 1;
                }
            }
            px.extend([(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 255]);
        }
    }
    Some((Miniatura { w: mw as u32, h: mh as u32, px }, lw as u32, lh as u32))
}

fn scrivi(h: HWND, c: &Cosa) -> bool {
    let (f, dati): (u32, Vec<u8>) = match c {
        Cosa::Testo(t) => (CF_TESTO, t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()),
        Cosa::Immagine { dib, .. } => match espandi(dib) {
            Some(d) => (CF_DIB, d),
            None => return false,
        },
    };
    if !apri(h) {
        return false;
    }
    unsafe {
        let r = (|| {
            EmptyClipboard().ok()?;
            let m = GlobalAlloc(GMEM_MOVEABLE, dati.len()).ok()?;
            let p = GlobalLock(m) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(m);
                return None;
            }
            std::ptr::copy_nonoverlapping(dati.as_ptr(), p, dati.len());
            let _ = GlobalUnlock(m);
            // Da qui la memoria è di Windows
            if SetClipboardData(f, HANDLE(m.0)).is_err() {
                let _ = GlobalFree(m);
                return None;
            }
            Some(())
        })();
        let _ = CloseClipboard();
        r.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doppioni_in_cima_e_limite() {
        let mut v = Vec::new();
        for t in ["uno", "due", "uno"] {
            aggiungi(&mut v, Cosa::Testo(t.into()));
        }
        assert_eq!(v.iter().map(|a| &*a.anteprima).collect::<Vec<_>>(), ["uno", "due"]);
        (0..60).for_each(|i| aggiungi(&mut v, Cosa::Testo(i.to_string().into())));
        assert_eq!(v.len(), MASSIMO);
    }

    #[test]
    fn le_immagini_si_comprimono_e_tornano_uguali() {
        let d = dib(1920, 1080, 32);
        let t = Instant::now();
        let c = comprimi(&d).unwrap();
        println!("{} -> {} in {:?}", d.len(), c.len(), t.elapsed());
        assert!(c.len() < d.len() / 5);
        assert_eq!(espandi(&c).unwrap(), d);
        assert_eq!(comprimi(&d).unwrap(), c);
        // Rumore puro: non si comprime, ma non deve rompersi
        let mut x = 1u32;
        let r: Vec<u8> = (0..3_000_000).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        assert_eq!(espandi(&comprimi(&r).unwrap()).unwrap(), r);
        assert!(espandi(&d[..100]).is_none());
    }

    #[test]
    fn anteprima_pulita() {
        assert_eq!(anteprima("\n\n   ciao  \r\n\t\r\n  mondo"), "ciao\nmondo");
        assert!(anteprima(&"è".repeat(9000)).chars().count() <= 150);
    }

    fn dib(w: i32, h: i32, bit: u16) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(40u32.to_le_bytes());
        d.extend(w.to_le_bytes());
        d.extend(h.to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(bit.to_le_bytes());
        d.extend([0u8; 24]);
        let riga = (w as usize * bit as usize).div_ceil(32) * 4;
        // La prima riga in memoria è blu, le altre rosse
        for y in 0..h.unsigned_abs() {
            let mut r = vec![0u8; riga];
            for x in 0..w as usize {
                r[x * bit as usize / 8 + if y == 0 { 0 } else { 2 }] = 255;
            }
            d.extend(r);
        }
        d
    }

    #[test]
    fn miniature_dritte_e_sicure() {
        for bit in [24, 32] {
            let (m, w, h) = miniatura(&dib(3, 2, bit)).unwrap();
            assert_eq!((m.w, m.h, w, h), (3, 2, 3, 2));
            assert_eq!(m.px[..4], [0, 0, 255, 255], "dal basso: la riga blu è l'ultima");
            assert_eq!(miniatura(&dib(3, -2, bit)).unwrap().0.px[..4], [255, 0, 0, 255]);
        }
        let (m, ..) = miniatura(&dib(1000, 500, 32)).unwrap();
        assert_eq!((m.w, m.h), (260, 130));
        let mut rotto = dib(100, 100, 32);
        rotto.truncate(900);
        assert!(miniatura(&rotto).is_none() && miniatura(&[1, 2, 3]).is_none());
    }
}
