//! Quanto resta agli agenti IA: sessione, settimana e quando si azzerano. Lo sa già T3 Code, che lo tiene in un
//! file per ogni agente. Senza T3 Code, o se è chiuso da un po', vale l'ultima quota che Claude Code e Codex si sono
//! segnati per conto loro. Qui si leggono soltanto quei file: niente account, niente token, niente rete.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::Value;

use crate::eventi::{annuncia, Tipo};
use crate::lingua::{tf, tr};
use crate::state::SharedData;
use crate::t3::{adesso, durata};

/// Da qui in su si avvisa.
const SOGLIA: f32 = 90.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Limite {
    /// Quanto dura la finestra, in minuti: 300 = cinque ore
    pub minuti: i64,
    pub usato: f32,
    /// Secondi dal 1970
    pub azzera: Option<i64>,
}

/// Un agente al lavoro in T3 Code, o che ha appena finito.
#[derive(Clone, Debug, PartialEq)]
pub struct Uso {
    pub istanza: String,
    pub modello: String,
    /// None = sta lavorando
    pub fine: Option<i64>,
}

impl Uso {
    /// Fra un messaggio e l'altro resta in vista: dieci minuti di pausa non sono aver smesso.
    pub fn recente(&self) -> bool {
        self.fine.is_none_or(|f| adesso() - f < 600)
    }
}

/// Una quota pronta da disegnare, da 0 a 1: quanto è lungo l'arco e fra quali tinte sfuma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quota {
    pub arco: f32,
    pub tinte: (f32, f32),
}

impl Quota {
    pub fn numero(&self) -> String {
        format!("{:.0}%", self.arco * 100.0)
    }
}

