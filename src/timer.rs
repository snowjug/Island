use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;

use crate::lingua::tr;
use crate::state::{SharedData, TimerState};

/// Un giorno: scrivendo un orario si può arrivare fino a domani.
const MASSIMO: u32 = 86_400;

#[derive(Clone, Debug)]
pub enum TimerCommand {
    StartPause,
    Reset,
    SetPreset(u32),
    AddMinute,
    /// Parte subito, con quello che si è scritto
    Avvia(u32, String),
}

pub fn apply_timer_command(state: &mut TimerState, cmd: TimerCommand) -> Option<&'static str> {
    match cmd {
        TimerCommand::StartPause => {
            if state.running {
                state.running = false;
                Some(tr("Timer in pausa"))
            } else {
                if state.remaining_secs == 0 {
                    state.remaining_secs = state.total_secs.max(60);
                }
                state.running = true;
                Some(tr("Timer avviato"))
            }
        }
        TimerCommand::Reset => {
            state.running = false;
            state.remaining_secs = state.total_secs;
            Some(tr("Timer azzerato"))
        }
        TimerCommand::SetPreset(secs) => {
            let clamped = secs.clamp(60, MASSIMO);
            state.running = false;
            state.total_secs = clamped;
            state.remaining_secs = clamped;
            state.etichetta.clear();
            None
        }
        TimerCommand::Avvia(secs, etichetta) => {
            let s = secs.clamp(1, MASSIMO);
            (state.running, state.total_secs, state.remaining_secs, state.etichetta) = (true, s, s, etichetta);
            Some(tr("Timer avviato"))
        }
        TimerCommand::AddMinute => {
            state.remaining_secs = state.remaining_secs.saturating_add(60).min(MASSIMO);
            if state.remaining_secs > state.total_secs {
                state.total_secs = state.remaining_secs;
            }
            Some(tr("+1 min aggiunto"))
        }
    }
}

