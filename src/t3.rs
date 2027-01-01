//! T3 Code nel notch: quali conversazioni stanno lavorando, quali hanno finito e quali aspettano una risposta.
//! Legge soltanto, dallo stesso archivio che usa T3 Code. Se un giorno cambia formato, qui non compare niente
//! e il resto del notch va avanti.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::agenti::Uso;
use crate::eventi::{annuncia, Tipo};
use crate::lingua::{tf, tr};
use crate::richiesta::Richiesta;
use crate::monitors::notifications::{shm_token, Sqlite};
use crate::state::{AppData, NotificationItem, SharedData};

/// Una conversazione al lavoro, di T3 Code o di un agente nel terminale.
#[derive(Clone, Debug, PartialEq)]
pub struct Lavoro {
    pub thread: Arc<str>,
    pub titolo: Arc<str>,
    /// L'agente che ci lavora: "Claude", "Gemini", "Codex"...
    pub chi: Arc<str>,
    /// Secondi dal 1970: da quando lavora o, se aspetta, da quando
    pub inizio: i64,
    pub aspetta: bool,
}

/// Una conversazione finita che in T3 Code non è ancora stata aperta.
#[derive(Clone, Debug, PartialEq)]
pub struct Finita {
    pub lavoro: Lavoro,
    /// Secondi dal 1970
    pub fine: i64,
    /// Si è fermata per un errore
    pub errore: bool,
}

/// Una conversazione, e cosa sta chiedendo.
pub type Chiesta = (Arc<str>, Arc<Richiesta>);

/// Cosa chiede chi aspetta. Fra più richieste insieme vale quella che si vede in T3 Code, se si riconosce.
pub fn chiede(d: &AppData, l: &Lavoro) -> Option<Arc<Richiesta>> {
    if !d.config.chiedono || !l.aspetta {
        return None;
    }
    let sua = d.chieste_t3.iter().find(|c| c.0 == l.thread).map(|c| &c.1);
    let ascoltate = || d.richieste.iter().filter(|c| c.0 == l.thread).map(|c| &c.1);
    let scelta = ascoltate().find(|r| sua.is_some_and(|s| r.stessa(s))).or(ascoltate().next()).or(sua)?;
    Some(if d.config.rispondi || scelta.ascolta.is_none() { scelta.clone() } else { Arc::new(Richiesta { ascolta: None, ..(**scelta).clone() }) })
}

/// Le righe di T3 nell'elenco delle notifiche hanno un numero che le vere non possono avere.
const RIGA: u64 = 1 << 62;

/// Una domanda può restare aperta anche a lavoro finito, e può farla un aiutante: lì conta solo l'ultimo giro.
const QUERY: &str = "select r.run_id, r.thread_id, r.status, \
    strftime('%s', coalesce(json_extract(r.payload_json,'$.startedAt'), r.requested_at)), \
    ifnull(strftime('%s', r.completed_at),''), ifnull(t.title,''), \
    ifnull(q.quando,''), ifnull(strftime('%s', q.quando),''), ifnull(r.provider_instance_id, r.provider), ifnull(json_extract(r.payload_json,'$.modelSelection.model'),'') \
    from orchestration_v2_projection_runs r join orchestration_v2_projection_threads t on t.thread_id=r.thread_id \
    left join (select thread_id, max(created_at) quando from orchestration_v2_projection_runtime_requests where status='pending' group by 1) q \
    on q.thread_id=r.thread_id where t.deleted_at is null and ((json_extract(t.payload_json,'$.lineage.parentThreadId') is null \
    and (r.completed_at is null or r.completed_at > strftime('%Y-%m-%dT%H:%M:%fZ','now','-60 seconds'))) \
    or (q.quando is not null and t.archived_at is null \
    and not exists(select 1 from orchestration_v2_projection_runs x where x.thread_id=r.thread_id and x.ordinal>r.ordinal))) \
    order by r.requested_at";

