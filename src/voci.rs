//! Cosa sta in primo piano nella pillola, accanto all'ora: lo sceglie chi la usa, nell'ordine che vuole.
use std::cell::RefCell;

use serde::{Deserialize, Serialize};

use crate::agenti::{Agente, Quota};
use crate::caratteri::Caratteri;
use crate::lingua::{gradi, tr};
use crate::pannelli::{gradi_cpu, gradi_gpu, meteo};
use crate::state::{AppConfig, AppData};
use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Voce {
    Gpu,
    Cpu,
    CaricoGpu,
    CaricoCpu,
    Ram,
    Vram,
    Watt,
    Rete,
    Meteo,
    Data,
    Agente,
    Batteria,
}
use Voce::*;

pub const TUTTE: [Voce; 12] = [Gpu, Cpu, CaricoGpu, CaricoCpu, Ram, Vram, Watt, Rete, Meteo, Data, Agente, Batteria];
/// Oltre diventa una barra, non più una pillola.
pub const MASSIME: usize = 4;

pub fn di_partenza() -> Vec<Voce> {
    vec![Gpu, Cpu, Meteo]
}

impl Voce {
    pub fn nome(self) -> &'static str {
        match self {
            Gpu => tr("Temperatura GPU"),
            Cpu => tr("Temperatura CPU"),
            CaricoGpu => tr("Uso GPU"),
            CaricoCpu => tr("Uso CPU"),
            Ram => "RAM",
            Vram => "VRAM",
            Watt => tr("Watt della GPU"),
            Rete => tr("Rete"),
            Meteo => tr("Meteo"),
            Data => tr("Data"),
            Agente => tr("Agente IA"),
            Batteria => tr("Batteria"),
        }
    }

    pub fn icona(self) -> &'static str {
        match self {
            Gpu => "thermometer-hot",
            Cpu => "thermometer-simple",
            CaricoGpu => "graphics-card",
            CaricoCpu => "cpu",
            Ram => "memory",
            Vram => "stack",
            Watt => "lightning",
            Rete => "arrows-down-up",
            Meteo => "cloud-sun",
            Data => "calendar-blank",
            Agente => "robot",
            Batteria => "battery-high",
        }
    }

    /// Su questo PC ha senso proporla?
    pub fn possibile(self, d: &AppData) -> bool {
        match self {
            Gpu | CaricoGpu | Vram | Watt => d.gpu.available,
            Agente => !d.agenti.is_empty(),
            Batteria => d.batteria.is_some(),
            _ => true,
        }
    }

    /// Adesso c'è qualcosa da scrivere?
    fn pronta(self, d: &AppData) -> bool {
        self.possibile(d) && (self != Meteo || d.weather.available) && (self != Data || !d.date_short.is_empty())
    }
}