/// "25:00", e oltre l'ora "1:25:00".
pub fn orologio(s: u32) -> String {
    if s < 3600 { format!("{:02}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// Quello che si è scritto: fra quanto suona e a cosa serve.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Scritto {
    pub secs: u32,
    pub etichetta: String,
}

/// Quanti secondi vale un'unità di tempo.
fn unita(s: &str) -> Option<f32> {
    match s {
        "h" | "ora" | "ore" | "hour" | "hours" | "hr" | "hrs" => Some(3600.0),
        "m" | "min" | "mins" | "minuto" | "minuti" | "minute" | "minutes" => Some(60.0),
        "s" | "sec" | "secs" | "secondo" | "secondi" | "second" | "seconds" => Some(1.0),
        _ => None,
    }
}

/// "18:30", "18.30", "6pm" → secondi dalla mezzanotte.
fn orario(ora: &str, dopo: Option<&str>, detto: bool) -> Option<(u32, bool)> {
    let (n, attaccato) = match ora.strip_suffix("am").map(|n| (n, "am")).or(ora.strip_suffix("pm").map(|n| (n, "pm"))) {
        Some((n, s)) => (n, Some(s)),
        None => (ora, None),
    };
    let meta = attaccato.or(dopo.filter(|d| matches!(*d, "am" | "pm")));
    let (h, m) = match n.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        Some(_) => return None,
        None if meta.is_some() || detto => (n.parse().ok()?, 0),
        None => return None,
    };
    let h = match meta {
        Some(_) if !(1..=12).contains(&h) => return None,
        Some("pm") => h % 12 + 12,
        Some(_) => h % 12,
        None => h,
    };
    (h < 24 && m < 60).then_some((h * 3600 + m * 60, attaccato.is_none() && meta.is_some()))
}

/// Una durata che comincia qui: "20", "20 min", "1h30", "1 ora 15 min". Dice anche quante parole ha preso.
fn durata(p: &[String]) -> Option<(f32, usize)> {
    // Numeri e lettere si staccano: "1h30m" sono quattro pezzi, tutti della prima parola
    let mut pezzi: Vec<(String, usize)> = Vec::new();
    for (i, w) in p.iter().enumerate().take(6) {
        let mut numero = None;
        for c in w.chars() {
            let n = c.is_ascii_digit() || c == '.' || c == ',';
            if numero == Some(n) {
                pezzi.last_mut()?.0.push(if c == ',' { '.' } else { c });
            } else {
                pezzi.push((c.to_string(), i));
                numero = Some(n);
            }
        }
    }
    // I pezzi della parola dopo si guardano solo se quella finita va bene per intero
    let intera = |j: usize| pezzi.get(j + 1).is_none_or(|x| x.1 != pezzi[j].1);
    let (mut tot, mut j, mut preso, mut ultima) = (0.0, 0, 0, None::<f32>);
    while let Some(n) = pezzi.get(j).and_then(|x| x.0.parse::<f32>().ok()) {
        let u = pezzi.get(j + 1).and_then(|x| unita(&x.0));
        match (u, ultima) {
            (Some(u), _) if ultima.is_none_or(|v| u < v) => {
                (tot, ultima, j) = (tot + n * u, Some(u), j + 2);
                if intera(j - 1) {
                    preso = pezzi[j - 1].1 + 1;
                }
            }
            // "1h30": senza dirlo sono minuti. Ma in "1 ora 3 torte" il 3 è delle torte
            (None, Some(3600.0)) if intera(j) && j > 0 && pezzi[j - 1].1 == pezzi[j].1 => {
                return Some((tot + n * 60.0, pezzi[j].1 + 1));
            }
            (None, None) if intera(j) => return Some((n * 60.0, 1)),
            _ => break,
        }
    }
    // Una parola a metà non vale: "3d" non è una durata
    (preso > 0 && (j >= pezzi.len() || pezzi[j].1 >= preso)).then_some((tot, preso))
}

/// Legge "20 pizza", "1h30 forno", "pizza 20", "18:30 riunione", "alle 18". `adesso`: secondi dalla mezzanotte.
pub fn leggi(testo: &str, adesso: u32) -> Option<Scritto> {
    let parole: Vec<&str> = testo.split_whitespace().collect();
    let basse: Vec<String> = parole.iter().map(|p| p.to_lowercase()).collect();
    for i in (0..parole.len()).filter(|i| basse[*i].starts_with(|c: char| c.is_ascii_digit())) {
        let prima = i.checked_sub(1).map(|j| basse[j].as_str());
        let detto = matches!(prima, Some("alle" | "at" | "ore" | "@"));
        let cosa = match orario(&basse[i], basse.get(i + 1).map(|s| s.as_str()), detto) {
            Some((quando, meta)) => {
                // Già passata: è quella di domani
                let fra = (quando + 86_400 - adesso % 86_400) % 86_400;
                Some((if fra == 0 { 86_400 } else { fra }, 1 + meta as usize))
            }
            None => durata(&basse[i..]).map(|(s, n)| (s.round() as u32, n)),
        };
        let Some((secs, n)) = cosa.filter(|(s, _)| (1..=MASSIMO).contains(s)) else { continue };
        let via = i - (detto || matches!(prima, Some("tra" | "fra" | "in" | "per" | "for"))) as usize;
        let etichetta: String = parole[..via].iter().chain(&parole[i + n..]).copied().collect::<Vec<_>>().join(" ").chars().take(40).collect();
        return Some(Scritto { secs, etichetta });
    }
    None
}

pub fn tick_timer(state: &mut TimerState) -> bool {
    if !state.running {
        return false;
    }
    if state.remaining_secs > 1 {
        state.remaining_secs -= 1;
        false
    } else {
        state.remaining_secs = 0;
        state.running = false;
        state.finished_seq = state.finished_seq.wrapping_add(1);
        true
    }
}

/// Fa passare i secondi trascorsi da `da`, e tiene il resto per il giro dopo: arrotondando ogni volta il conto
/// resterebbe indietro di qualche minuto all'ora. Dopo una sospensione recupera. Vero = appena finito.
fn avanza(state: &mut TimerState, da: &mut Instant, ora: Instant) -> bool {
    if !state.running {
        *da = ora;
        return false;
    }
    while ora.duration_since(*da) >= Duration::from_secs(1) {
        *da += Duration::from_secs(1);
        if tick_timer(state) {
            return true;
        }
    }
    false
}

pub fn spawn_timer_worker(data: SharedData, rx: Receiver<TimerCommand>) {
    thread::spawn(move || {
        let mut last_tick = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(cmd) => {
                    let mut toast: Option<String> = None;
                    if let Ok(mut guard) = data.lock() {
                        if !guard.timer.running || matches!(cmd, TimerCommand::Avvia(..)) {
                            last_tick = Instant::now();
                        }
                        if let TimerCommand::SetPreset(s) = &cmd {
                            toast = Some(format!("Timer {} min", s / 60));
                        }
                        if let Some(msg) = apply_timer_command(&mut guard.timer, cmd) {
                            toast = Some(msg.to_string());
                        }
                        if let Some(msg) = toast {
                            guard.action_toast = msg;
                            guard.toast_seq = guard.toast_seq.wrapping_add(1);
                        }
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }

            let mut just_finished = false;
            if let Ok(mut guard) = data.lock() {
                if avanza(&mut guard.timer, &mut last_tick, Instant::now()) {
                    just_finished = true;
                    guard.action_toast = tr("Timer completato!").to_string();
                    guard.toast_seq = guard.toast_seq.wrapping_add(1);
                }
            }
            if just_finished {
                unsafe {
                    let _ = MessageBeep(MB_OK);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_preset_start_tick_finish() {
        let mut t = TimerState::default();
        assert_eq!(t.total_secs, 1500);
        apply_timer_command(&mut t, TimerCommand::SetPreset(60));
        assert_eq!(t.remaining_secs, 60);
        assert!(!t.running);

        apply_timer_command(&mut t, TimerCommand::StartPause);
        assert!(t.running);
        assert!(!tick_timer(&mut t));
        assert_eq!(t.remaining_secs, 59);

        t.remaining_secs = 1;
        assert!(tick_timer(&mut t));
        assert_eq!(t.remaining_secs, 0);
        assert!(!t.running);
        assert_eq!(t.finished_seq, 1);

        // Starting again from 0 reloads total_secs
        apply_timer_command(&mut t, TimerCommand::StartPause);
        assert!(t.running);
        assert_eq!(t.remaining_secs, 60);
    }

    #[test]
    fn il_conto_non_resta_indietro() {
        let mut t = TimerState::default();
        apply_timer_command(&mut t, TimerCommand::SetPreset(1500));
        apply_timer_command(&mut t, TimerCommand::StartPause);
        let inizio = Instant::now();
        let mut da = inizio;
        // Si guarda ogni 215 ms: dopo dieci minuti ne sono passati dieci
        for i in 1..=2790u32 {
            avanza(&mut t, &mut da, inizio + Duration::from_millis(215) * i);
        }
        assert_eq!(t.remaining_secs, 1500 - 599);
        // Il PC ha dormito più del tempo rimasto: finisce una volta sola
        assert!(avanza(&mut t, &mut da, inizio + Duration::from_secs(9000)));
        assert!(!avanza(&mut t, &mut da, inizio + Duration::from_secs(9002)));
        assert_eq!((t.remaining_secs, t.finished_seq), (0, 1));
    }

    #[test]
    fn legge_quello_che_si_scrive() {
        let ore18 = 18 * 3600;
        let l = |s: &str| leggi(s, ore18).map(|x| (x.secs, x.etichetta));
        let ok = |s: &str, secs: u32, e: &str| assert_eq!(l(s), Some((secs, e.to_string())), "{s}");
        ok("20 pizza", 1200, "pizza");
        ok("15", 900, "");
        ok("  5 Uova sode ", 300, "Uova sode");
        ok("pizza 20", 1200, "pizza");
        ok("20m", 1200, "");
        ok("20 min pizza", 1200, "pizza");
        ok("90s", 90, "");
        ok("90 sec plank", 90, "plank");
        ok("1h", 3600, "");
        ok("1h30 forno", 5400, "forno");
        ok("1h30m forno", 5400, "forno");
        ok("1 ora 15 min arrosto", 4500, "arrosto");
        ok("1,5 ore", 5400, "");
        ok("1 ora 3 torte", 3600, "3 torte");
        ok("20 3 torte", 1200, "3 torte");
        ok("tra 10 minuti telefono", 600, "telefono");
        ok("in 10 call Anna", 600, "call Anna");
        // Orari: quelli già passati sono di domani
        ok("18:30 riunione", 1800, "riunione");
        ok("18.30 riunione", 1800, "riunione");
        ok("alle 19 cena", 3600, "cena");
        ok("call at 6:45pm", 2700, "call");
        ok("7 pm dinner", 3600, "dinner");
        ok("8am sveglia", 14 * 3600, "sveglia");
        ok("18:00", 86_400, "");
        ok("17:00", 23 * 3600, "");
        for no in ["", "pizza", "0", "0 pizza", "25:00", "30h", "3d", "18:7", "13pm", "ciao 3d", "-", "1.2.3"] {
            assert_eq!(l(no), None, "{no}");
        }
        assert_eq!(l(&format!("5 {}", "a".repeat(90))).unwrap().1.len(), 40);
        assert_eq!([0, 65, 3599, 3600, 5405].map(orologio), ["00:00", "01:05", "59:59", "1:00:00", "1:30:05"]);
    }

    #[test]
    fn parte_con_il_suo_nome() {
        let mut t = TimerState::default();
        apply_timer_command(&mut t, TimerCommand::Avvia(1200, "pizza".into()));
        assert!(t.running && t.remaining_secs == 1200 && t.total_secs == 1200 && t.etichetta == "pizza");
        // Il nome resta anche a tempo scaduto, per dirlo nell'avviso; scegliendo un'altra durata se ne va
        t.remaining_secs = 1;
        assert!(tick_timer(&mut t) && t.etichetta == "pizza");
        apply_timer_command(&mut t, TimerCommand::SetPreset(300));
        assert_eq!(t.etichetta, "");
    }

    #[test]
    fn timer_add_minute_extends_total() {
        let mut t = TimerState::default();
        apply_timer_command(&mut t, TimerCommand::SetPreset(300));
        apply_timer_command(&mut t, TimerCommand::AddMinute);
        assert_eq!(t.remaining_secs, 360);
        assert_eq!(t.total_secs, 360);
    }
}
