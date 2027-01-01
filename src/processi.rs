//! I programmi che consumano di più. Lavora solo mentre qualcuno guarda.
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, TRUE, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GW_OWNER, WM_CLOSE,
};

use crate::state::SharedData;

pub const RIGHE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Fase {
    #[default]
    Niente,
    /// Gli è stato chiesto di chiudersi
    Chiede,
    /// Non si è chiuso da solo: il prossimo clic lo termina
    Forza,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Processo {
    pub nome: Arc<str>,
    pub pid: u32,
    /// Percentuale di tutto il processore
    pub cpu: f32,
    pub mb: f32,
    pub protetto: bool,
    /// Ha una finestra da portare davanti
    pub finestra: bool,
    pub fase: Fase,
}

static GUARDA: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
pub static PER_RAM: AtomicBool = AtomicBool::new(false);
/// Per ogni nome: i processi visti all'ultimo giro.
static GRUPPI: Mutex<Option<HashMap<Arc<str>, Vec<u32>>>> = Mutex::new(None);
static CHIUSURE: Mutex<Vec<(Arc<str>, Instant, bool)>> = Mutex::new(Vec::new());

/// Chiudere questi significa bloccare Windows (o il notch).
const PROTETTI: &[&str] = &[
    "system", "registry", "smss", "csrss", "wininit", "winlogon", "services", "lsass", "lsaiso", "svchost", "dwm", "explorer",
    "fontdrvhost", "sihost", "memory compression", "secure system", "msmpeng", "audiodg",
    "system interrupts", "startmenuexperiencehost", "shellexperiencehost", "ctfmon", "taskhostw", "vmmem", "vmmemwsl", "spoolsv",
];

pub fn guarda(si: bool) {
    if let Ok(mut g) = GUARDA.0.lock() {
        if *g != si {
            *g = si;
            GUARDA.1.notify_all();
        }
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(classe: u32, dati: *mut c_void, n: u32, serve: *mut u32) -> i32;
}

struct Grezzo {
    pid: u32,
    nome: String,
    tempo: u64,
    byte: u64,
}

/// Tutti i processi in una lettura sola, senza aprirne nessuno.
fn fotografa() -> Vec<Grezzo> {
    let mut b: Vec<u64> = vec![0; 128 * 1024];
    let mut serve = 0u32;
    loop {
        // 5 = SystemProcessInformation
        let r = unsafe { NtQuerySystemInformation(5, b.as_mut_ptr() as *mut c_void, (b.len() * 8) as u32, &mut serve) };
        if r == 0 {
            break;
        }
        if r != 0xC000_0004u32 as i32 || b.len() > 8 * 1024 * 1024 {
            return Vec::new();
        }
        b.resize((serve as usize / 8 + 8192).max(b.len() * 2), 0);
    }
    let base = b.as_ptr() as *const u8;
    let fine = b.len() * 8;
    let mut v = Vec::with_capacity(300);
    let mut o = 0usize;
    while o + 104 <= fine {
        unsafe {
            let p = base.add(o);
            let (l, testo) = ((p.add(56) as *const u16).read() as usize / 2, (p.add(64) as *const *const u16).read());
            let nome = if testo.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(testo, l)) };
            v.push(Grezzo {
                pid: (p.add(80) as *const u64).read() as u32,
                nome,
                tempo: (p.add(40) as *const u64).read() + (p.add(48) as *const u64).read(),
                byte: (p.add(8) as *const u64).read(),
            });
            let passo = (p as *const u32).read() as usize;
            if passo == 0 {
                break;
            }
            o += passo;
        }
    }
    v
}