/// Finite nelle ultime ore e non ancora aperte: T3 Code si segna quando si guarda ogni conversazione.
/// Conta solo l'ultimo giro, e non quelle fatte lavorare da un altro agente.
const DA_VEDERE: &str = "select r.thread_id, ifnull(t.title,''), strftime('%s', coalesce(json_extract(r.payload_json,'$.startedAt'), r.requested_at)), \
    strftime('%s', r.completed_at), r.status, ifnull(r.provider_instance_id, r.provider), ifnull(json_extract(r.payload_json,'$.modelSelection.model'),'') \
    from orchestration_v2_projection_runs r join orchestration_v2_projection_threads t on t.thread_id=r.thread_id \
    where r.completed_at > strftime('%Y-%m-%dT%H:%M:%fZ','now','-12 hours') and r.status in ('completed','failed') \
    and t.deleted_at is null and t.archived_at is null and json_extract(t.payload_json,'$.lineage.parentThreadId') is null \
    and json_extract(t.payload_json,'$.lastVisitedAt') < r.completed_at and json_extract(t.payload_json,'$.settledAt') is null \
    and not exists(select 1 from orchestration_v2_projection_runs x where x.thread_id=r.thread_id and x.ordinal>r.ordinal) \
    order by r.completed_at desc limit 8";

/// Quando una finisce mentre la si guarda, T3 Code lo segna un attimo dopo.
const APPENA: i64 = 3;

/// Quali agenti si stanno usando, e con che modello. Contano anche quelli chiamati da altri agenti.
const USATI: &str = "select ifnull(provider_instance_id, provider), \
    ifnull(json_extract(payload_json,'$.modelSelection.model'),''), \
    case when sum(completed_at is null) > 0 then '' else max(strftime('%s', completed_at)) end \
    from orchestration_v2_projection_runs \
    where (completed_at is null and requested_at > strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 day')) \
    or completed_at > strftime('%Y-%m-%dT%H:%M:%fZ','now','-600 seconds') group by 1, 2 order by 1, 2";

/// Il testo delle richieste ancora aperte.
const CHIESTE: &str = "select r.thread_id, ifnull(json_extract(t.payload_json,'$.requestKind'),''), \
    ifnull(json_extract(t.payload_json,'$.prompt'),''), ifnull(json_extract(t.payload_json,'$.questions'),'') \
    from orchestration_v2_projection_runtime_requests r join orchestration_v2_projection_turn_items t on t.node_id=r.node_id \
    where r.status='pending' and t.type in ('approval_request','user_input_request') order by r.created_at";

fn cartella() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("USERPROFILE")?).join(".t3").join("userdata");
    d.join("statev2.sqlite").is_file().then_some(d)
}

/// Il programma, per l'icona e per aprirlo.
pub fn programma() -> Option<&'static str> {
    static EXE: OnceLock<Option<String>> = OnceLock::new();
    EXE.get_or_init(|| {
        let c = crate::eventi::testo_registro("Software\\Classes\\t3code\\shell\\open\\command", "")?;
        let p = c.trim_start_matches('"').split('"').next()?.to_string();
        std::path::Path::new(&p).is_file().then_some(p)
    })
    .as_deref()
}

/// Chi portava avanti ogni conversazione: serve per l'avviso di quelle finite, che nell'elenco non ci sono già più.
static CHI: Mutex<Vec<(Arc<str>, Arc<str>)>> = Mutex::new(Vec::new());

/// Il logo dell'agente che porta avanti quella conversazione, altrimenti l'icona di T3 Code. Poi il disegno da usare se non c'è.
pub fn figura(d: &AppData, thread: &str) -> (String, &'static str) {
    let chi = d.t3.iter().find(|l| *l.thread == *thread).map(|l| l.chi.clone())
        .or_else(|| CHI.lock().ok()?.iter().find(|c| *c.0 == *thread).map(|c| c.1.clone()));
    figura_di(chi.as_deref().unwrap_or_default(), thread)
}

pub fn figura_di(chi: &str, thread: &str) -> (String, &'static str) {
    if let Some(l) = crate::loghi::di(chi) {
        return (l.into(), "robot");
    }
    if crate::attese::e_di_qui(thread) {
        return (String::new(), "terminal-window");
    }
    (programma().map(|p| format!("file:{p}")).unwrap_or_default(), "chat-text")
}

/// Apre una conversazione, o solo il programma, e lo porta davanti.
pub fn apri(cosa: &str) {
    if let Some(p) = programma() {
        crate::attese::porta_davanti_programma(p);
    }
    unsafe {
        let _ = AllowSetForegroundWindow(u32::MAX);
    }
    crate::monitors::shell_open(cosa);
}

