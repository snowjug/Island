//! Riepilogo di fine partita e allarme per le temperature.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, MB_ICONEXCLAMATION};

use crate::eventi::{annuncia, largo, sottochiavi, testo_registro, Tipo};
use crate::lingua::{gradi, tf, tr};
use crate::state::SharedData;

/// Quello a schermo intero è un gioco, non un video o un browser. Finché non si sa, si fa conto di sì.
pub static E_UN_GIOCO: AtomicBool = AtomicBool::new(true);

/// Sotto questa durata è stato solo un avvio.
const MINIMO: Duration = Duration::from_secs(180);

pub fn percorso_processo(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 600];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

pub fn in_primo_piano() -> Option<(u32, String)> {
    let mut pid = 0;
    unsafe {
        let w = GetForegroundWindow();
        if w.0.is_null() {
            return None;
        }
        GetWindowThreadProcessId(w, Some(&mut pid));
    }
    Some((pid, percorso_processo(pid)?))
}

/// I giochi che Windows ha riconosciuto (lo stesso elenco della Game Bar).
fn riconosciuti() -> Vec<String> {
    const BASE: &str = "System\\GameConfigStore\\Children";
    sottochiavi(BASE).iter().filter_map(|k| testo_registro(&format!("{BASE}\\{k}"), "MatchedExeFullPath")).map(|p| p.to_lowercase()).collect()
}

fn e_un_gioco(percorso: &str, noti: &[String]) -> bool {
    let p = percorso.to_lowercase();
    if p.contains("\\wallpaper_engine\\") {
        return false;
    }
    noti.contains(&p) || p.contains("\\steamapps\\common\\")
}