/// La parola che accompagna i numeri.
pub fn parola(rimasta: bool) -> &'static str {
    if rimasta { tr("rimasto") } else { tr("usato") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Agente {
    pub nome: String,
    /// Quando lo stesso agente ha quote separate per certi modelli
    pub gruppo: String,
    pub limiti: Vec<Limite>,
    /// Come T3 Code chiama questo agente nelle conversazioni
    pub istanza: String,
    pub letto: i64,
}

impl Agente {
    /// Questa conversazione consuma questa quota? "Claude + GPT" vale per i modelli che si chiamano così.
    pub fn paga(&self, u: &Uso) -> bool {
        let m = u.modello.to_lowercase();
        !self.istanza.is_empty() && self.istanza == u.istanza
            && (self.gruppo.is_empty() || self.gruppo.to_lowercase().split(" + ").any(|p| m.contains(p)))
    }

    /// Per ritrovarlo nelle impostazioni.
    pub fn chiave(&self) -> String {
        if self.gruppo.is_empty() { self.nome.clone() } else { format!("{} · {}", self.nome, self.gruppo) }
    }

    /// Nella pillola, quando ce n'è più d'uno.
    pub fn corto(&self) -> &str {
        if self.gruppo.is_empty() { &self.nome } else { &self.gruppo }
    }

    /// Il limite che conta adesso: la sessione, a meno che la settimana sia finita. In quel caso
    /// quello che resta della sessione non si può usare.
    pub fn che_conta(&self) -> Option<&Limite> {
        self.limiti.iter().find(|l| l.adesso() >= 99.5).or(self.limiti.first())
    }
}

/// Come si chiama chi porta avanti quella conversazione, con lo stesso nome che ha nella pillola.
pub fn nome_di(v: &[Agente], u: &Uso) -> String {
    if let Some(a) = v.iter().find(|a| a.paga(u)).or(v.iter().find(|a| !u.istanza.is_empty() && a.istanza == u.istanza)) {
        // "Claude + GPT" è una quota, non un nome
        let suo = a.paga(u) && !a.gruppo.is_empty() && !a.gruppo.contains('+');
        return if suo { a.gruppo.clone() } else { a.nome.clone() };
    }
    match u.istanza.as_str() {
        "claudeAgent" => "Claude".into(),
        "opencode" => "OpenCode".into(),
        "githubCopilot" => "Copilot".into(),
        i => {
            let mut c = i.chars();
            c.next().map(|a| a.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    }
}

impl Limite {
    /// Dopo l'azzeramento il numero scritto nel file non vale più.
    pub fn adesso(&self) -> f32 {
        if self.azzera.is_some_and(|a| a <= adesso()) { 0.0 } else { self.usato.clamp(0.0, 100.0) }
    }

    pub fn quota(&self, rimasta: bool) -> Quota {
        let u = self.adesso() / 100.0;
        // La tinta dice sempre quanto si è consumato, comunque lo si conti
        if rimasta { Quota { arco: 1.0 - u, tinte: (u * 0.6, u) } } else { Quota { arco: u, tinte: (0.0, u) } }
    }

    pub fn nome(&self) -> String {
        match self.minuti {
            10080 => tr("Settimana").into(),
            m if m >= 40000 => tr("Mese").into(),
            m if m >= 1440 => tf("{} giorni", &[&(m / 1440)]),
            m if m >= 60 => tf("{} ore", &[&(m / 60)]),
            _ => tr("Sessione").into(),
        }
    }

    pub fn quando(&self) -> Option<String> {
        self.azzera.map(|a| a - adesso()).filter(|s| *s > 0).map(manca)
    }
}

/// Oltre un giorno i minuti non servono.
fn manca(s: i64) -> String {
    match s {
        s if s >= 86400 => tf("{} g {} h", &[&(s / 86400), &(s % 86400 / 3600)]),
        s => durata(s.max(60)),
    }
}

/// "2026-12-29T02:10:00.000Z" in secondi dal 1970.
fn istante(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (a, m, g) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&g) {
        return None;
    }
    // Giorni dal 1970 col calendario che comincia a marzo, così i bisestili stanno in fondo
    let (a, m) = if m <= 2 { (a - 1, m + 9) } else { (a, m - 3) };
    let era = a.div_euclid(400);
    let ae = a - era * 400;
    let giorni = era * 146097 + ae * 365 + ae / 4 - ae / 100 + (153 * m + 2) / 5 + g - 1 - 719468;
    Some(giorni * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

fn leggi(v: &Value) -> Vec<Agente> {
    let acceso = v.get("enabled").and_then(Value::as_bool).unwrap_or(true) && v.get("installed").and_then(Value::as_bool).unwrap_or(true);
    let (Some(nome), Some(u)) = (v.get("displayName").and_then(Value::as_str), v.get("usageLimits")) else { return Vec::new() };
    if !acceso {
        return Vec::new();
    }
    let letto = u.get("checkedAt").and_then(Value::as_str).and_then(istante).unwrap_or(0);
    let istanza = v.get("instanceId").or(v.get("driver")).and_then(Value::as_str).unwrap_or("").to_string();
    let mut r: Vec<Agente> = Vec::new();
    for w in u.get("windows").and_then(Value::as_array).into_iter().flatten() {
        let Some(usato) = w.get("usedPercent").and_then(Value::as_f64) else { continue };
        let l = Limite {
            minuti: w.get("windowDurationMins").and_then(Value::as_i64).unwrap_or(0),
            usato: usato as f32,
            azzera: w.get("resetsAt").and_then(Value::as_str).and_then(istante),
        };
        // "Claude and GPT weekly": quello che resta tolta la durata è il gruppo
        let etichetta = w.get("label").and_then(Value::as_str).unwrap_or("");
        let gruppo = etichetta.split_whitespace().filter(|p| !["session", "weekly", "monthly", "daily"].contains(&p.to_lowercase().as_str()))
            .map(|p| if p == "and" { "+" } else { p }).collect::<Vec<_>>().join(" ");
        // Antigravity chiama "Weekly" e basta la quota di Gemini: senza nome sembra quella di tutto
        let di_gemini = w.get("id").and_then(Value::as_str).is_some_and(|i| i.starts_with("gemini"));
        let gruppo = if gruppo.is_empty() && di_gemini && nome != "Gemini" { "Gemini".into() } else { gruppo };
        match r.iter_mut().find(|a| a.gruppo == gruppo) {
            Some(a) => a.limiti.push(l),
            None => r.push(Agente { nome: nome.into(), gruppo, limiti: vec![l], istanza: istanza.clone(), letto }),
        }
    }
    for a in &mut r {
        a.limiti.sort_by_key(|l| l.minuti);
        a.limiti.truncate(2);
    }
    r
}

fn cartella() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".t3").join("caches")).filter(|d| d.is_dir())
}

fn tutti(d: &Path) -> Vec<Agente> {
    let mut file: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json") && f.metadata().is_ok_and(|m| m.is_file() && m.len() < 4 << 20))
        .map(|f| f.path()).collect();
    file.sort();
    let mut v: Vec<Agente> = file.iter().filter_map(|p| serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()).flat_map(|v: Value| leggi(&v)).collect();
    ordina(&mut v);
    v
}

// ── Senza T3 Code ────────────────────────────────────────────────────────────

/// Per quanto una lettura di T3 Code basta e avanza: la rifà ogni cinque minuti.
const FRESCA: i64 = 600;
/// Una quota letta così tanto tempo fa non è di un agente che si usa.
const SCADUTA: i64 = 7 * 86400;
/// Quanto si legge dal fondo di un diario di Codex: possono pesare decine di MB.
const CODA: u64 = 512 << 10;

/// Dove un agente tiene le sue cose, se c'è.
fn casa(variabile: &str, di_solito: &str) -> Option<PathBuf> {
    match std::env::var_os(variabile).filter(|v| !v.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(di_solito)),
    }
}