fn semplice(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

/// Un pezzo di indirizzo: le conversazioni aperte da un altro agente hanno nomi con dentro i due punti.
fn nel_link(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~:".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Il collegamento che apre proprio quella conversazione, altrimenti il programma.
pub fn collegamento(thread: &str) -> Option<String> {
    if crate::attese::e_di_qui(thread) {
        return Some(thread.into());
    }
    let amb = cartella().and_then(|d| std::fs::read_to_string(d.join("environment-id")).ok()).unwrap_or_default();
    if semplice(amb.trim()) && !thread.is_empty() {
        return Some(format!("t3code://threads/{}/{}", amb.trim(), nel_link(thread)));
    }
    programma().map(String::from)
}

/// Il titolo nella riga di chi aspetta. Lì il nome dell'agente è scritto a parte: del terminale resta la cartella.
pub fn in_riga(l: &Lavoro) -> &str {
    if crate::attese::e_di_qui(&l.thread) { crate::attese::in_breve(&l.titolo) } else { &l.titolo }
}

/// Chi aspetta una risposta, in ordine.
pub fn in_attesa(d: &AppData) -> impl Iterator<Item = &Lavoro> {
    d.t3.iter().filter(|l| l.aspetta)
}

/// Le notifiche di Windows che meritano una bolla. Quelle di T3 Code no, se i suoi agenti hanno già la loro.
pub fn da_leggere(d: &AppData) -> impl Iterator<Item = &NotificationItem> {
    let doppie = d.config.t3 && d.config.bolla.t3;
    d.notifications.items.iter().filter(move |n| !n.read && !(doppie && n.app_id == crate::animation::T3))
}

pub fn adesso() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64)
}

pub fn durata(s: i64) -> String {
    match s.max(0) {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// Da quanto aspetta. Il primo minuto non si dice: non serve ancora.
pub fn attesa_di(l: &Lavoro) -> Option<String> {
    let s = adesso() - l.inizio;
    (l.aspetta && l.inizio > 0 && s >= 60).then(|| durata(s))
}

/// Il numero di una riga dell'elenco: dipende dalla conversazione e non dal posto, che può cambiare sotto il mouse.
fn riga(thread: &str) -> u64 {
    RIGA | (thread.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) & (RIGA - 1))
}

/// L'elenco del pannello notifiche: in cima chi aspetta, poi le conversazioni al lavoro e le notifiche vere.
pub fn elenco(d: &AppData) -> Vec<NotificationItem> {
    let ora = adesso();
    let detto = |l: &Lavoro| {
        let t = if l.aspetta { tr("Aspetta una tua risposta") } else { tr("Al lavoro") };
        if let Some(r) = chiede(d, l) {
            return format!("{} {}: {}", if l.chi.is_empty() { tr("L'agente") } else { &l.chi }, r.cosa(), r.in_breve());
        }
        // Nel terminale il nome dell'agente è già nel titolo
        if l.chi.is_empty() || crate::attese::e_di_qui(&l.thread) { t.into() } else { format!("{} · {t}", l.chi) }
    };
    let riga_di = |l: &Lavoro, body: String, quanto: i64| NotificationItem {
        id: riga(&l.thread),
        app_id: figura_di(&l.chi, &l.thread).0,
        app_name: if crate::attese::e_di_qui(&l.thread) { tr("Agente IA") } else { "T3 Code" }.into(),
        app_accent_rgb: crate::theme::VIOLA,
        title: l.titolo.to_string(),
        body,
        time_hhmm: durata(quanto),
        arrival_unix: l.inizio,
        read: true,
        attiva: String::new(),
        protocollo: false,
    };
    let mut v: Vec<NotificationItem> = in_attesa(d).map(|l| riga_di(l, detto(l), ora - l.inizio)).collect();
    v.extend(da_vedere(d).map(|f| riga_di(&f.lavoro, {
        let t = if f.errore { tr("Si è fermato per un errore").into() } else { tf("Ha finito · {}", &[&durata(f.fine - f.lavoro.inizio)]) };
        if f.lavoro.chi.is_empty() { t } else { format!("{} · {t}", f.lavoro.chi) }
    }, ora - f.fine)));
    v.extend(d.t3.iter().rev().filter(|l| !l.aspetta).map(|l| riga_di(l, detto(l), ora - l.inizio)));
    v.extend(d.notifications.items.iter().cloned());
    v
}

pub fn da_riga(d: &AppData, id: u64) -> Option<Arc<str>> {
    d.t3.iter().chain(d.finite.iter().map(|f| &f.lavoro)).find(|l| riga(&l.thread) == id).map(|l| l.thread.clone())
}

/// Quelle finite e non ancora aperte. Se è ripartita non conta più.
pub fn da_vedere(d: &AppData) -> impl Iterator<Item = &Finita> {
    d.finite.iter().filter(|f| d.config.bolla.finiti && !d.t3.iter().any(|l| l.thread == f.lavoro.thread))
}

/// Aperta da qui: la bolla se ne va subito, senza aspettare che T3 Code se lo segni.
pub fn vista(d: &mut AppData, thread: &str) {
    if d.finite.iter().any(|f| *f.lavoro.thread == *thread) {
        d.finite.retain(|f| *f.lavoro.thread != *thread);
        if let Ok(mut a) = APERTE.lock() {
            a.retain(|a| *a.0 != *thread);
            a.push((thread.into(), adesso()));
        }
    }
}

/// Le conversazioni aperte dal notch, e quando.
static APERTE: Mutex<Vec<(Arc<str>, i64)>> = Mutex::new(Vec::new());

pub fn e_riga(id: u64) -> bool {
    id & RIGA != 0
}

fn pid_motore(d: &std::path::Path) -> Option<u32> {
    let s = std::fs::read_to_string(d.join("server-runtime.json")).ok()?;
    serde_json::from_str::<serde_json::Value>(&s).ok()?.get("pid")?.as_u64().map(|p| p as u32)
}

/// Il processo che avvia gli agenti per conto di T3 Code.
pub fn motore() -> Option<u32> {
    pid_motore(&cartella()?)
}

/// Il motore di T3 Code è acceso? Dopo una chiusura brusca le conversazioni restano segnate "al lavoro".
fn acceso(d: &std::path::Path) -> bool {
    let Some(pid) = pid_motore(d) else { return false };
    unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|h| CloseHandle(h)).is_ok()
    }
}