fn senza_exe(n: &str) -> &str {
    let n = n.trim();
    if n.len() > 4 && n.is_char_boundary(n.len() - 4) && n[n.len() - 4..].eq_ignore_ascii_case(".exe") { &n[..n.len() - 4] } else { n }
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        let nuclei = std::thread::available_parallelism().map_or(8, |n| n.get()) as f32;
        let mut prima: HashMap<u32, u64> = HashMap::new();
        let mut media: HashMap<Arc<str>, f32> = HashMap::new();
        let mut quando = Instant::now();
        loop {
            if let Ok(g) = GUARDA.0.lock() {
                if !*g {
                    prima.clear();
                    media.clear();
                    let _g = GUARDA.1.wait_while(g, |s| !*s);
                }
            }
            let foto = fotografa();
            let dt = (quando.elapsed().as_secs_f32() * 1e7).max(1.0);
            quando = Instant::now();
            let primo_giro = prima.is_empty();
            // Le finestre di uno stesso programma contano insieme
            let mut gruppi: HashMap<Arc<str>, (f32, u64, u32, u64, Vec<u32>)> = HashMap::new();
            for p in foto.iter().filter(|p| p.pid > 4 && !p.nome.is_empty()) {
                let usato = prima.get(&p.pid).map_or(0, |t| p.tempo.saturating_sub(*t));
                let g = gruppi.entry(Arc::from(senza_exe(&p.nome))).or_default();
                g.0 += usato as f32 / dt / nuclei * 100.0;
                g.1 += p.byte;
                if p.byte >= g.3 {
                    (g.2, g.3) = (p.pid, p.byte);
                }
                g.4.push(p.pid);
            }
            prima = foto.iter().map(|p| (p.pid, p.tempo)).collect();
            if primo_giro {
                std::thread::sleep(Duration::from_millis(350));
                continue;
            }
            let chiusure = CHIUSURE.lock().map(|mut c| {
                c.retain(|(n, q, _)| gruppi.contains_key(n) && q.elapsed().as_secs() < 25);
                c.clone()
            }).unwrap_or_default();
            let finestre = crate::finestre::con_finestra();
            let mut v: Vec<Processo> = gruppi.iter().map(|(n, g)| {
                let m = media.entry(n.clone()).or_insert(g.0);
                *m += (g.0 - *m) * 0.55;
                Processo {
                    nome: n.clone(),
                    pid: g.2,
                    cpu: *m,
                    mb: g.1 as f32 / 1_048_576.0,
                    protetto: PROTETTI.contains(&n.to_lowercase().as_str()) || g.4.contains(&std::process::id()),
                    finestra: g.4.iter().any(|p| finestre.contains(p)),
                    fase: chiusure.iter().find(|c| c.0 == *n).map_or(Fase::Niente, |c| {
                        if !c.2 || c.1.elapsed().as_secs_f32() > 3.0 { Fase::Forza } else { Fase::Chiede }
                    }),
                }
            }).collect();
            media.retain(|n, _| gruppi.contains_key(n));
            let peso = |p: &Processo| if PER_RAM.load(Ordering::Relaxed) { p.mb } else { p.cpu * 1000.0 + p.mb * 0.001 };
            let primo = v.iter().filter(|p| !p.protetto).max_by(|a, b| a.cpu.total_cmp(&b.cpu)).cloned();
            v.sort_by(|a, b| peso(b).total_cmp(&peso(a)));
            v.truncate(RIGHE);
            if let Ok(mut g) = GRUPPI.lock() {
                *g = Some(gruppi.into_iter().map(|(n, g)| (n, g.4)).collect());
            }
            if let Ok(mut g) = data.lock() {
                g.processi = v;
                g.primo_processo = primo;
            }
            crate::sveglia();
            if let Ok(g) = GUARDA.0.lock() {
                let _ = GUARDA.1.wait_timeout_while(g, Duration::from_millis(1400), |s| *s);
            }
        }
    });
}

/// I processi di una riga dell'elenco.
pub fn di(nome: &str) -> Vec<u32> {
    GRUPPI.lock().ok().and_then(|g| g.as_ref()?.get(nome).cloned()).unwrap_or_default()
}

struct Cerca<'a> {
    pid: &'a [u32],
    trovate: u32,
}

unsafe extern "system" fn chiedi_chiusura(h: HWND, l: LPARAM) -> BOOL {
    let c = &mut *(l.0 as *mut Cerca);
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if c.pid.contains(&pid) && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |o| o.0.is_null()) {
        c.trovate += 1;
        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    TRUE
}

/// Primo clic: chiede di chiudersi, come la X della finestra, così può salvare. Se resta aperto, il secondo lo termina.
pub fn chiudi(nome: &str, fase: Fase) {
    let pid = di(nome);
    // Il notch si riconosce dal numero: un altro programma può chiamarsi come lui
    if PROTETTI.contains(&nome.to_lowercase().as_str()) || pid.contains(&std::process::id()) {
        return;
    }
    match fase {
        Fase::Chiede => {}
        Fase::Niente => {
            let mut c = Cerca { pid: &pid, trovate: 0 };
            unsafe {
                let _ = EnumWindows(Some(chiedi_chiusura), LPARAM(&mut c as *mut _ as isize));
            }
            if let Ok(mut g) = CHIUSURE.lock() {
                g.push((nome.into(), Instant::now(), c.trovate > 0));
            }
        }
        Fase::Forza => {
            for p in pid {
                // Il numero può essere già passato a un altro programma
                let stesso = crate::gioco::percorso_processo(p)
                    .is_some_and(|x| senza_exe(x.rsplit('\\').next().unwrap_or("")).eq_ignore_ascii_case(nome));
                if stesso {
                    unsafe {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p) {
                            let _ = TerminateProcess(h, 1);
                            let _ = CloseHandle(h);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trova_se_stesso() {
        let v = fotografa();
        let io = v.iter().find(|p| p.pid == std::process::id()).expect("manca questo processo");
        assert!(io.nome.to_lowercase().starts_with("island"), "{}", io.nome);
        assert!(io.byte > 100_000 && io.byte < 2_000_000_000, "{}", io.byte);
        assert!(v.len() > 30);
    }

    #[test]
    fn i_processi_di_windows_non_si_chiudono() {
        for n in ["explorer", "DWM", "csrss"] {
            assert!(PROTETTI.contains(&n.to_lowercase().as_str()), "{n}");
        }
        assert_eq!(senza_exe("Discord.EXE"), "Discord");
        assert_eq!(senza_exe("è"), "è");
    }

    #[test]
    fn chiude_davvero_solo_al_secondo_clic() {
        let mut f = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        *GRUPPI.lock().unwrap() = Some([(Arc::from("ping"), vec![f.id()])].into());
        chiudi("ping", Fase::Niente);
        assert!(f.try_wait().unwrap().is_none());
        chiudi("ping", Fase::Forza);
        std::thread::sleep(Duration::from_millis(400));
        let finito = f.try_wait().unwrap().is_some();
        let _ = f.kill();
        assert!(finito);
        // Il notch non chiude se stesso: se lo facesse, la prova finirebbe qui
        *GRUPPI.lock().unwrap() = Some([(Arc::from("island"), vec![std::process::id()])].into());
        chiudi("island", Fase::Forza);
    }
}