fn file_claude() -> Option<PathBuf> {
    Some(casa("CLAUDE_CONFIG_DIR", "")?.join(".claude.json"))
}

fn diari_codex() -> Option<PathBuf> {
    Some(casa("CODEX_HOME", ".codex")?.join("sessions"))
}

/// Su questo PC c'è qualcuno che si segna le quote anche senza T3 Code?
pub fn locali() -> bool {
    file_claude().is_some_and(|p| p.is_file()) || diari_codex().is_some_and(|p| p.is_dir())
}

/// Claude Code si segna l'ultima risposta del comando /usage. Del suo file si guarda solo quella voce.
fn di_claude(testo: &[u8]) -> Option<Agente> {
    #[derive(Deserialize)]
    struct Suo {
        #[serde(rename = "cachedUsageUtilization")]
        uso: Option<Value>,
    }
    let u = serde_json::from_slice::<Suo>(testo).ok()?.uso?;
    let limiti: Vec<Limite> = [("five_hour", 300), ("seven_day", 10080)].into_iter().filter_map(|(k, minuti)| {
        let w = &u["utilization"][k];
        let usato = w["utilization_precise"].as_f64().or(w["utilization"].as_f64())? as f32;
        Some(Limite { minuti, usato, azzera: w["resets_at"].as_str().and_then(istante) })
    }).collect();
    let letto = u["fetchedAtMs"].as_i64()? / 1000;
    (!limiti.is_empty()).then(|| Agente { nome: "Claude".into(), gruppo: String::new(), limiti, istanza: "claudeAgent".into(), letto })
}