struct Riga {
    run: String,
    lavoro: Lavoro,
    stato: String,
    fine: Option<i64>,
    /// Quando è stata fatta l'ultima domanda ancora aperta; vuoto = non aspetta
    domanda: String,
    uso: Uso,
}

fn leggi(sql: &Sqlite, d: &std::path::Path) -> Option<Vec<Riga>> {
    let righe = sql.interroga(&d.join("statev2.sqlite").to_string_lossy(), 1, QUERY)?;
    Some(righe.into_iter().filter_map(|c| {
        let [run, thread, stato, inizio, fine, titolo, domanda, da, istanza, modello] = <[String; 10]>::try_from(c).ok()?;
        let aspetta = !domanda.is_empty();
        let titolo = if titolo.trim().is_empty() { tr("Conversazione").into() } else { titolo };
        Some(Riga {
            run,
            lavoro: Lavoro { thread: thread.into(), titolo: titolo.into(), chi: "".into(), inizio: da.parse().or_else(|_| inizio.parse()).ok()?, aspetta },
            stato,
            // Finché c'è una domanda aperta non è finita per davvero
            fine: fine.parse().ok().filter(|_| !aspetta),
            domanda,
            uso: Uso { istanza, modello, fine: None },
        })
    }).collect())
}

fn finite(sql: &Sqlite, d: &std::path::Path) -> Vec<(Finita, Uso)> {
    let righe = sql.interroga(&d.join("statev2.sqlite").to_string_lossy(), 1, DA_VEDERE).unwrap_or_default();
    let aperte = APERTE.lock().map(|a| a.clone()).unwrap_or_default();
    righe.into_iter().filter_map(|c| {
        let [thread, titolo, inizio, fine, stato, istanza, modello] = <[String; 7]>::try_from(c).ok()?;
        let titolo = if titolo.trim().is_empty() { tr("Conversazione").into() } else { titolo };
        let lavoro = Lavoro { thread: thread.into(), titolo: titolo.into(), chi: "".into(), inizio: inizio.parse().ok()?, aspetta: false };
        let fine = fine.parse().ok()?;
        let gia = aperte.iter().any(|a| a.0 == lavoro.thread && a.1 >= fine);
        (!gia).then_some((Finita { lavoro, fine, errore: stato == "failed" }, Uso { istanza, modello, fine: None }))
    }).collect()
}

fn metti_finite(data: &SharedData, v: Vec<Finita>) {
    let cambiato = data.lock().is_ok_and(|mut g| {
        let c = g.finite != v;
        g.finite = v;
        c
    });
    if cambiato {
        crate::sveglia();
    }
}