/// Quello che si mette e si toglie con un clic; l'ultima arrivata va in coda.
pub fn cambia(v: &mut Vec<Voce>, x: Voce) {
    match v.iter().position(|y| *y == x) {
        Some(i) => {
            v.remove(i);
        }
        None if v.len() < MASSIME => v.push(x),
        None => {}
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Cosa {
    Icona(&'static str),
    Testo(String),
    /// Fuori la quota della sessione, dentro quella della settimana
    Anello(Quota, Option<Quota>),
}

/// Un'icona o una scritta, con lo spazio che la separa da quella prima.
#[derive(Clone, PartialEq, Debug)]
pub struct Pezzo {
    pub cosa: Cosa,
    pub corpo: f32,
    pub tinta: [u8; 3],
    pub alfa: f32,
    pub prima: f32,
}

const PESO: i32 = 650;
const BIANCO: [u8; 3] = [255, 255, 255];
const CORPO: f32 = 14.5;

impl Pezzo {
    fn sigla(s: &str) -> Self {
        Self { cosa: Cosa::Testo(s.into()), corpo: CORPO * 0.70, tinta: BIANCO, alfa: 0.62, prima: 0.0 }
    }
    fn icona(n: &'static str, tinta: [u8; 3]) -> Self {
        Self { cosa: Cosa::Icona(n), corpo: CORPO, tinta, alfa: 1.0, prima: 0.0 }
    }
    fn numero(s: impl Into<String>, tinta: [u8; 3]) -> Self {
        Self { cosa: Cosa::Testo(s.into()), corpo: CORPO, tinta, alfa: 0.97, prima: 4.0 }
    }

    pub fn larghezza(&self, car: &Caratteri) -> f32 {
        match &self.cosa {
            Cosa::Icona(_) => self.corpo * 1.12,
            Cosa::Testo(t) => car.larghezza(t, self.corpo, PESO),
            Cosa::Anello(..) => self.corpo,
        }
    }
}

/// Mette quell'agente nella pillola e ce lo tiene; se era già fermo lì, si torna a quelli in uso. Se è già piena prende il posto dell'ultima voce.
pub fn tieni_agente(c: &mut AppConfig, chiave: String) {
    let gia = c.agente == chiave && c.in_vista.contains(&Agente);
    c.agente = if gia { String::new() } else { chiave };
    if !c.in_vista.contains(&Agente) {
        c.in_vista.truncate(MASSIME - 1);
        c.in_vista.push(Agente);
    }
}

/// Quello scelto da chi la usa, se c'è ancora.
pub fn agente_scelto<'a>(v: &'a [Agente], scelto: &str) -> Option<&'a Agente> {
    v.iter().find(|a| a.chiave() == scelto).or_else(|| v.iter().find(|a| a.nome == scelto))
}

/// Oltre non ci starebbero.
pub const AGENTI: usize = 3;

/// Gli agenti da mostrare: quello scelto, se no tutti quelli in uso adesso in T3 Code, se no il più consumato.
pub fn agenti(d: &AppData) -> Vec<&Agente> {
    if let Some(a) = agente_scelto(&d.agenti, &d.config.agente) {
        return vec![a];
    }
    let recenti: Vec<_> = d.usati.iter().filter(|u| u.recente()).collect();
    let mut v: Vec<&Agente> = d.agenti.iter().filter(|a| recenti.iter().any(|u| a.paga(u))).collect();
    v.truncate(AGENTI);
    if v.is_empty() {
        let sessione = |a: &Agente| a.limiti.first().map_or(0.0, |l| l.adesso());
        v.extend(d.agenti.iter().max_by(|a, b| sessione(a).total_cmp(&sessione(b))));
    }
    v
}

/// L'arco sfuma dal verde al corallo man mano che la quota si consuma: a pezzetti, ognuno col colore del suo punto.
/// `cresce` va da 0 a 1 mentre l'arco si disegna.
pub fn sfumato(q: Quota, cresce: f32, mut pezzo: impl FnMut(f32, f32, [u8; 3])) {
    let lungo = (q.arco * cresce).clamp(0.0, 1.0);
    if lungo < 0.004 {
        return;
    }
    let n = (lungo * 25.0).ceil().max(4.0) as i32;
    for i in 0..n {
        let (da, a) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
        let tinta = q.tinte.0 + (q.tinte.1 - q.tinte.0) * (da + a) * 0.5;
        pezzo(da * lungo, a * lungo, colore_quota((tinta * 100.0) as i32));
    }
}

/// I due cerchi di un anello largo `w`: (raggio, spessore) di fuori e di dentro.
pub fn cerchi(w: f32) -> [(f32, f32); 2] {
    [(w * 0.445, w * 0.105), (w * 0.27, w * 0.105)]
}

fn carico(p: i32) -> [u8; 3] {
    if p >= 90 { ARANCIO } else { BIANCO }
}

/// Un anello solo: fuori la sessione, dentro la settimana. Il numero è della sessione. In compagnia si presenta.
fn pezzi_agente(a: &Agente, rimasta: bool, nome: bool) -> Vec<Pezzo> {
    let Some(conta) = a.che_conta() else { return Vec::new() };
    let p = conta.adesso().round() as i32;
    let mut v = Vec::new();
    if nome {
        v.push(Pezzo::sigla(a.corto()));
    }
    v.push(Pezzo { cosa: Cosa::Anello(conta.quota(rimasta), a.limiti.get(1).map(|l| l.quota(rimasta))), corpo: 23.0, tinta: BIANCO, alfa: 1.0, prima: 5.0 });
    v.push(Pezzo { prima: 5.0, ..Pezzo::numero(conta.quota(rimasta).numero(), if p >= 80 { colore_quota(p) } else { BIANCO }) });
    v
}

fn pezzi(v: Voce, d: &AppData) -> Vec<Pezzo> {
    let percento = |sigla: &str, p: i32| vec![Pezzo::sigla(sigla), Pezzo::numero(format!("{p}%"), carico(p))];
    match v {
        Gpu => {
            let (t, c) = gradi_gpu(d);
            vec![Pezzo::sigla("GPU"), Pezzo::numero(t, c)]
        }
        Cpu => {
            let (t, c) = gradi_cpu(d);
            vec![Pezzo::sigla("CPU"), Pezzo::numero(t, c)]
        }
        CaricoGpu => percento("GPU", d.gpu.util_pct),
        CaricoCpu => percento("CPU", d.cpu_pct),
        Ram => percento("RAM", d.ram_pct),
        Vram => percento("VRAM", (d.gpu.vram_used_gb / d.gpu.vram_total_gb.max(0.1) * 100.0).round() as i32),
        Watt => vec![Pezzo::numero(d.gpu.power_w.to_string(), BIANCO), Pezzo { prima: 2.0, ..Pezzo::sigla("W") }],
        Rete => {
            let freccia = |n, prima| Pezzo { prima, corpo: CORPO * 0.70, alfa: 0.62, ..Pezzo::icona(n, BIANCO) };
            let n = |v: f32| Pezzo { prima: 1.5, ..Pezzo::numero(format!("{v:.0}"), BIANCO) };
            vec![freccia("arrow-down!", 0.0), n(d.net_down_mbps), freccia("arrow-up!", 6.0), n(d.net_up_mbps)]
        }
        Meteo => {
            let (ico, c) = meteo(d.weather.wmo_code, d.weather.is_day);
            vec![Pezzo::icona(ico, c), Pezzo::numero(format!("{}°", gradi(d.weather.temp_c)), BIANCO)]
        }
        Data => vec![Pezzo { corpo: CORPO * 0.9, alfa: 0.80, ..Pezzo::numero(d.date_short.clone(), BIANCO) }],
        Agente => {
            // Uno alla volta, vedi `fila`
            Vec::new()
        }
        Batteria => {
            let Some(b) = d.batteria else { return Vec::new() };
            let c = if b.in_carica { VERDE } else if b.pct <= 20 { ARANCIO } else { BIANCO };
            vec![Pezzo::icona(b.icona(), c), Pezzo::numero(format!("{}%", b.pct), if b.in_carica { BIANCO } else { c })]
        }
    }
}

/// Le voci scelte, pronte da disegnare. Quelle che ora non hanno niente da dire non lasciano buchi.
pub fn fila(d: &AppData) -> Vec<Vec<Pezzo>> {
    let mut v: Vec<Voce> = d.config.in_vista.clone();
    // Senza città il meteo non c'è: al suo posto qualcosa di utile
    if !d.weather.available && !v.contains(&Ram) {
        if let Some(x) = v.iter_mut().find(|x| **x == Meteo) {
            *x = Ram;
        }
    }
    // Senza Afterburner la temperatura diventa il carico: una volta basta
    if d.cpu_temp.is_none() && v.contains(&CaricoCpu) {
        v.retain(|x| *x != Cpu);
    }
    v.retain(|x| x.pronta(d));
    let mut out: Vec<Vec<Pezzo>> = Vec::new();
    for (i, x) in v.iter().enumerate() {
        if *x == Agente {
            let a = agenti(d);
            out.extend(a.iter().map(|x| pezzi_agente(x, d.config.quota_rimasta, a.len() > 1)).filter(|p| !p.is_empty()));
            continue;
        }
        let mut p = pezzi(*x, d);
        // "GPU 52° 34%": la sigla non si ripete
        let coppia = matches!((i.checked_sub(1).map(|k| v[k]), x), (Some(Gpu), CaricoGpu) | (Some(CaricoGpu), Gpu) | (Some(Cpu), CaricoCpu) | (Some(CaricoCpu), Cpu));
        match out.last_mut() {
            Some(u) if coppia => {
                p.remove(0);
                p[0].prima = 7.0;
                u.append(&mut p);
            }
            _ => out.push(p),
        }
    }
    out
}

pub fn larga(car: &Caratteri, p: &[Pezzo], k: f32) -> f32 {
    p.iter().enumerate().map(|(i, x)| if i > 0 { x.prima * k } else { 0.0 } + Pezzo { corpo: x.corpo * k, ..x.clone() }.larghezza(car)).sum()
}

pub const MARGINE: f32 = 17.0;
/// Fra una voce e l'altra.
pub const STACCO: f32 = 11.0;
pub const BARRE: f32 = 24.0;

/// Con la musica e "le mie voci" la pillola resta quella di sempre, con le barrette in coda.
pub fn con_barre(d: &AppData) -> bool {
    d.media.playing && !d.config.musica_davanti
}

thread_local! {
    static CAR: RefCell<Option<Caratteri>> = const { RefCell::new(None) };
    static ULTIMA: RefCell<(String, f32)> = const { RefCell::new((String::new(), 0.0)) };
}

/// Più di così non si allarga: un pelo meno del pannello aperto.
const PIENA: f32 = EXPANDED_W - 40.0;

/// Con tanti agenti insieme le ultime voci lasciano il posto a loro.
fn stringi(car: &Caratteri, f: &mut Vec<Vec<Pezzo>>, resto: f32) -> f32 {
    loop {
        let w = resto + f.iter().map(|p| STACCO + larga(car, p, 1.0)).sum::<f32>() + if f.is_empty() { 0.0 } else { STACCO };
        let altra = f.iter().rposition(|p| !p.iter().any(|x| matches!(x.cosa, Cosa::Anello(..))));
        match altra {
            Some(i) if w > PIENA => {
                f.remove(i);
            }
            _ => return w,
        }
    }
}

/// Le voci che nella pillola ci stanno davvero.
pub fn in_pillola(car: &Caratteri, d: &AppData) -> Vec<Vec<Pezzo>> {
    let mut f = fila(d);
    stringi(car, &mut f, intorno(car, d));
    f
}

/// Margini, ora, puntini e barrette.
fn intorno(car: &Caratteri, d: &AppData) -> f32 {
    let spie = d.in_uso.iter().flatten().count();
    2.0 * MARGINE + car.larghezza(&d.clock_hhmm, 15.0, PESO)
        + spie as f32 * 11.0 + if spie > 0 { 4.0 } else { 0.0 } + if con_barre(d) { BARRE + 6.0 } else { 0.0 }
}

/// Quanto è larga la pillola a riposo. Si rimisura solo quando cambia quello che c'è scritto.
pub fn larga_pillola(d: &AppData) -> f32 {
    let mut f = fila(d);
    let spie = d.in_uso.iter().flatten().count();
    let chiave = format!("{}|{}|{}|{}", d.clock_hhmm, spie, con_barre(d), scritto(&f));
    ULTIMA.with(|u| {
        let mut u = u.borrow_mut();
        if u.0 != chiave {
            let w = CAR.with(|c| {
                let mut c = c.borrow_mut();
                if c.is_none() {
                    *c = Caratteri::new().ok();
                }
                let Some(car) = c.as_ref() else { return COMPACT_IDLE_W };
                stringi(car, &mut f, intorno(car, d))
            });
            *u = (chiave, w);
        }
        u.1.clamp(120.0, PIENA)
    })
}

/// Tutto quello che si legge, per capire se è cambiato.
pub fn scritto(f: &[Vec<Pezzo>]) -> String {
    f.iter().flatten().map(|p| match &p.cosa {
        Cosa::Icona(n) => format!("{n};"),
        Cosa::Testo(t) => format!("{t};"),
        Cosa::Anello(q, s) => format!("({:.2} {:.2});", q.arco, s.map_or(0.0, |s| s.arco)),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dati(v: &[Voce]) -> AppData {
        let mut d = AppData::default();
        d.gpu.available = true;
        (d.gpu.temp_c, d.gpu.util_pct, d.cpu_temp, d.cpu_pct, d.ram_pct) = (52, 34, Some(56), 12, 44);
        d.config.in_vista = v.to_vec();
        d
    }

    #[test]
    fn nell_ordine_scelto_e_senza_ripetere_la_sigla() {
        assert_eq!(scritto(&fila(&dati(&[Ram, Gpu, CaricoGpu]))), "RAM;44%;GPU;52°;34%;");
        assert_eq!(scritto(&fila(&dati(&[CaricoGpu, Ram, Gpu]))), "GPU;34%;RAM;44%;GPU;52°;");
    }

    #[test]
    fn quello_che_manca_non_lascia_buchi() {
        let mut d = dati(&[Gpu, Cpu, Meteo, Batteria]);
        assert_eq!(scritto(&fila(&d)), "GPU;52°;CPU;56°;RAM;44%;", "senza città c'è la RAM, senza batteria niente");
        d.gpu.available = false;
        d.cpu_temp = None;
        assert_eq!(scritto(&fila(&d)), "CPU;12%;RAM;44%;");
        d.config.in_vista = vec![Cpu, CaricoCpu];
        assert_eq!(scritto(&fila(&d)), "CPU;12%;");
    }

    #[test]
    fn se_ne_scelgono_quattro_al_massimo() {
        let mut v = vec![];
        for x in TUTTE {
            cambia(&mut v, x);
        }
        assert_eq!(v, TUTTE[..MASSIME]);
        cambia(&mut v, Cpu);
        cambia(&mut v, Rete);
        assert_eq!(v, [Gpu, CaricoGpu, CaricoCpu, Rete], "la nuova va in coda");
    }

    #[test]
    fn l_arco_arriva_dove_deve() {
        let fine = |q: f32| {
            let mut v = Vec::new();
            sfumato(Quota { arco: q, tinte: (0.0, q) }, 1.0, |da, a, c| v.push((da, a, c)));
            assert!(v.windows(2).all(|p| (p[0].1 - p[1].0).abs() < 1e-5), "senza buchi");
            v.last().map_or(0.0, |p| p.1)
        };
        for q in [0.0, 0.01, 0.44, 0.57, 1.0] {
            assert!((fine(q) - q).abs() < 1e-5, "{q}");
        }
    }

    #[test]
    fn si_sceglie_l_agente() {
        let a = |n: &str, g: &str, p| crate::agenti::Agente { nome: n.into(), gruppo: g.into(), istanza: String::new(), letto: 0, limiti: vec![crate::agenti::Limite { minuti: 300, usato: p, azzera: None }] };
        let mut d = AppData { agenti: vec![a("Claude", "", 80.0), a("Antigravity", "Claude + GPT", 12.0), a("Antigravity", "Gemini", 8.0)], ..Default::default() };
        assert_eq!(agenti(&d)[0].nome, "Claude", "senza scelta il più usato");
        tieni_agente(&mut d.config, "Antigravity · Gemini".into());
        assert_eq!(agenti(&d)[0].gruppo, "Gemini");
        assert_eq!(d.config.in_vista, [Gpu, Cpu, Meteo, Agente]);
        d.config.in_vista = vec![Gpu, Cpu, Meteo, Ram];
        tieni_agente(&mut d.config, "Claude".into());
        assert_eq!(d.config.in_vista, [Gpu, Cpu, Meteo, Agente], "piena: al posto dell'ultima");
        tieni_agente(&mut d.config, "Claude".into());
        assert_eq!(d.config.agente, "", "un altro clic e si torna in automatico");
        d.config.agente = "Sparito".into();
        assert_eq!(agenti(&d)[0].nome, "Claude");
    }

    #[test]
    fn in_automatico_tutti_quelli_in_uso() {
        use crate::agenti::{Limite, Uso};
        let a = |n: &str, g: &str, i: &str, p| crate::agenti::Agente { nome: n.into(), gruppo: g.into(), istanza: i.into(), letto: 0, limiti: vec![Limite { minuti: 300, usato: p, azzera: None }] };
        let uso = |i: &str, m: &str, fine| Uso { istanza: i.into(), modello: m.into(), fine };
        let mut d = AppData { agenti: vec![a("Claude", "", "claudeAgent", 80.0), a("Antigravity", "Claude + GPT", "antigravity", 12.0), a("Antigravity", "Gemini", "antigravity", 8.0)], ..Default::default() };
        d.config.in_vista = vec![Agente];
        d.usati = vec![uso("antigravity", "gemini-4-neon", None), uso("claudeAgent", "claude-opus-5-6", None)];
        let nomi = |d: &AppData| agenti(d).iter().map(|a| a.chiave()).collect::<Vec<_>>();
        assert_eq!(nomi(&d), ["Claude", "Antigravity · Gemini"], "la quota è quella del modello");
        assert_eq!(fila(&d).len(), 2);
        assert_eq!(fila(&d)[1][0].cosa, Cosa::Testo("Gemini".into()));
        // Finito da poco resta, da un pezzo no
        let ora = crate::t3::adesso();
        d.usati = vec![uso("antigravity", "claude-opus-5-5", Some(ora - 60)), uso("claudeAgent", "claude-opus-5-6", Some(ora - 4000))];
        assert_eq!(nomi(&d), ["Antigravity · Claude + GPT"]);
        assert!(matches!(fila(&d)[0][0].cosa, Cosa::Anello(..)), "da solo non serve il nome");
        // Uno scelto a mano vince
        d.config.agente = "Claude".into();
        assert_eq!(nomi(&d), ["Claude"]);
    }

    #[test]
    fn la_pillola_si_allarga_con_quello_che_mostra() {
        let l = |v: &[Voce]| larga_pillola(&dati(v));
        assert!(l(&[]) < l(&[Gpu]) && l(&[Gpu]) < l(&[Gpu, Cpu]));
        assert!(l(&[Gpu, Cpu, Ram, Rete]) < 470.0);
    }
}