/// Codex scrive le quote nel diario dopo ogni risposta: vale l'ultima.
fn di_codex(coda: &str) -> Option<Agente> {
    coda.lines().rev().filter(|l| l.contains("\"rate_limits\":{")).find_map(|l| {
        let v: Value = serde_json::from_str(l).ok()?;
        let r = &v["payload"]["rate_limits"];
        // Le altre quote sono di prove o di modelli a parte
        if r["limit_id"].as_str().is_some_and(|i| i != "codex") {
            return None;
        }
        let mut limiti: Vec<Limite> = ["primary", "secondary"].into_iter().filter_map(|k| {
            let w = &r[k];
            Some(Limite { minuti: w["window_minutes"].as_i64().unwrap_or(0), usato: w["used_percent"].as_f64()? as f32, azzera: w["resets_at"].as_i64() })
        }).collect();
        limiti.sort_by_key(|l| l.minuti);
        let letto = v["timestamp"].as_str().and_then(istante)?;
        (!limiti.is_empty()).then(|| Agente { nome: "Codex".into(), gruppo: String::new(), limiti, istanza: "codex".into(), letto })
    })
}

fn coda(p: &Path, quanto: u64) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let n = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(n.saturating_sub(quanto))).ok()?;
    let mut b = Vec::new();
    f.take(quanto).read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// Gli ultimi diari toccati. Le cartelle sono anno, mese e giorno: bastano gli ultimi giorni in cui lo si è usato.
fn ultimi_diari(d: &Path) -> Vec<(SystemTime, PathBuf)> {
    let sotto = |d: &Path| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_dir()).collect();
        v.sort_by(|a, b| b.cmp(a));
        v
    };
    let giorni = sotto(d).into_iter().take(2).flat_map(|a| sotto(&a).into_iter().take(2)).flat_map(|m| sotto(&m)).take(4);
    let mut v: Vec<(SystemTime, PathBuf)> = giorni.flat_map(|g| std::fs::read_dir(g).into_iter().flatten().flatten())
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).filter(|f| f.1.extension().is_some_and(|e| e == "jsonl")).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.truncate(3);
    v
}

/// Quello che si è letto senza T3 Code, e da file di quando.
#[derive(Default)]
struct Locali {
    claude: (Option<SystemTime>, Option<Agente>),
    codex: (Vec<(SystemTime, PathBuf)>, Option<Agente>),
    giri: u32,
}

impl Locali {
    /// Rilegge solo ciò che è cambiato, e solo se serve.
    fn aggiorna(&mut self, di_t3: &[Agente]) {
        let serve = |i: &str| !di_t3.iter().any(|a| a.istanza == i && adesso() - a.letto < FRESCA);
        if serve("claudeAgent") {
            let p = file_claude();
            let quando = p.as_ref().and_then(|p| p.metadata().ok()?.modified().ok());
            if quando != self.claude.0 {
                self.claude.0 = quando;
                // A metà di una scrittura non si legge: resta quello di prima
                if let Some(a) = p.and_then(|p| di_claude(&std::fs::read(p).ok()?)) {
                    self.claude.1 = Some(a);
                }
            }
        }
        if serve("codex") && self.giri % 6 == 0 {
            let v = diari_codex().map(|d| ultimi_diari(&d)).unwrap_or_default();
            if v != self.codex.0 {
                self.codex = (v.clone(), v.iter().find_map(|(_, p)| di_codex(&coda(p, CODA)?)).or(self.codex.1.take()));
            }
        }
        self.giri = self.giri.wrapping_add(1);
    }

    fn tutti(&self) -> impl Iterator<Item = &Agente> {
        self.claude.1.iter().chain(self.codex.1.iter()).filter(|a| adesso() - a.letto < SCADUTA)
    }
}

/// T3 Code resta la fonte; dell'agente che non conosce, o che non guarda da un po', vale la lettura più recente.
fn unisci<'a>(mut v: Vec<Agente>, locali: impl Iterator<Item = &'a Agente>) -> Vec<Agente> {
    for l in locali {
        match v.iter_mut().find(|a| a.istanza == l.istanza) {
            Some(a) if l.letto > a.letto + FRESCA => (a.limiti, a.letto) = (l.limiti.clone(), l.letto),
            Some(_) => {}
            None => v.push(l.clone()),
        }
    }
    ordina(&mut v);
    v
}