fn chieste(sql: &Sqlite, d: &std::path::Path) -> Vec<Chiesta> {
    let righe = sql.interroga(&d.join("statev2.sqlite").to_string_lossy(), 1, CHIESTE).unwrap_or_default();
    righe.into_iter().filter_map(|c| {
        let [thread, tipo, testo, domande] = <[String; 4]>::try_from(c).ok()?;
        Some((thread.into(), Arc::new(Richiesta::da_t3(&tipo, &testo, &domande)?)))
    }).collect()
}

fn usati(sql: &Sqlite, d: &std::path::Path) -> Option<Vec<Uso>> {
    let righe = sql.interroga(&d.join("statev2.sqlite").to_string_lossy(), 1, USATI)?;
    Some(righe.into_iter().filter_map(|c| {
        let [istanza, modello, fine] = <[String; 3]>::try_from(c).ok()?;
        Some(Uso { istanza, modello, fine: fine.parse().ok() })
    }).collect())
}

#[derive(Debug, PartialEq)]
enum Novita {
    Finito(Lavoro, i64),
    Errore(Lavoro),
    Aspetta(Lavoro),
}

/// Confronta con il giro prima. `prima`: quelle al lavoro, per numero di esecuzione, con la loro domanda.
fn confronta(prima: &HashMap<String, (Lavoro, String)>, righe: &[Riga]) -> Vec<Novita> {
    let mut v = Vec::new();
    for r in righe {
        let c = prima.get(&r.run);
        match (r.fine, c) {
            (None, _) => {
                // Vale la domanda, non l'esecuzione: fra una risposta e la domanda dopo può passare meno di un giro
                let nota = prima.values().any(|(l, d)| l.thread == r.lavoro.thread && *d == r.domanda);
                let detta = v.iter().any(|n| matches!(n, Novita::Aspetta(l) if l.thread == r.lavoro.thread));
                if r.lavoro.aspetta && !nota && !detta {
                    v.push(Novita::Aspetta(r.lavoro.clone()));
                }
            }
            (Some(f), Some(_)) => {
                // C'è già un altro messaggio in coda: non ha finito davvero
                if righe.iter().any(|x| x.fine.is_none() && x.lavoro.thread == r.lavoro.thread) {
                    continue;
                }
                match r.stato.as_str() {
                    "completed" => v.push(Novita::Finito(r.lavoro.clone(), f - r.lavoro.inizio)),
                    "failed" => v.push(Novita::Errore(r.lavoro.clone())),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    v
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        let Some(sql) = Sqlite::load() else { return };
        let mut prima: Option<HashMap<String, (Lavoro, String)>> = None;
        let (mut shm, mut segno) = (None, 0u64);
        let (mut vivo, mut visto) = (false, None::<Instant>);
        let mut voleva = false;
        loop {
            std::thread::sleep(Duration::from_millis(900));
            let (voluto, quote) = data.lock().map(|g| (g.config.t3, g.config.in_vista.contains(&crate::voci::Voce::Agente) || g.config.schede.agenti)).unwrap_or_default();
            let dir = cartella().filter(|_| voluto || quote);
            if visto.is_none_or(|t| t.elapsed().as_secs() >= 6) {
                visto = Some(Instant::now());
                vivo = dir.as_deref().is_some_and(acceso);
                if !vivo {
                    // Il file non va tenuto aperto quando T3 è chiuso: potrebbe volerlo riordinare
                    shm = None;
                    segno = 0;
                }
            }
            let Some(dir) = dir.filter(|_| vivo) else {
                prima = None;
                pubblica(&data, Vec::new(), di_t3);
                metti_finite(&data, Vec::new());
                pubblica_usati(&data, Vec::new());
                continue;
            };
            if voluto != voleva {
                (voleva, segno) = (voluto, 0);
            }
            let s = shm_token(&mut shm, &dir.join("statev2.sqlite-shm"));
            if s == segno && s != 0 {
                continue;
            }
            if let Some(u) = usati(&sql, &dir).filter(|_| quote) {
                pubblica_usati(&data, u);
            }
            if !voluto {
                // Servono solo le quote: niente bolla e niente avvisi
                (prima, segno) = (None, s);
                pubblica(&data, Vec::new(), di_t3);
                metti_finite(&data, Vec::new());
                continue;
            }
            let Some(mut righe) = leggi(&sql, &dir) else { continue };
            segno = s;
            let agenti = data.lock().map(|g| g.agenti.clone()).unwrap_or_default();
            for r in &mut righe {
                r.lavoro.chi = crate::agenti::nome_di(&agenti, &r.uso).into();
            }
            // Appena finita potrebbe essere davanti agli occhi: si riguarda al prossimo giro
            let (fresche, viste): (Vec<_>, Vec<_>) = finite(&sql, &dir).into_iter().map(|(mut f, uso)| {
                f.lavoro.chi = crate::agenti::nome_di(&agenti, &uso).into();
                f
            }).partition(|f| adesso() - f.fine < APPENA);
            if !fresche.is_empty() {
                segno = 0;
            }
            metti_finite(&data, viste);
            let novita = prima.as_ref().map(|p| confronta(p, &righe)).unwrap_or_default();
            let nuove = if righe.iter().any(|r| r.lavoro.aspetta) { chieste(&sql, &dir) } else { Vec::new() };
            if let Ok(mut g) = data.lock() {
                g.chieste_t3 = nuove;
            }
            // Risposto da qui, ma lui non l'ha ancora scritto. Una domanda nuova invece si vede subito
            for r in &mut righe {
                let di_prima = prima.as_ref().is_some_and(|p| p.values().any(|(l, d)| l.thread == r.lavoro.thread && *d == r.domanda));
                if r.lavoro.aspetta && di_prima && crate::attese::appena_risposto(&r.lavoro.thread) {
                    r.lavoro.aspetta = false;
                    segno = 0;
                }
            }
            let attive: Vec<Riga> = righe.into_iter().filter(|r| r.fine.is_none()).collect();
            prima = Some(attive.iter().map(|r| (r.run.clone(), (r.lavoro.clone(), r.domanda.clone()))).collect());
            let mut lavori: Vec<Lavoro> = Vec::new();
            for r in attive {
                if !lavori.iter().any(|l| l.thread == r.lavoro.thread) {
                    lavori.push(r.lavoro);
                }
            }
            pubblica(&data, lavori, di_t3);
            // Prima chi aspetta, poi l'avviso: al contrario sembrerebbe di uno che ha già avuto risposta
            for n in novita {
                let apri = |l: &Lavoro| collegamento(&l.thread).unwrap_or_default();
                match n {
                    // Una risposta lampo mentre si guarda T3 non ha bisogno di avvisi
                    Novita::Finito(_, s) if s < 20 && davanti() => {}
                    Novita::Finito(l, s) => annuncia(&data, Tipo::T3Finito, &*l.titolo, tf("Ha finito · {}", &[&durata(s)]), apri(&l)),
                    Novita::Errore(l) => annuncia(&data, Tipo::T3Errore, &*l.titolo, tr("Si è fermato per un errore"), apri(&l)),
                    Novita::Aspetta(l) => annuncia(&data, Tipo::T3Aspetta, &*l.titolo, tr("Aspetta una tua risposta"), &*l.thread),
                }
            }
        }
    });
}

fn davanti() -> bool {
    let p = crate::gioco::in_primo_piano().map(|p| p.1.to_lowercase());
    programma().is_some_and(|t| p.is_some_and(|p| p == t.to_lowercase()))
}

fn pubblica_usati(data: &SharedData, u: Vec<Uso>) {
    let cambiato = data.lock().is_ok_and(|mut g| {
        let c = g.usati != u;
        g.usati = u;
        c
    });
    if cambiato {
        crate::sveglia();
    }
}

fn di_t3(thread: &str) -> bool {
    !crate::attese::e_di_qui(thread)
}

/// Sostituisce solo le conversazioni `mie`: le altre le scrive qualcun altro. Quelle di T3 Code stanno prima.
pub fn pubblica(data: &SharedData, mut lavori: Vec<Lavoro>, mie: fn(&str) -> bool) {
    if let Ok(mut c) = CHI.lock() {
        for l in &lavori {
            if !c.iter().any(|c| c.0 == l.thread && c.1 == l.chi) {
                c.retain(|c| c.0 != l.thread);
                c.push((l.thread.clone(), l.chi.clone()));
            }
        }
        let troppi = c.len().saturating_sub(60);
        c.drain(..troppi);
    }
    let cambiato = data.lock().is_ok_and(|mut g| {
        lavori.extend(g.t3.iter().filter(|l| !mie(&l.thread)).cloned());
        lavori.sort_by_key(|l| crate::attese::e_di_qui(&l.thread));
        let c = g.t3 != lavori;
        g.t3 = lavori;
        c
    });
    if cambiato {
        crate::sveglia();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn riga(run: &str, thread: &str, stato: &str, fine: Option<i64>, aspetta: bool) -> Riga {
        let lavoro = Lavoro { thread: thread.into(), titolo: thread.into(), chi: "".into(), inizio: 100, aspetta };
        Riga { run: run.into(), lavoro, stato: stato.into(), fine, domanda: if aspetta { "10:00".into() } else { String::new() }, uso: Uso { istanza: String::new(), modello: String::new(), fine: None } }
    }

    #[test]
    fn annuncia_solo_i_cambiamenti() {
        let prima: HashMap<String, (Lavoro, String)> =
            [riga("1", "a", "running", None, false), riga("2", "b", "running", None, false), riga("3", "c", "running", None, true)]
                .into_iter().map(|r| (r.run, (r.lavoro, r.domanda))).collect();
        let v = confronta(&prima, &[
            riga("1", "a", "completed", Some(400), false),
            riga("2", "b", "running", None, true),
            riga("3", "c", "running", None, true),
            riga("9", "z", "completed", Some(120), false),
        ]);
        assert_eq!(v.len(), 2);
        assert!(matches!(&v[0], Novita::Finito(l, 300) if &*l.thread == "a"));
        assert!(matches!(&v[1], Novita::Aspetta(l) if &*l.thread == "b"));
    }

    #[test]
    fn messaggio_in_coda_o_fermato_non_sono_una_fine() {
        let prima: HashMap<String, (Lavoro, String)> = [riga("1", "a", "running", None, false), riga("2", "b", "running", None, false)]
            .into_iter().map(|r| (r.run, (r.lavoro, r.domanda))).collect();
        let v = confronta(&prima, &[
            riga("1", "a", "completed", Some(400), false),
            riga("5", "a", "queued", None, false),
            riga("2", "b", "interrupted", Some(400), false),
        ]);
        assert!(v.is_empty(), "{v:?}");
    }

    #[test]
    fn una_domanda_nuova_si_dice_anche_se_la_vecchia_e_appena_finita() {
        let r = riga("1", "a", "running", None, true);
        let prima: HashMap<String, (Lavoro, String)> = [(r.run.clone(), (r.lavoro.clone(), r.domanda.clone()))].into();
        let v = confronta(&prima, &[Riga { domanda: "10:01".into(), ..riga("1", "a", "running", None, true) }]);
        assert!(matches!(v.as_slice(), [Novita::Aspetta(_)]), "{v:?}");
        // La stessa domanda in un'esecuzione nuova invece è già stata detta, e due esecuzioni non la dicono due volte
        assert!(confronta(&prima, &[riga("2", "a", "queued", None, true)]).is_empty());
        assert_eq!(confronta(&HashMap::new(), &[riga("1", "a", "running", None, true), riga("2", "a", "queued", None, true)]).len(), 1);
    }

    #[test]
    fn le_righe_dell_elenco_seguono_la_conversazione() {
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        let l = |t: &str, aspetta| Lavoro { thread: t.into(), titolo: t.into(), chi: "Gemini".into(), inizio: 0, aspetta };
        let mut d = AppData { t3: vec![l("a", false), l("b", true), l("c", false)], ..Default::default() };
        let v = elenco(&d);
        assert_eq!(v.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["b", "c", "a"], "prima chi aspetta");
        assert_eq!(v[0].body, "Gemini · Aspetta una tua risposta");
        // Fra il disegno e il clic una finisce: il clic porta ancora dove c'era scritto
        d.t3.remove(1);
        assert_eq!(da_riga(&d, v[1].id).as_deref(), Some("c"));
        assert!(da_riga(&d, v[0].id).is_none() && e_riga(v[0].id) && !e_riga(77));
    }

    #[test]
    fn il_collegamento_regge_ogni_nome() {
        assert_eq!(nel_link("mcp:launch:0a-9"), "mcp:launch:0a-9");
        assert_eq!(nel_link("a/b?c%&\" d"), "a%2Fb%3Fc%25%26%22%20d");
    }

    /// Un archivio con la forma di quello di T3 Code, per vedere chi risulta in attesa.
    #[test]
    fn chi_aspetta_secondo_l_archivio() {
        let Some(sql) = Sqlite::load() else { return };
        let d = std::env::temp_dir().join(format!("liquidnotch-t3-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("statev2.sqlite").to_string_lossy().into_owned();
        let fa = |q: &str| assert!(sql.interroga(&f, 6, q).is_some(), "{q}");
        fa("create table orchestration_v2_projection_runs(run_id, thread_id, ordinal, provider, provider_instance_id, status, requested_at, completed_at, payload_json)");
        fa("create table orchestration_v2_projection_threads(thread_id, title, deleted_at, archived_at, payload_json)");
        fa("create table orchestration_v2_projection_runtime_requests(thread_id, status, created_at, resolved_at)");
        let vecchio = "2020-01-01T00:00:00.000Z";
        for (t, padre, fine, domanda) in [
            ("lavora", "null", "null", ""), ("chiede", "null", "null", "pending"), ("scaduta", "null", "null", "expired"),
            ("finita", "null", "x", ""), ("finita_chiede", "null", "x", "pending"), ("aiutante", "\"lavora\"", "null", ""), ("aiutante_chiede", "\"lavora\"", "null", "pending"),
        ] {
            let fine = if fine == "x" { format!("'{vecchio}'") } else { fine.into() };
            fa(&format!("insert into orchestration_v2_projection_threads values('{t}','{t}',null,null,'{{\"lineage\":{{\"parentThreadId\":{padre}}}}}')"));
            for n in 1..3 {
                // Il primo giro è finito da un pezzo
                let fine = if n == 1 { format!("'{vecchio}'") } else { fine.clone() };
                fa(&format!("insert into orchestration_v2_projection_runs values('{t}{n}','{t}',{n},'codex',null,'running','{vecchio}',{fine},'{{}}')"));
            }
            if !domanda.is_empty() {
                fa(&format!("insert into orchestration_v2_projection_runtime_requests values('{t}','{domanda}','2020-01-01T00:05:00.000Z',null)"));
            }
        }
        let v = leggi(&sql, &d).unwrap();
        // Chi aspetta conta da quando ha chiesto, gli altri da quando lavorano
        assert!(v.iter().all(|r| r.lavoro.inizio == 1_577_836_800 + if r.lavoro.aspetta { 300 } else { 0 }));
        let mut v: Vec<_> = v.iter().map(|r| (r.run.as_str(), r.lavoro.aspetta, r.fine.is_none(), r.uso.istanza.as_str())).collect();
        v.sort();
        assert_eq!(v, [("aiutante_chiede2", true, true, "codex"), ("chiede2", true, true, "codex"), ("finita_chiede2", true, true, "codex"), ("lavora2", false, true, "codex"), ("scaduta2", false, true, "codex")]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    #[ignore = "legge il T3 Code di questo PC"]
    fn conversazioni_dal_vivo() {
        let (sql, d) = (Sqlite::load().unwrap(), cartella().unwrap());
        let t = Instant::now();
        let v = leggi(&sql, &d).expect("l'interrogazione non va");
        println!("{:?} · {:?}", t.elapsed(), v.iter().map(|r| (&r.lavoro.titolo, &r.uso, &r.domanda)).collect::<Vec<_>>());
    }

    #[test]
    #[ignore = "legge il T3 Code di questo PC"]
    fn usati_dal_vivo() {
        let (sql, d) = (Sqlite::load().unwrap(), cartella().unwrap());
        println!("dal vivo: {:?}", usati(&sql, &d));
        assert!(usati(&sql, &d).is_some(), "l'interrogazione non va");
    }

    #[test]
    fn le_due_fonti_non_si_pestano() {
        let data: SharedData = Default::default();
        let l = |t: &str| Lavoro { thread: t.into(), titolo: t.into(), chi: "".into(), inizio: 0, aspetta: true };
        let ora = || data.lock().unwrap().t3.iter().map(|l| l.thread.to_string()).collect::<Vec<_>>();
        pubblica(&data, vec![l("cli:codex-1:5")], crate::attese::e_di_qui);
        pubblica(&data, vec![l("a"), l("b")], di_t3);
        assert_eq!(ora(), ["a", "b", "cli:codex-1:5"]);
        pubblica(&data, vec![l("cli:claude-2:7")], crate::attese::e_di_qui);
        assert_eq!(ora(), ["a", "b", "cli:claude-2:7"]);
        pubblica(&data, vec![], di_t3);
        assert_eq!(ora(), ["cli:claude-2:7"]);
    }

    #[test]
    fn durate_leggibili() {
        assert_eq!([durata(42), durata(125), durata(3700)], ["42 s", "2 min", "1 h 1 min"]);
    }
}