fn dalla_scheda(p: &str, voce: &str) -> Option<String> {
    unsafe {
        let f = largo(p);
        let n = GetFileVersionInfoSizeW(PCWSTR(f.as_ptr()), None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(PCWSTR(f.as_ptr()), 0, n, b.as_mut_ptr() as *mut _).ok()?;
        let (mut q, mut l) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as *const _, w!("\\VarFileInfo\\Translation"), &mut q, &mut l).as_bool() || l < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(q as *const u16, 2);
        let s = largo(format!("\\StringFileInfo\\{:04x}{:04x}\\{voce}", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as *const _, PCWSTR(s.as_ptr()), &mut q, &mut l).as_bool() || l < 2 {
            return None;
        }
        let v = std::slice::from_raw_parts(q as *const u16, l as usize);
        let v = String::from_utf16_lossy(v).trim_matches(['\0', ' ']).to_string();
        (!v.is_empty()).then_some(v)
    }
}

/// Il nome del gioco: la cartella di Steam, poi la scheda del file, poi il file stesso.
fn nome(p: &str) -> String {
    let parti: Vec<&str> = p.split('\\').collect();
    if let Some(i) = parti.iter().position(|x| x.eq_ignore_ascii_case("common")) {
        if i > 0 && parti[i - 1].eq_ignore_ascii_case("steamapps") && i + 2 < parti.len() {
            return parti[i + 1].to_string();
        }
    }
    let buono = |s: &String| s.chars().count() <= 40 && !["unreal", "bootstrap", "unity", "microsoft"].iter().any(|x| s.to_lowercase().contains(x));
    dalla_scheda(p, "ProductName").filter(buono).unwrap_or_else(|| {
        let s = Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let s = s.split("-Win64").next().unwrap_or(&s).trim_end_matches("Client");
        let mut c = s.chars();
        c.next().map(|a| a.to_uppercase().chain(c).collect()).unwrap_or_else(|| tr("Partita").into())
    })
}

struct Partita {
    pid: u32,
    percorso: String,
    inizio: Instant,
    gpu: i32,
    cpu: i32,
}

fn riepilogo(durata: Duration, gpu: i32, cpu: i32) -> String {
    let mut v = vec![crate::t3::durata(durata.as_secs() as i64)];
    for (nome, t) in [("GPU", gpu), ("CPU", cpu)] {
        if t > 0 {
            v.push(format!("{nome} max {}°", gradi(t)));
        }
    }
    v.join(" · ")
}

/// Scatta dopo tre letture di fila sopra la soglia; poi aspetta che si raffreddi e che passi un po'.
#[derive(Default)]
struct Allarme {
    conta: u8,
    scattato: Option<Instant>,
    freddo: bool,
}

impl Allarme {
    fn passo(&mut self, t: i32, soglia: i32, ora: Instant) -> bool {
        if soglia <= 0 || t <= 0 {
            self.conta = 0;
            return false;
        }
        if t < soglia - 6 {
            self.freddo = true;
        }
        self.conta = if t >= soglia { (self.conta + 1).min(3) } else { 0 };
        let pronto = self.scattato.is_none_or(|q| self.freddo && ora.duration_since(q) >= Duration::from_secs(300));
        if self.conta < 3 || !pronto {
            return false;
        }
        (self.scattato, self.freddo) = (Some(ora), false);
        true
    }
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        let mut noti;
        let mut ultimo = String::new();
        let mut si = true;
        let mut partita: Option<Partita> = None;
        let mut allarmi = [Allarme::default(), Allarme::default()];
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            let Ok((cfg, gpu, cpu)) = data.lock().map(|g| {
                (g.config.clone(), if g.gpu.available { g.gpu.temp_c } else { 0 }, g.cpu_temp.unwrap_or(0))
            }) else { return };
            let intero = crate::is_foreground_fullscreen(HWND::default());

            for (i, (nome, t, soglia)) in [("GPU", gpu, cfg.allarme_gpu), ("CPU", cpu, cfg.allarme_cpu)].into_iter().enumerate() {
                if allarmi[i].passo(t, soglia, Instant::now()) {
                    annuncia(&data, Tipo::Allarme, tf("{} a {}", &[&nome, &format!("{}°", gradi(t))]), tf("Oltre la soglia di {}", &[&format!("{}°", gradi(soglia))]), "");
                    // Dentro un gioco il notch è nascosto: almeno si sente
                    if intero {
                        unsafe {
                            let _ = MessageBeep(MB_ICONEXCLAMATION);
                        }
                    }
                }
            }

            let davanti = if intero { in_primo_piano() } else { None };
            if intero {
                match &davanti {
                    Some((_, p)) if *p != ultimo => {
                        noti = riconosciuti();
                        ultimo = p.clone();
                        si = e_un_gioco(p, &noti);
                    }
                    // Non si lascia guardare: lo fanno quasi solo i giochi protetti
                    None => (ultimo, si) = (String::new(), true),
                    _ => {}
                }
                E_UN_GIOCO.store(si, Ordering::Relaxed);
            }

            if let Some(p) = &mut partita {
                p.gpu = p.gpu.max(gpu);
                p.cpu = p.cpu.max(cpu);
                if percorso_processo(p.pid).as_deref() != Some(&p.percorso) {
                    let d = p.inizio.elapsed();
                    if d >= MINIMO && cfg.partite {
                        annuncia(&data, Tipo::Partita, nome(&p.percorso), riepilogo(d, p.gpu, p.cpu), "");
                    }
                    partita = None;
                }
            } else if let Some((pid, percorso)) = davanti.filter(|_| si && cfg.partite) {
                partita = Some(Partita { pid, percorso, inizio: Instant::now(), gpu, cpu });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconosce_i_giochi_e_non_lo_sfondo() {
        let noti = ["d:\\codù\\call of duty\\_retail_\\cod.exe".to_string()];
        assert!(e_un_gioco("D:\\codù\\Call of Duty\\_retail_\\cod.exe", &noti));
        assert!(e_un_gioco("D:\\SteamLibrary\\steamapps\\common\\ELDEN RING\\Game\\eldenring.exe", &[]));
        assert!(!e_un_gioco("C:\\Program Files (x86)\\Steam\\steamapps\\common\\wallpaper_engine\\wallpaper64.exe", &[]));
        assert!(!e_un_gioco("C:\\Program Files\\VLC\\vlc.exe", &noti));
    }

    #[test]
    fn la_soglia_si_puo_spegnere() {
    }

    #[test]
    fn nomi_dei_giochi() {
        assert_eq!(nome("D:\\SteamLibrary\\steamapps\\common\\ELDEN RING\\Game\\eldenring.exe"), "ELDEN RING");
        assert_eq!(nome("Z:\\x\\FortniteClient-Win64-Shipping.exe"), "Fortnite");
    }

    #[test]
    fn il_riepilogo_salta_le_temperature_mancanti() {
        assert_eq!(riepilogo(Duration::from_secs(5040), 71, 82), "1 h 24 min · GPU max 71° · CPU max 82°");
        assert_eq!(riepilogo(Duration::from_secs(600), 0, 0), "10 min");
    }

    #[test]
    fn l_allarme_suona_una_volta_sola() {
        let t0 = Instant::now();
        let mut a = Allarme::default();
        let dopo = |s: u64| t0 + Duration::from_secs(s);
        assert!(!a.passo(90, 85, dopo(0)) && !a.passo(80, 85, dopo(1)) && !a.passo(90, 85, dopo(2)) && !a.passo(90, 85, dopo(3)));
        assert!(a.passo(91, 85, dopo(4)));
        assert!((5..900).all(|s| !a.passo(92, 85, dopo(s))), "resta caldo: non deve insistere");
        a.passo(60, 85, dopo(901));
        assert!(!a.passo(90, 85, dopo(902)) && !a.passo(90, 85, dopo(903)) && a.passo(90, 85, dopo(904)));
        assert!((0..9).all(|s| !Allarme::default().passo(99, 0, dopo(s))), "spento");
    }
}