fn ordina(v: &mut [Agente]) {
    v.sort_by(|a, b| (!a.gruppo.is_empty(), &a.nome, &a.gruppo).cmp(&(!b.gruppo.is_empty(), &b.nome, &b.gruppo)));
}

fn firma(d: &Path) -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let mut v: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| (f.path(), f.metadata().ok().and_then(|m| m.modified().ok()))).collect();
    v.sort();
    v
}

/// Chi ha appena passato la soglia. Una volta sola per ogni periodo: `detti` ricorda quali.
fn quasi_finiti<'a>(v: &'a [Agente], detti: &mut Vec<(String, i64, i64)>) -> Vec<(&'a Agente, &'a Limite)> {
    let mut r = Vec::new();
    for a in v {
        for l in a.limiti.iter().filter(|l| l.adesso() >= SOGLIA) {
            // L'ora di azzeramento oscilla di qualche secondo fra una lettura e l'altra, anche a cavallo dell'ora
            let (chi, quando) = (format!("{}{}", a.nome, a.gruppo), l.azzera.unwrap_or(0));
            if !detti.iter().any(|d| d.0 == chi && d.1 == l.minuti && (d.2 - quando).abs() < 1800) {
                detti.push((chi, l.minuti, quando));
                r.push((a, l));
            }
        }
    }
    r
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        let (mut prima, mut detti, mut primo_giro) = (Vec::new(), Vec::new(), true);
        let (mut di_t3, mut suoi, mut ultimi) = (Vec::new(), Locali::default(), None);
        loop {
            let (vede, avvisa, rimasta) = data.lock().map(|g| (g.config.schede.agenti, g.config.avvisa.agenti, g.config.quota_rimasta)).unwrap_or_default();
            if vede || avvisa {
                let f = cartella().map(|d| firma(&d)).unwrap_or_default();
                if f != prima {
                    prima = f;
                    di_t3 = cartella().map(|d| tutti(&d)).unwrap_or_default();
                }
                suoi.aggiorna(&di_t3);
                let v = unisci(di_t3.clone(), suoi.tutti());
                if ultimi.as_ref() != Some(&v) {
                    for (a, l) in quasi_finiti(&v, &mut detti) {
                        // All'avvio si prende nota e basta
                        if avvisa && !primo_giro {
                            let sotto = match l.quando() {
                                _ if !a.gruppo.is_empty() => format!("{} · {}", a.gruppo, l.nome()),
                                Some(q) => format!("{} · {}", l.nome(), tf("si azzera tra {}", &[&q])),
                                None => l.nome(),
                            };
                            let n = l.quota(rimasta).numero();
                            let titolo = if rimasta { tf("{}: resta il {}", &[&a.nome, &n]) } else { tf("{} al {}", &[&a.nome, &n]) };
                            annuncia(&data, Tipo::Quota, titolo, sotto, "");
                        }
                    }
                    primo_giro = false;
                    pubblica(&data, v.clone());
                    ultimi = Some(v);
                }
            } else if ultimi.take().is_some() {
                (prima, suoi) = (Vec::new(), Locali::default());
                pubblica(&data, Vec::new());
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

fn pubblica(data: &SharedData, v: Vec<Agente>) {
    if let Ok(mut g) = data.lock() {
        if g.agenti == v {
            return;
        }
        g.agenti = v;
    }
    crate::sveglia();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn esempio() -> Value {
        serde_json::json!({"displayName": "Antigravity", "enabled": true, "installed": true, "usageLimits": {"checkedAt": "2026-12-28T22:08:20.006Z", "windows": [
            {"id": "gemini-weekly", "label": "Weekly", "usedPercent": 12, "windowDurationMins": 10080, "resetsAt": "2099-12-30T18:17:50.000Z"},
            {"id": "gemini-5h", "label": "Session", "usedPercent": 40.4, "windowDurationMins": 300, "resetsAt": "2001-01-01T00:00:00.000Z"},
            {"id": "3-w", "label": "Claude and GPT weekly", "usedPercent": 93.7, "windowDurationMins": 10080, "resetsAt": "2099-01-02T00:47:15.000Z"},
            {"id": "rotto", "label": "Weekly"}]}})
    }

    #[test]
    fn legge_e_raggruppa() {
        let v = leggi(&esempio());
        assert_eq!(v.iter().map(|a| (a.gruppo.as_str(), a.limiti.len())).collect::<Vec<_>>(), [("Gemini", 2), ("Claude + GPT", 1)]);
        assert_eq!(v[0].limiti[0].minuti, 300, "prima la finestra più corta");
        assert_eq!(v[0].limiti[0].adesso(), 0.0, "azzerata da un pezzo");
        assert_eq!(v[0].limiti[1].adesso(), 12.0);
        let mut spento = esempio();
        spento["enabled"] = false.into();
        assert!(leggi(&spento).is_empty() && leggi(&serde_json::json!({"displayName": "Codex"})).is_empty());
        if let Some(d) = cartella() {
            println!("dal vivo: {:?}", tutti(&d));
        }
    }

    #[test]
    fn senza_t3_code_si_legge_quello_che_si_segnano_loro() {
        let claude = br#"{"altro": {"cachedUsageUtilization": 1}, "cachedUsageUtilization": {"fetchedAtMs": 1798587518372, "utilization": {
            "five_hour": {"utilization": 18, "utilization_precise": 17.5, "resets_at": "2026-12-30T03:30:00+00:00"},
            "seven_day": {"utilization": 82, "resets_at": "2027-01-03T02:00:00+00:00"}, "seven_day_opus": null}}}"#;
        let c = di_claude(claude).unwrap();
        assert_eq!((c.letto, c.limiti.iter().map(|l| (l.minuti, l.usato)).collect::<Vec<_>>()), (1798587518, vec![(300, 17.5), (10080, 82.0)]));
        assert_eq!(c.limiti[0].azzera, istante("2026-12-30T03:30:00Z"));
        assert!(di_claude(b"{}").is_none() && di_claude(b"{\"cachedUsageUtilization\": {").is_none());
        let riga = |ora: &str, limiti: &str| format!("{{\"timestamp\":\"2026-12-29T{ora}:00.000Z\",\"payload\":{{\"type\":\"token_count\",\"rate_limits\":{limiti}}}}}\n");
        let w = |u, m| format!("{{\"used_percent\":{u},\"window_minutes\":{m},\"resets_at\":4000000000}}");
        let mut diario = String::from("ezzo di riga tagliata\"rate_limits\":{\n");
        diario += &riga("10:00", &format!("{{\"limit_id\":\"codex\",\"primary\":{},\"secondary\":{}}}", w(5.0, 300), w(1.0, 10080)));
        diario += &riga("11:00", &format!("{{\"primary\":{},\"secondary\":{}}}", w(40.5, 10080), w(12.0, 300)));
        diario += &riga("12:00", &format!("{{\"limit_id\":\"premium\",\"primary\":{},\"secondary\":null}}", w(99.0, 300)));
        diario += &riga("13:00", "{\"limit_id\":\"codex\",\"primary\":null,\"secondary\":null}");
        diario += &riga("14:00", "null");
        let x = di_codex(&diario).unwrap();
        assert_eq!((x.letto, x.limiti.iter().map(|l| (l.minuti, l.usato)).collect::<Vec<_>>()), (istante("2026-12-29T11:00:00Z").unwrap(), vec![(300, 12.0), (10080, 40.5)]));
        assert!(di_codex("").is_none());
        // T3 Code non conosce Codex, e Claude non lo guarda da un pezzo
        let vecchio = Agente { letto: c.letto - 3600, limiti: vec![Limite { usato: 1.0, ..c.limiti[0].clone() }], ..c.clone() };
        let v = unisci(vec![vecchio.clone()], [&c, &x].into_iter());
        assert_eq!(v.iter().map(|a| (a.nome.as_str(), a.limiti[0].usato)).collect::<Vec<_>>(), [("Claude", 17.5), ("Codex", 12.0)]);
        // Letture della stessa ora: vale quella di T3 Code
        let v = unisci(vec![Agente { letto: c.letto - 60, ..vecchio }], [&c].into_iter());
        assert_eq!(v[0].limiti[0].usato, 1.0);
        let mut l = Locali::default();
        l.aggiorna(&[]);
        println!("dal vivo: {:?}", l.tutti().collect::<Vec<_>>());
    }

    #[test]
    fn settimana_finita_vince_sulla_sessione() {
        let l = |minuti, usato| Limite { minuti, usato, azzera: None };
        let mut a = Agente { nome: "Antigravity".into(), gruppo: "Claude + GPT".into(), istanza: String::new(), letto: 0, limiti: vec![l(300, 12.5), l(10080, 93.0)] };
        assert_eq!(a.che_conta().map(|l| l.minuti), Some(300));
        a.limiti[1].usato = 100.0;
        assert_eq!(a.che_conta().map(|l| l.minuti), Some(10080));
    }

    #[test]
    fn rimasto_come_in_t3() {
        let l = Limite { minuti: 300, usato: 88.0, azzera: None };
        assert_eq!((l.quota(true).numero(), l.quota(false).numero()), ("12%".into(), "88%".into()));
        assert_eq!(l.quota(true).tinte.1, l.quota(false).tinte.1);
        let l = Limite { usato: 100.0, ..l };
        assert_eq!(l.quota(true).numero(), "0%");
    }

    #[test]
    fn avvisa_una_volta_per_periodo() {
        let mut v = leggi(&esempio());
        let mut detti = Vec::new();
        assert_eq!(quasi_finiti(&v, &mut detti).len(), 1);
        v[1].limiti[0].usato = 97.0;
        assert!(quasi_finiti(&v, &mut detti).is_empty());
        // A cavallo dell'ora la data balla di qualche secondo: è sempre lo stesso periodo
        let ora = v[1].limiti[0].azzera.unwrap() / 3600 * 3600;
        v[1].limiti[0].azzera = Some(ora);
        assert_eq!(quasi_finiti(&v, &mut detti).len(), 1);
        for x in [ora - 2, ora + 2] {
            v[1].limiti[0].azzera = Some(x);
            assert!(quasi_finiti(&v, &mut detti).is_empty(), "{x}");
        }
        v[1].limiti[0].azzera = v[1].limiti[0].azzera.map(|a| a + 7 * 86400);
        assert_eq!(quasi_finiti(&v, &mut detti).len(), 1);
    }

    #[test]
    fn il_nome_e_quello_della_pillola() {
        let mut j = esempio();
        j["instanceId"] = "antigravity".into();
        let v = leggi(&j);
        let u = |i: &str, m: &str| Uso { istanza: i.into(), modello: m.into(), fine: None };
        assert_eq!(nome_di(&v, &u("antigravity", "gemini-4-carbon")), "Gemini");
        assert_eq!(nome_di(&v, &u("antigravity", "claude-opus-5-5")), "Antigravity");
        assert_eq!(["claudeAgent", "codex", ""].map(|i| nome_di(&[], &u(i, ""))), ["Claude", "Codex", ""]);
    }

    #[test]
    fn date() {
        assert_eq!(istante("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(istante("2024-02-29T12:30:05Z"), Some(1709209805));
        assert_eq!(istante("2026-12-29T02:10:00.000Z"), Some(1798510200));
        assert_eq!((istante("domani"), istante("2026-13-01T00:00:00Z")), (None, None));
    }
}
