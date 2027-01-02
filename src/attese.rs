//! Gli agenti che si usano nel terminale: quando uno si ferma a chiedere un sì, il notch lo sa.
//!
//! Ogni agente sa avviare un programma quando sta per chiedere un permesso. Chi accende il collegamento nelle
//! impostazioni gli fa avviare questo stesso eseguibile con `--agente`: scrive un biglietto in una cartella ed
//! esce subito. Il notch legge i biglietti e li mostra come le attese di T3 Code.
//!
//! Con Claude Code chi ha scritto il biglietto può restare ad aspettare: se sul notch si preme un pulsante riporta
//! la risposta, e intanto la domanda resta aperta anche dove è stata fatta. Vale chi risponde prima. Da solo non
//! decide mai niente. Codex invece chiama il gancio prima di mostrare la sua finestra: lì si aspetta solo se l'utente
//! l'ha acceso e sta guardando altro, e appena torna su Codex il gancio lo lascia chiedere come sempre.
//!
//! Quasi nessun agente avvisa quando si risponde. L'attesa finisce al primo di questi segni: il diario della
//! sessione è cresciuto, l'agente ha fatto partire un comando, è arrivato un altro messaggio, l'agente si è chiuso.
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use windows::Win32::Foundation::{CloseHandle, BOOL, FILETIME, HWND, LPARAM, TRUE};
use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE};
use windows::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
};

use crate::eventi::{annuncia, Tipo};
use crate::lingua::tr;
use crate::richiesta::Richiesta;
use crate::state::{AppConfig, SharedData};
use crate::t3::Lavoro;

/// Così cominciano i numeri delle conversazioni che vengono da qui, per distinguerle da quelle di T3 Code.
const PREFISSO: &str = "cli:";
const OPZIONE: &str = "--agente";
/// Come "chiede", ma l'agente ascolta la risposta. Ha un nome suo perché le sessioni aperte prima di un aggiornamento
/// tengono il gancio di allora: quello non lo ascolta nessuno, e un pulsante non farebbe niente.
const ASPETTA: &str = "aspetta";

// ── Chi si può collegare ─────────────────────────────────────────────────────

/// Come l'agente avvia il programma.
#[derive(Clone, Copy, PartialEq)]
enum Forma {
    /// Direttamente, senza una shell in mezzo
    Diretta,
    /// Con la shell dell'utente, che può essere cmd o PowerShell: la riga deve andare bene a tutt'e due
    Riga,
    /// Sempre con PowerShell
    PowerShell,
}

enum Modo {
    /// Voci da aggiungere al file delle impostazioni dell'agente: evento, filtro, cosa dire al notch
    Voci(Forma, &'static [(&'static str, Option<&'static str>, &'static str)]),
    /// Un file tutto nostro, nella cartella dei ganci
    Ganci(&'static [(&'static str, Option<&'static str>, &'static str)]),
    /// Un file tutto nostro, nella cartella dei plugin
    Plugin,
}

pub struct Strumento {
    chiave: &'static str,
    pub nome: &'static str,
    /// Variabile che sposta la cartella, cartella di solito, file da scrivere
    variabile: &'static str,
    cartella: &'static str,
    file: &'static str,
    modo: Modo,
}

pub const STRUMENTI: [Strumento; 7] = [
    Strumento {
        chiave: "claude", nome: "Claude Code", variabile: "CLAUDE_CONFIG_DIR", cartella: ".claude", file: "settings.json",
        modo: Modo::Voci(Forma::Diretta, &[("PermissionRequest", None, ASPETTA), ("UserPromptSubmit", None, "fine"), ("Stop", None, "fine")]),
    },
    Strumento {
        chiave: "codex", nome: "Codex", variabile: "CODEX_HOME", cartella: ".codex", file: "hooks.json",
        modo: Modo::Voci(Forma::Riga, &[("PermissionRequest", None, "chiede"), ("UserPromptSubmit", None, "fine"), ("Stop", None, "fine")]),
    },
    Strumento {
        chiave: "gemini", nome: "Gemini CLI", variabile: "", cartella: ".gemini", file: "settings.json",
        modo: Modo::Voci(Forma::PowerShell, &[("Notification", None, "chiede"), ("BeforeAgent", None, "fine"), ("AfterAgent", None, "fine")]),
    },
    Strumento {
        chiave: "copilot", nome: "Copilot CLI", variabile: "COPILOT_HOME", cartella: ".copilot", file: "hooks/island-notch.json",
        modo: Modo::Ganci(&[("notification", Some("permission_prompt|elicitation_dialog"), "chiede"), ("userPromptSubmitted", None, "fine"), ("agentStop", None, "fine")]),
    },
    Strumento { chiave: "opencode", nome: "OpenCode", variabile: "XDG_CONFIG_HOME", cartella: ".config/opencode", file: "plugin/island-notch.js", modo: Modo::Plugin },
    Strumento { chiave: "kilo", nome: "Kilo Code CLI", variabile: "XDG_CONFIG_HOME", cartella: ".config/kilo", file: "plugin/island-notch.js", modo: Modo::Plugin },
    Strumento {
        chiave: "qwen", nome: "Qwen Code", variabile: "", cartella: ".qwen", file: "settings.json",
        modo: Modo::Voci(Forma::Diretta, &[("Notification", Some("permission_prompt"), "chiede"), ("UserPromptSubmit", None, "fine"), ("Stop", None, "fine")]),
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stato {
    Spento,
    Acceso,
    /// Il suo file c'è ma non si capisce: non lo si tocca
    Illeggibile,
}

fn variabile(nome: &str) -> Option<PathBuf> {
    std::env::var_os(nome).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Strumento {
    fn casa(&self) -> Option<PathBuf> {
        match variabile(self.variabile).filter(|_| !self.variabile.is_empty()) {
            // Quella di XDG contiene le cartelle di tutti
            Some(d) if self.variabile == "XDG_CONFIG_HOME" => Some(d.join(self.chiave)),
            Some(d) => Some(d),
            None => Some(variabile("USERPROFILE")?.join(self.cartella)),
        }
    }

    pub fn presente(&self) -> bool {
        self.casa().is_some_and(|d| d.is_dir())
    }

    pub fn stato(&self) -> Stato {
        let Some(p) = self.casa().map(|d| d.join(self.file)) else { return Stato::Spento };
        let Ok(byte) = std::fs::read(&p) else { return if p.exists() { Stato::Illeggibile } else { Stato::Spento } };
        match self.modo {
            Modo::Voci(..) => match leggi_json(&byte) {
                Some(v) if ha_voci(&v, self.chiave) => Stato::Acceso,
                Some(_) => Stato::Spento,
                None => Stato::Illeggibile,
            },
            _ => Stato::Acceso,
        }
    }

    /// Accende o spegne il collegamento. In caso di dubbio lascia tutto com'è e dice di no.
    pub fn collega(&self, si: bool, cfg: &AppConfig) -> bool {
        if si && provvisorio() {
            return false;
        }
        let (Some(casa), Some(exe)) = (self.casa().filter(|d| d.is_dir()), questo_programma()) else { return false };
        self.scrivi(&casa.join(self.file), &exe, si, cfg).is_some()
    }

    /// Il file tutto nostro si chiamava come il programma di prima: chi l'aveva collegato resta collegato, a Island.
    fn eredita(&self, casa: &Path, exe: &str, cfg: &AppConfig) {
        let vecchio = casa.join(self.file.replace("island-notch", "liquidnotch"));
        if vecchio.ends_with(self.file) {
            return;
        }
        let suo = std::fs::read_to_string(&vecchio).is_ok_and(|t| t.contains(OPZIONE) && t.contains(self.chiave));
        if suo && self.scrivi(&casa.join(self.file), exe, true, cfg).is_some() {
            let _ = std::fs::remove_file(vecchio);
        }
    }

    fn scrivi(&self, p: &Path, exe: &str, si: bool, cfg: &AppConfig) -> Option<()> {
        let codex = cfg.rispondi_codex;
        match self.modo {
            Modo::Voci(forma, eventi) => {
                let prima = match std::fs::read(p) {
                    Ok(b) => Some(b),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(_) => return None,
                };
                let mut v = match &prima {
                    Some(b) => leggi_json(b)?,
                    None => json!({}),
                };
                let originale = v.clone();
                togli_voci(&mut v, self.chiave);
                if si {
                    metti_voci(&mut v, eventi, |dico| gancio_per(forma, self.chiave, exe, if codex && self.chiave == "codex" && dico == "chiede" { ASPETTA } else { dico }))?;
                }
                if v == originale {
                    return Some(());
                }
                if prima.is_some() && !ha_voci(&originale, self.chiave) {
                    // Una copia di com'era prima di metterci mano
                    std::fs::copy(p, accanto(p, "before-island")).ok()?;
                }
                sostituisci(p, serde_json::to_string_pretty(&v).ok()? + "\n")
            }
            Modo::Ganci(eventi) if si => {
                let mut ganci = Map::new();
                for (nome, filtro, dico) in eventi {
                    let mut g = json!({ "type": "command", "exec": exe, "args": [OPZIONE, self.chiave, dico], "timeoutSec": 10 });
                    if let Some(f) = filtro {
                        g["matcher"] = json!(f);
                    }
                    ganci.insert((*nome).into(), json!([g]));
                }
                if self.chiave == "copilot" && cfg.chiedono && cfg.rispondi && cfg.rispondi_copilot {
                    if let Some(g) = permesso_copilot(exe) {
                        ganci.insert("permissionRequest".into(), json!([g]));
                    }
                }
                sostituisci(p, serde_json::to_string_pretty(&json!({ "version": 1, "hooks": ganci })).ok()? + "\n")
            }
            Modo::Plugin if si => {
                let js = include_str!("../risorse/attese.js").replace("\"@EXE@\"", &json!(exe).to_string()).replace("@AGENTE@", self.chiave);
                sostituisci(p, js)
            }
            _ => match std::fs::remove_file(p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => None,
                _ => Some(()),
            },
        }
    }
}

/// Copilot nega lo strumento se il gancio del permesso fallisce, anche quando il programma non c'è più: lo avvia
/// cmd, che se manca non fa niente e che finisce sempre bene. None se cmd leggerebbe il percorso a modo suo.
fn permesso_copilot(exe: &str) -> Option<Value> {
    if exe.contains('%') || !exe.contains(' ') && exe.contains(['&', '^', '(', ')', ',', ';', '=']) {
        return None;
    }
    let cmd = format!(r"{}\System32\cmd.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    let args = ["/d", "/c", "if", "exist", exe, exe, OPZIONE, "copilot", ASPETTA, "&", "exit", "/b", "0"];
    Some(json!({ "type": "command", "exec": cmd, "args": args, "timeoutSec": PAZIENZA_COPILOT.as_secs() + 20 }))
}

fn questo_programma() -> Option<String> {
    Some(crate::pacchetto::programma()?.to_str()?.trim_start_matches(r"\\?\").to_string())
}

/// Avviato da dentro uno zip, o da un'altra cartella temporanea: fra poco il programma non c'è più.
pub fn provvisorio() -> bool {
    !crate::pacchetto::impacchettato() && std::env::current_exe().is_ok_and(|e| sta_in(&e, &std::env::temp_dir()))
}

fn sta_in(p: &Path, cartella: &Path) -> bool {
    // La cartella temporanea può arrivare coi nomi corti: si confrontano quelli veri
    let vero = |x: &Path| std::fs::canonicalize(x).unwrap_or_else(|_| x.into()).to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
    vero(p).starts_with(&format!("{}\\", vero(cartella).trim_end_matches('\\')))
}

fn leggi_json(byte: &[u8]) -> Option<Value> {
    let s = std::str::from_utf8(byte).ok()?.trim_start_matches('\u{feff}');
    if s.trim().is_empty() {
        return Some(json!({}));
    }
    serde_json::from_str::<Value>(s).ok().filter(|v| v.is_object())
}

fn accanto(p: &Path, coda: &str) -> PathBuf {
    let mut n = p.file_name().unwrap_or_default().to_os_string();
    n.push(".");
    n.push(coda);
    p.with_file_name(n)
}

/// Il file cambia tutto insieme o non cambia.
fn sostituisci(p: &Path, testo: String) -> Option<()> {
    // Chi tiene le impostazioni altrove, con un collegamento, non deve perderlo
    let vero = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    std::fs::create_dir_all(vero.parent()?).ok()?;
    if std::fs::read(&vero).is_ok_and(|b| b == testo.as_bytes()) {
        return Some(());
    }
    let tmp = accanto(&vero, "island-tmp");
    let fatto = std::fs::write(&tmp, &testo).and_then(|_| std::fs::rename(&tmp, &vero));
    if fatto.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    fatto.ok()
}

/// Una voce per l'agente. Le barre dritte vanno bene a Windows e a qualunque shell.
fn gancio_per(forma: Forma, chiave: &str, exe: &str, dico: &str) -> Value {
    match forma {
        Forma::Diretta => {
            let mut g = json!({ "type": "command", "command": exe.replace('\\', "/"), "args": [OPZIONE, chiave, dico] });
            match (chiave, dico) {
                // Questo può restare in attesa della risposta: Claude Code intanto mostra la domanda lo stesso
                ("claude", ASPETTA) => g["timeout"] = json!(PAZIENZA),
                ("claude", _) => g["async"] = json!(true),
                _ => {}
            }
            g
        }
        Forma::Riga => json!({ "type": "command", "command": format!("cmd /d /c \"{exe}\" {OPZIONE} {chiave} {dico}"), "timeout": if dico == ASPETTA { PAZIENZA_CODEX.as_secs() + 20 } else { 10 } }),
        Forma::PowerShell => {
            json!({ "type": "command", "command": format!("& '{}' {OPZIONE} {chiave} {dico} | Out-Null", exe.replace('\'', "''")) })
        }
    }
}

fn nostro(g: &Value, chiave: &str) -> bool {
    let args = g["args"].as_array().is_some_and(|a| a.len() == 3 && a[0] == OPZIONE && a[1] == chiave);
    args || g["command"].as_str().is_some_and(|c| c.contains(&format!(" {OPZIONE} {chiave} ")))
}

fn ha_voci(v: &Value, chiave: &str) -> bool {
    v["hooks"].as_object().is_some_and(|h| {
        h.values().filter_map(Value::as_array).flatten().filter_map(|g| g["hooks"].as_array()).flatten().any(|g| nostro(g, chiave))
    })
}

/// Toglie le nostre voci, e i contenitori che restano vuoti per averle tolte.
fn togli_voci(v: &mut Value, chiave: &str) {
    if !ha_voci(v, chiave) {
        return;
    }
    let Some(h) = v["hooks"].as_object_mut() else { return };
    h.retain(|_, gruppi| {
        let Some(gruppi) = gruppi.as_array_mut() else { return true };
        let prima = gruppi.len();
        gruppi.retain_mut(|g| {
            let Some(l) = g.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let n = l.len();
            l.retain(|x| !nostro(x, chiave));
            l.len() == n || !l.is_empty()
        });
        gruppi.len() == prima || !gruppi.is_empty()
    });
    if h.is_empty() {
        if let Some(o) = v.as_object_mut() {
            o.remove("hooks");
        }
    }
}

fn metti_voci(v: &mut Value, eventi: &[(&str, Option<&str>, &str)], gancio: impl Fn(&str) -> Value) -> Option<()> {
    let h = v.as_object_mut()?.entry("hooks").or_insert_with(|| json!({})).as_object_mut()?;
    for (nome, filtro, dico) in eventi {
        let mut gruppo = json!({ "hooks": [gancio(dico)] });
        if let Some(f) = filtro {
            gruppo["matcher"] = json!(f);
        }
        h.entry(*nome).or_insert_with(|| json!([])).as_array_mut()?.push(gruppo);
    }
    Some(())
}

/// Il programma è stato spostato: chi era collegato deve trovarlo dov'è adesso.
/// Lo stesso quando cambia come ci si deve collegare.
pub fn aggiorna_percorsi(cfg: &AppConfig) {
    let Some(exe) = questo_programma().filter(|_| !provvisorio()) else { return };
    for s in &STRUMENTI {
        let Some(casa) = s.casa().filter(|d| d.is_dir()) else { continue };
        s.eredita(&casa, &exe, cfg);
        if s.stato() == Stato::Acceso {
            s.collega(true, cfg);
        }
    }
}

// ── Dalla parte dell'agente ──────────────────────────────────────────────────

/// Per quanti secondi si può aspettare una risposta: mezza giornata.
const PAZIENZA: u32 = 43_200;
/// Codex intanto non chiede da nessun'altra parte. Dopo mezzo minuto dice al modello che il comando è ancora fermo, e
/// quello può chiudere il giro: prima di allora deve tornare a chiedere da sé.
const PAZIENZA_CODEX: Duration = Duration::from_secs(25);
/// Anche Copilot CLI intanto non mostra la sua richiesta: dopo un minuto, la si fa lì.
const PAZIENZA_COPILOT: Duration = Duration::from_secs(60);

/// Il biglietto lasciato da un agente che aspetta.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Biglietto {
    agente: String,
    cartella: String,
    diario: Option<PathBuf>,
    /// L'agente, e quando è partito: i numeri dei processi si riusano. 0 se non si è trovato
    pid: u32,
    nato: u64,
    /// Millisecondi dal 1970
    inizio: u64,
    /// Se non è in un terminale ma nell'app di Codex: il collegamento che apre proprio quella chat
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chat: Option<String>,
    /// La conversazione di T3 Code, se l'agente lo usa lui
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
    /// Il gancio che aspetta la risposta, e quando è partito
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ascolta: Option<(u32, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chiede: Option<Richiesta>,
}

fn cassetta() -> Option<PathBuf> {
    Some(crate::pacchetto::dati()?.join("attese"))
}

/// Chiamato da un agente? Allora si fa quello che chiede e il notch non si apre.
pub fn chiamato() -> bool {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [OPZIONE, agente, dico] => {
            let _ = gancio(agente, dico, &da_stdin(Duration::from_millis(1500)));
            true
        }
        [OPZIONE, ..] => true,
        // Le versioni vecchie di Claude Code non passano le opzioni: si riconoscono da quello che scrivono
        [] if unsafe { GetStdHandle(STD_INPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && GetFileType(h) == FILE_TYPE_PIPE) } => {
            let v = da_stdin(Duration::from_millis(400));
            let Some(evento) = v["hook_event_name"].as_str() else { return false };
            let _ = gancio("claude", if evento == "PermissionRequest" { "chiede" } else { "fine" }, &v);
            true
        }
        _ => false,
    }
}

/// Quello che racconta l'agente. Se non chiude mai, non si resta qui ad aspettarlo.
fn da_stdin(quanto: Duration) -> Value {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = std::io::stdin().lock().take(32 << 20).read_to_end(&mut b);
        let _ = tx.send(serde_json::from_slice(&b).unwrap_or(Value::Null));
    });
    rx.recv_timeout(quanto).unwrap_or(Value::Null)
}

/// Il terminale dentro T3 Code si firma e toglie le variabili `T3CODE_`: chi gira lì T3 non lo segue, quindi è affar nostro.
fn dal_terminale_di_t3(ambiente: impl Fn(&str) -> Option<String>) -> bool {
    ambiente("TERM_PROGRAM").as_deref() == Some("t3code") && ambiente("T3CODE_THREAD_ID").is_none()
}

fn gancio(agente: &str, dico: &str, v: &Value) -> Option<()> {
    let s = STRUMENTI.iter().find(|s| s.chiave == agente)?;
    let campo = |nomi: &[&str]| nomi.iter().find_map(|n| v[*n].as_str()).filter(|x| !x.is_empty()).map(String::from);
    let ambiente = |n: &str| std::env::var(n).ok().filter(|x| !x.is_empty());
    let sessione = campo(&["session_id", "sessionId"]).or_else(|| ambiente("GEMINI_SESSION_ID").filter(|_| agente == "gemini")).unwrap_or_default();
    let sotto = campo(&["agent_id"]).unwrap_or_default();
    let dir = cassetta()?;
    let sua = format!("{agente}-{:016x}", impronta(&format!("{sessione}|{sotto}")));
    if dico != "chiede" && dico != ASPETTA {
        for (p, _) in leggi_cassetta(&dir).iter().filter(|(p, _)| p.file_stem().is_some_and(|n| n.to_string_lossy().starts_with(&sua))) {
            let _ = std::fs::remove_file(p);
        }
        return Some(());
    }
    let cfg = crate::monitors::config::load_config();
    crate::lingua::imposta(cfg.lingua);
    let chiede = Richiesta::dal_gancio(v).filter(|_| cfg.chiedono);
    let resta = dico == ASPETTA && cfg.rispondi && chiede.is_some() && match agente {
        "claude" => true,
        "codex" => cfg.rispondi_codex,
        "copilot" => cfg.rispondi_copilot,
        _ => false,
    };
    let ospite = ambiente("CLAUDE_CODE_ENTRYPOINT").unwrap_or_default();
    let proc = Processi::adesso();
    let antenati = proc.antenati(std::process::id());
    // T3 Code usa gli stessi agenti, e le sue attese il notch le conosce già: da qui passa solo la risposta
    let mut thread = None;
    if !dal_terminale_di_t3(ambiente) && crate::t3::motore().is_some_and(|m| antenati.contains(&m)) {
        thread = Some(ambiente("T3CODE_THREAD_ID").filter(|_| resta && cfg.t3 && ospite == "t3-code")?);
    }
    // Se nessuno può vedere la domanda (`claude -p`) l'agente resterebbe fermo ad aspettare il gancio
    let pid = antenati.iter().copied().find(|p| proc.nome(*p).is_some_and(|n| !e_shell(n))).unwrap_or(0);
    // Codex e Copilot tacciono finché il gancio non finisce: chi li sta guardando deve trovare la loro richiesta,
    // non un programma fermo
    let pazienza = match agente {
        "codex" => Some(PAZIENZA_CODEX),
        "copilot" => Some(PAZIENZA_COPILOT),
        _ => None,
    };
    let finestra = finestra_di(&proc, pid).filter(|_| pazienza.is_some());
    let da = Instant::now();
    let lascia = || pazienza.is_some_and(|p| da.elapsed() > p || !notch_aperto()
        || finestra.is_none_or(|h| h == unsafe { GetForegroundWindow() } && davanti(&proc, pid)));
    let diario = diario(s, &sessione, &sotto, campo(&["transcript_path"]));
    let mut resta = resta && if pazienza.is_some() { !lascia() } else { thread.is_some() || matches!(ospite.as_str(), "cli" | "claude-vscode") };
    if agente == "copilot" && dico == ASPETTA {
        if resta {
            let avvio: Vec<String> = antenati.iter().filter(|p| proc.nome(**p).is_some_and(|n| n == "copilot.exe" || n == "node.exe"))
                .filter_map(|p| crate::copilot::riga_di_comando(*p)).collect();
            resta = !crate::copilot::fa_da_se(v, diario.as_deref(), s.casa().as_deref(), &avvio);
        }
        // Quando mostra la sua richiesta avvisa da sé: qui si lascia un biglietto solo per rispondere
        if !resta {
            return Some(());
        }
    }
    let b = Biglietto {
        agente: agente.into(),
        cartella: campo(&["cwd"]).or_else(|| ambiente("GEMINI_CWD")).unwrap_or_default(),
        diario,
        pid,
        nato: nascita(pid).unwrap_or(0),
        inizio: adesso_ms(),
        chat: antenati.iter().filter_map(|p| proc.nome(*p)).any(|n| n == APP_CODEX).then(|| chat_codex(agente, &sessione)).flatten(),
        thread,
        ascolta: Some(std::process::id()).filter(|_| resta).and_then(|io| Some((io, nascita(io)?))),
        chiede,
    };
    // Chi aspetta la risposta ha un biglietto per ogni richiesta: può farne due insieme
    let cosa = if v["toolInput"].is_null() { &v["tool_input"] } else { &v["toolInput"] };
    let p = dir.join(if resta { format!("{sua}-{:08x}.json", impronta(&cosa.to_string()) as u32) } else { format!("{sua}.json") });
    std::fs::create_dir_all(&dir).ok()?;
    // Lo stesso gancio può essere scritto due volte, per tutti e per un progetto: ascolta il primo
    let gia = std::fs::read(&p).ok().and_then(|t| serde_json::from_slice::<Biglietto>(&t).ok()).and_then(|x| x.ascolta);
    if gia.is_some_and(|(p, n)| nascita(p) == Some(n)) {
        return None;
    }
    // Il suo numero nel nome: due agenti possono scrivere insieme
    let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string(&b).ok()?).ok()?;
    std::fs::rename(&tmp, &p).ok()?;
    if resta {
        let detto = attendi(&p, &b, lascia)?;
        println!("{}", crate::richiesta::risposta(v, &detto)?);
    }
    Some(())
}

/// Dove il notch scrive la risposta a un biglietto.
fn posto_risposta(p: &Path) -> PathBuf {
    p.with_extension("risposta")
}

/// Senza il notch aperto nessuno può premere niente.
fn notch_aperto() -> bool {
    unsafe { FindWindowW(w!("IslandNotchWindowClass"), None).is_ok() }
}

/// Aspetta il pulsante premuto sul notch. Se il biglietto sparisce hanno risposto altrove: non c'è niente da dire.
/// Quando `lascia` dice di sì smette, ma l'attesa resta: la domanda la fa l'agente da lui.
fn attendi(p: &Path, b: &Biglietto, lascia: impl Fn() -> bool) -> Option<String> {
    let r = posto_risposta(p);
    loop {
        std::thread::sleep(Duration::from_millis(120));
        let mio = std::fs::read(p).ok().and_then(|t| serde_json::from_slice::<Biglietto>(&t).ok()).is_some_and(|x| x == *b);
        if !mio {
            return None;
        }
        if let Ok(t) = std::fs::read_to_string(&r) {
            let _ = std::fs::remove_file(p);
            let _ = std::fs::remove_file(&r);
            // Vale solo se è per questa richiesta e non per una di prima
            return t.split_once(' ').filter(|(i, _)| *i == b.inizio.to_string()).map(|(_, d)| d.to_string());
        }
        if b.pid != 0 && nascita(b.pid) != Some(b.nato) {
            let _ = std::fs::remove_file(p);
            return None;
        }
        if lascia() {
            // Copilot segnala la sua richiesta da sé quando la mostra, e per quello che fa senza chiedere non ce n'è
            if b.agente == "copilot" {
                let _ = std::fs::remove_file(p);
                return None;
            }
            let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
            std::fs::write(&tmp, serde_json::to_string(&Biglietto { ascolta: None, ..b.clone() }).ok()?).ok()?;
            std::fs::rename(&tmp, p).ok()?;
            return None;
        }
    }
}

/// L'app di Codex, che si chiama come ChatGPT da quando sono una cosa sola.
const APP_CODEX: &str = "chatgpt.exe";

fn chat_codex(agente: &str, sessione: &str) -> Option<String> {
    let id = !sessione.is_empty() && sessione.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (agente == "codex" && id).then(|| format!("codex://threads/{sessione}"))
}

/// Dove l'agente scrive quello che succede in quella sessione.
fn diario(s: &Strumento, sessione: &str, sotto: &str, detto: Option<String>) -> Option<PathBuf> {
    let semplice = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    match s.chiave {
        // Un aiutante di Claude Code ne ha uno suo
        "claude" if semplice(sotto) => Some(PathBuf::from(detto?).with_extension("").join("subagents").join(format!("agent-{sotto}.jsonl"))),
        "copilot" if semplice(sessione) => Some(s.casa()?.join("session-state").join(sessione).join("events.jsonl")),
        _ => detto.map(PathBuf::from),
    }
}

fn impronta(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn adesso_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

// ── Processi ─────────────────────────────────────────────────────────────────

struct Processi(HashMap<u32, (u32, String)>);

impl Processi {
    fn adesso() -> Self {
        let mut m = HashMap::new();
        unsafe {
            if let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                let mut c = Process32FirstW(h, &mut e).is_ok();
                while c {
                    let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                    m.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
                    c = Process32NextW(h, &mut e).is_ok();
                }
                let _ = CloseHandle(h);
            }
        }
        Self(m)
    }

    fn nome(&self, pid: u32) -> Option<&str> {
        self.0.get(&pid).map(|p| p.1.as_str())
    }

    /// Chi ha avviato chi, dal più vicino. Un padre nato dopo il figlio è un altro processo con lo stesso numero.
    fn antenati(&self, pid: u32) -> Vec<u32> {
        let (mut v, mut p) = (Vec::new(), pid);
        while let Some((padre, _)) = self.0.get(&p) {
            let giovane = matches!((nascita(*padre), nascita(p)), (Some(a), Some(b)) if a > b);
            if *padre == 0 || v.contains(padre) || !self.0.contains_key(padre) || giovane {
                break;
            }
            v.push(*padre);
            p = *padre;
        }
        v
    }

    fn figli(&self, pid: u32) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().filter(move |(_, (p, n))| *p == pid && n != "conhost.exe").map(|(f, _)| *f)
    }
}

fn e_shell(nome: &str) -> bool {
    ["cmd.exe", "powershell.exe", "pwsh.exe", "bash.exe", "sh.exe", "conhost.exe"].contains(&nome)
}

/// Quando è partito un processo, se è ancora vivo.
fn nascita(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = <(FILETIME, FILETIME, FILETIME, FILETIME)>::default();
        let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok();
        let _ = CloseHandle(h);
        // Chi è finito ma non ancora dimenticato ha un'ora di uscita
        (ok && e.dwHighDateTime == 0).then_some(((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64)
    }
}

/// L'ora di Windows (decimi di microsecondo dal 1601) in millisecondi dal 1970.
fn in_ms(t: u64) -> u64 {
    (t / 10_000).saturating_sub(11_644_473_600_000)
}

// ── Dalla parte del notch ────────────────────────────────────────────────────

/// Prima di questo il diario può ancora muoversi per conto suo: ci sta finendo la domanda.
const ASSESTA: u64 = 1500;
/// Un comando che dura almeno tanto vuol dire che l'agente ha ripreso. Suoni e notifiche durano meno.
const RIPRESO: Duration = Duration::from_secs(4);

#[derive(Default)]
struct Ricordo {
    base: Option<u64>,
    figli: HashMap<u32, Instant>,
    /// L'ultima volta che T3 Code ha detto che aspettava
    in_t3: Option<Instant>,
}

/// T3 Code può dirlo qualche giro dopo: quando chiede e quando il notch si è appena riavviato.
const TREGUA: Duration = Duration::from_millis(if cfg!(test) { 60 } else { 5000 });

impl Ricordo {
    /// Il diario è cresciuto da quando ha finito di scrivere la domanda?
    fn mosso(&mut self, eta: u64, dim: Option<u64>) -> bool {
        match (self.base, dim) {
            (Some(b), Some(d)) => d != b,
            (None, Some(d)) if eta >= ASSESTA => {
                self.base = Some(d);
                false
            }
            _ => false,
        }
    }

    /// Codex scrive anche mentre aspetta: ogni mezzo minuto si segna che il comando non è ancora finito e ci riprova.
    /// Conta solo una riga che dice com'è andata.
    fn mosso_codex(&mut self, eta: u64, diario: &Path) -> bool {
        let dim = std::fs::metadata(diario).ok().map(|m| m.len());
        if !self.mosso(eta, dim) {
            return false;
        }
        let (Some(da), Some(a)) = (self.base, dim) else { return true };
        if a < da || a - da > 8 << 20 {
            return true;
        }
        let Ok(mut f) = std::fs::File::open(diario) else { return false };
        let mut nuove = Vec::new();
        if f.seek(SeekFrom::Start(da)).is_err() || f.take(a - da).read_to_end(&mut nuove).is_err() {
            return false;
        }
        // L'ultima riga può essere a metà
        nuove.truncate(nuove.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1));
        self.base = Some(da + nuove.len() as u64);
        nuove.split(|c| *c == b'\n').filter_map(|r| serde_json::from_slice::<Value>(r).ok()).any(|v| dice_com_e_andata(&v))
    }

    /// `nuovi`: i processi avviati dall'agente dopo la domanda.
    fn riparte(&mut self, nuovi: &[u32], ora: Instant) -> bool {
        self.figli.retain(|p, _| nuovi.contains(p));
        nuovi.iter().any(|p| ora.duration_since(*self.figli.entry(*p).or_insert(ora)) >= RIPRESO)
    }
}

/// Il risultato di un comando, oppure un giro finito, interrotto o cominciato da capo.
fn dice_com_e_andata(v: &Value) -> bool {
    let p = &v["payload"];
    match p["type"].as_str().unwrap_or_default() {
        t if t.ends_with("_output") => !p["output"].to_string().contains("Script running with cell ID"),
        "message" => p["role"] == "user",
        t => ["task_complete", "turn_complete", "turn_aborted", "task_started", "turn_started", "user_message"].contains(&t),
    }
}

fn leggi_cassetta(d: &Path) -> Vec<(PathBuf, Biglietto)> {
    let mut v: Vec<(PathBuf, Biglietto)> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| Some((p.clone(), serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?)))
        .collect();
    v.sort_by_key(|(_, b)| b.inizio);
    v
}

fn finita(b: &Biglietto, r: &mut Ricordo, proc: &Processi, ora_ms: u64) -> bool {
    let eta = ora_ms.saturating_sub(b.inizio);
    if b.pid == 0 {
        if eta > 3_600_000 {
            return true;
        }
    } else if nascita(b.pid) != Some(b.nato) {
        return true;
    }
    if b.agente == "codex" {
        // Finché il gancio ascolta Codex sta fermo lì ad aspettarlo
        if b.ascolta.is_some_and(|(p, n)| nascita(p) == Some(n)) {
            return false;
        }
        if b.diario.as_ref().is_some_and(|p| r.mosso_codex(eta, p)) {
            return true;
        }
    } else if b.agente == "copilot" && b.ascolta.is_some() {
        // Anche Copilot sta fermo finché il gancio ascolta, e il gancio si porta via il biglietto: se è rimasto
        // senza, l'hanno chiuso
        return b.ascolta.is_some_and(|(p, n)| nascita(p) != Some(n));
    } else if r.mosso(eta, b.diario.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len())) {
        return true;
    }
    let nuovi: Vec<u32> = proc.figli(b.pid).filter(|_| b.pid != 0).filter(|f| nascita(*f).is_some_and(|n| in_ms(n) > b.inizio + 1000)).collect();
    // Questi dicono da soli quando si risponde; nell'app di Codex il comando può essere di un'altra chat
    !matches!(b.agente.as_str(), "opencode" | "kilo") && b.chat.is_none() && r.riparte(&nuovi, Instant::now())
}

fn filo(p: &Path, b: &Biglietto) -> String {
    format!("{PREFISSO}{}:{}", p.file_stem().unwrap_or_default().to_string_lossy(), b.inizio)
}

fn nome(agente: &str) -> &'static str {
    STRUMENTI.iter().find(|s| s.chiave == agente).map_or("", |s| s.nome)
}

fn titolo(b: &Biglietto) -> String {
    let nome = nome(&b.agente);
    match b.cartella.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next() {
        Some(c) if !c.is_empty() => format!("{nome} · {c}"),
        _ => nome.to_string(),
    }
}

/// Quando il titolo non ci sta, conta di più quale progetto aspetta: chi è l'agente si può lasciare fuori.
pub fn in_breve(titolo: &str) -> &str {
    titolo.split_once(" · ").map_or(titolo, |(_, cartella)| cartella)
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        aggiorna_percorsi(&data.lock().map(|g| g.config.clone()).unwrap_or_default());
        let Some(dir) = cassetta() else { return };
        let mut ricordi = HashMap::new();
        let mut antigravity = Antigravity::default();
        loop {
            std::thread::sleep(Duration::from_millis(900));
            giro(&data, &dir, &mut ricordi, davanti);
            antigravity.giro(&data);
        }
    });
}

/// Legge i biglietti, butta quelli a cui si è risposto e mostra gli altri.
fn giro(data: &SharedData, dir: &Path, ricordi: &mut HashMap<String, Ricordo>, davanti: fn(&Processi, u32) -> bool) {
    let biglietti = leggi_cassetta(dir);
    let (in_t3, niente) = data.lock().map(|g| {
        (g.t3.iter().filter(|l| l.aspetta && !e_di_qui(&l.thread)).map(|l| l.thread.clone()).collect::<Vec<_>>(), g.richieste.is_empty())
    }).unwrap_or_default();
    if biglietti.is_empty() && ricordi.is_empty() && niente {
        return;
    }
    let (proc, ora) = (Processi::adesso(), adesso_ms());
    let (mut lavori, mut richieste, mut nuove, mut di_t3) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (p, b) in &biglietti {
        let f = filo(p, b);
        let vivo = b.ascolta.is_some_and(|(p, n)| nascita(p) == Some(n));
        if posto_risposta(p).exists() {
            if vivo {
                // La risposta è data: il gancio sta per portarla via
                continue;
            }
            let _ = std::fs::remove_file(posto_risposta(p));
        }
        let ascolta = vivo.then(|| std::sync::Arc::from(f.as_str()));
        let mut chiede = |thread: &str| if let Some(r) = &b.chiede {
            richieste.push((std::sync::Arc::from(thread), std::sync::Arc::new(Richiesta { ascolta: ascolta.clone(), ..r.clone() })));
        };
        if let Some(t) = &b.thread {
            // Che aspetta lo dice T3 Code: il biglietto serve solo per rispondere
            let visto = ricordi.entry(f.clone()).or_default().in_t3.get_or_insert_with(Instant::now);
            if in_t3.iter().any(|x| **x == **t) {
                *visto = Instant::now();
            }
            if vivo && visto.elapsed() < TREGUA {
                chiede(t);
                di_t3.push(f);
            } else {
                let _ = std::fs::remove_file(p);
            }
            continue;
        }
        let nuovo = !ricordi.contains_key(&f);
        if finita(b, ricordi.entry(f.clone()).or_default(), &proc, ora) {
            // Nel frattempo può averne lasciato uno nuovo
            if leggi_cassetta(dir).iter().any(|(q, n)| q == p && n == b) {
                let _ = std::fs::remove_file(p);
            }
            continue;
        }
        let l = Lavoro { thread: f.as_str().into(), titolo: titolo(b).into(), chi: nome(&b.agente).into(), inizio: (b.inizio / 1000) as i64, aspetta: true };
        // Chi ha quel terminale davanti lo vede già da sé
        if nuovo && ora.saturating_sub(b.inizio) < 60_000 && !davanti(&proc, b.pid) {
            nuove.push(l.clone());
        }
        chiede(&f);
        lavori.push(l);
    }
    ricordi.retain(|f, _| di_t3.contains(f) || lavori.iter().any(|l| *l.thread == **f));
    crate::t3::pubblica(data, lavori, |t| e_di_qui(t) && !t.starts_with(ANTIGRAVITY));
    let cambiate = data.lock().is_ok_and(|mut g| {
        // Nel frattempo può essere stato premuto un pulsante
        richieste.retain(|(_, r): &crate::t3::Chiesta| r.ascolta.as_ref().is_none_or(|a| !risposto(dir, a)));
        let c = g.richieste != richieste;
        g.richieste = richieste;
        c
    });
    if cambiate {
        crate::sveglia();
    }
    // Per ultimo: un avviso di chi non risulta ancora in attesa si butta via
    for l in nuove {
        annuncia(data, Tipo::T3Aspetta, &*l.titolo, tr("Aspetta una tua risposta"), l.thread.to_string());
    }
}

/// Da come si chiama l'attesa al suo biglietto, e a quando è cominciata.
fn biglietto_di(dir: &Path, ascolta: &str) -> Option<(PathBuf, String)> {
    let (nome, inizio) = ascolta.strip_prefix(PREFISSO)?.rsplit_once(':')?;
    Some((dir.join(format!("{nome}.json")), inizio.into()))
}

fn risposto(dir: &Path, ascolta: &str) -> bool {
    biglietto_di(dir, ascolta).is_some_and(|(p, _)| posto_risposta(&p).exists())
}

/// Le conversazioni di T3 Code a cui si è appena risposto: finché lui non lo scrive risulterebbero ancora ferme.
static RISPOSTE: std::sync::Mutex<Vec<(std::sync::Arc<str>, Instant)>> = std::sync::Mutex::new(Vec::new());

pub fn appena_risposto(thread: &str) -> bool {
    RISPOSTE.lock().is_ok_and(|mut r| {
        r.retain(|x| x.1.elapsed() < Duration::from_millis(2500));
        r.iter().any(|x| *x.0 == *thread)
    })
}

/// Un pulsante premuto: la risposta va al gancio che la aspetta, e la riga può andare via.
pub fn rispondi(thread: &str, ascolta: &str, detto: &str, data: &SharedData) {
    if let Some(dir) = cassetta() {
        rispondi_in(&dir, thread, ascolta, detto, data);
    }
    crate::sveglia();
}

fn rispondi_in(dir: &Path, thread: &str, ascolta: &str, detto: &str, data: &SharedData) -> Option<()> {
    let (p, inizio) = biglietto_di(dir, ascolta)?;
    let r = posto_risposta(&p);
    let tmp = r.with_extension("risposta-tmp");
    std::fs::write(&tmp, format!("{inizio} {detto}")).ok()?;
    std::fs::rename(&tmp, &r).ok()?;
    let mut g = data.lock().ok()?;
    g.richieste.retain(|(_, r)| r.ascolta.as_deref() != Some(ascolta));
    // La stessa conversazione può averne fatta un'altra: allora aspetta ancora
    if !g.richieste.iter().any(|(t, _)| **t == *thread) {
        if e_di_qui(thread) {
            g.t3.retain(|l| *l.thread != *thread);
        } else {
            g.t3.iter_mut().filter(|l| *l.thread == *thread).for_each(|l| l.aspetta = false);
            RISPOSTE.lock().ok()?.push((thread.into(), Instant::now()));
        }
    }
    Some(())
}

// ── Antigravity ──────────────────────────────────────────────────────────────

/// Così cominciano le sue attese: dopo ci sono il processo, quando è nato e da quando aspetta.
const ANTIGRAVITY: &str = "cli:agy-";

/// Antigravity non sa avviare un programma quando chiede un permesso, ma lo scrive nel titolo del suo terminale.
/// Basta leggerlo: nelle sue impostazioni non si tocca niente.
#[derive(Default)]
struct Antigravity {
    giri: u32,
    aperti: Vec<(u32, u64)>,
    /// Processo, sua nascita, attesa
    attese: Vec<(u32, u64, Lavoro)>,
}

pub fn ha_antigravity() -> bool {
    variabile("USERPROFILE").is_some_and(|d| d.join(".gemini").join("antigravity-cli").is_dir())
}

/// "⚑ 1 needs you · Antigravity CLI · Sistema il menu": aspetta, e la conversazione è l'ultima parte.
fn dal_titolo(t: &str) -> Option<String> {
    let mut parti = t.strip_prefix('⚑')?.splitn(3, " · ");
    let quanti = parti.next()?.trim();
    if !quanti.ends_with("need you") && !quanti.ends_with("needs you") {
        return None;
    }
    let conversazione = parti.nth(1).map(str::trim).filter(|c| !c.is_empty());
    Some(conversazione.map_or("Antigravity".into(), |c| format!("Antigravity · {c}")))
}

impl Antigravity {
    fn giro(&mut self, data: &SharedData) {
        let acceso = data.lock().is_ok_and(|g| g.config.antigravity);
        // Cercare i programmi aperti costa più che leggere un titolo: si fa ogni tanto
        if self.giri % 4 == 0 {
            self.aperti = if acceso && ha_antigravity() { aperti(&Processi::adesso()) } else { Vec::new() };
        }
        self.giri = self.giri.wrapping_add(1);
        if self.aperti.is_empty() && self.attese.is_empty() {
            return;
        }
        let visti = self.aperti.iter().filter(|(p, n)| nascita(*p) == Some(*n))
            .filter_map(|&(p, n)| Some((p, n, dal_titolo(&schede::titolo_console(p)?)?))).collect();
        let nuove = self.passa(visti, adesso_ms());
        crate::t3::pubblica(data, self.attese.iter().map(|a| a.2.clone()).collect(), |t| t.starts_with(ANTIGRAVITY));
        for l in nuove {
            if !davanti(&Processi::adesso(), pid_di(&l.thread).unwrap_or(0)) {
                annuncia(data, Tipo::T3Aspetta, &*l.titolo, tr("Aspetta una tua risposta"), l.thread.to_string());
            }
        }
    }

    /// Da chi aspetta adesso alle attese: restituisce quelle appena cominciate.
    fn passa(&mut self, visti: Vec<(u32, u64, String)>, ora: u64) -> Vec<Lavoro> {
        self.attese.retain(|a| visti.iter().any(|v| (v.0, v.1) == (a.0, a.1)));
        let mut nuove = Vec::new();
        for (pid, nato, titolo) in visti {
            match self.attese.iter_mut().find(|a| (a.0, a.1) == (pid, nato)) {
                Some(a) => a.2.titolo = titolo.into(),
                None => {
                    let l = Lavoro { thread: format!("{ANTIGRAVITY}{pid}-{nato}:{ora}").into(), titolo: titolo.into(), chi: "Antigravity".into(), inizio: (ora / 1000) as i64, aspetta: true };
                    nuove.push(l.clone());
                    self.attese.push((pid, nato, l));
                }
            }
        }
        nuove
    }
}

/// Gli Antigravity aperti in un terminale: non quelli usati da T3 Code, né gli aiutanti che uno si avvia da sé.
fn aperti(proc: &Processi) -> Vec<(u32, u64)> {
    let motore = crate::t3::motore();
    proc.0.iter().filter(|(_, (_, n))| n == "agy.exe").filter(|(p, _)| {
        !proc.antenati(**p).iter().any(|a| Some(*a) == motore || proc.nome(*a) == Some("agy.exe"))
    }).filter_map(|(p, _)| Some((*p, nascita(*p)?))).collect()
}

fn pid_di(thread: &str) -> Option<u32> {
    thread.strip_prefix(ANTIGRAVITY)?.split('-').next()?.parse().ok()
}

/// Si sta guardando proprio lui? Nel Terminale di Windows può essere aperta un'altra scheda: nel dubbio no, meglio un
/// avviso in più che uno perso.
fn davanti(proc: &Processi, pid: u32) -> bool {
    finestra_di(proc, pid).is_some_and(|h| {
        h == unsafe { GetForegroundWindow() } && (!schede::e_terminale(h) || schede::titolo_console(pid).is_some_and(|t| t == schede::titolo(h)))
    })
}

pub fn e_di_qui(thread: &str) -> bool {
    thread.starts_with(PREFISSO)
}

/// Ci si accorge da soli di quando ha avuto la risposta? Ce lo dice lui, o il suo diario che riprende a crescere.
fn si_capisce_da_se(b: &Biglietto) -> bool {
    matches!(b.agente.as_str(), "opencode" | "kilo") || b.diario.as_ref().is_some_and(|p| p.is_file())
}

/// Un clic sull'attesa: porta davanti il suo terminale. La luce resta finché non ha la risposta;
/// se non c'è modo di saperlo vale il clic, altrimenti resterebbe accesa per sempre.
pub fn vai(thread: &str, data: &SharedData) {
    if let Some(pid) = pid_di(thread) {
        return mostra(pid);
    }
    let Some(dir) = cassetta() else { return };
    let trovato = leggi_cassetta(&dir).into_iter().find(|(p, b)| filo(p, b) == thread);
    if !trovato.as_ref().is_some_and(|(_, b)| si_capisce_da_se(b)) {
        if let Ok(mut g) = data.lock() {
            g.t3.retain(|l| *l.thread != *thread);
        }
        crate::sveglia();
        if let Some((p, _)) = &trovato {
            let _ = std::fs::remove_file(p);
        }
    }
    let Some((_, b)) = trovato else { return };
    match b.chat.filter(|c| c.starts_with("codex://threads/")) {
        Some(c) => {
            if let Some(h) = finestra_di(&Processi::adesso(), b.pid) {
                porta_davanti(h);
            }
            unsafe {
                let _ = AllowSetForegroundWindow(u32::MAX);
            }
            crate::monitors::shell_open(&c);
        }
        None => mostra(b.pid),
    }
}

/// Porta davanti il terminale di un agente, sulla sua scheda.
fn mostra(pid: u32) {
    let Some(h) = finestra_di(&Processi::adesso(), pid) else { return };
    porta_davanti(h);
    if schede::e_terminale(h) {
        // Per trovare la scheda può volerci un attimo: intanto la finestra c'è
        let questa = h.0 as isize;
        std::thread::spawn(move || {
            if let Some(vera) = schede::scegli(pid).filter(|v| *v != questa) {
                porta_davanti(HWND(vera as *mut _));
            }
        });
    }
}

/// Porta davanti la finestra di un programma già aperto. Chi riceve un collegamento cambia pagina ma spesso resta
/// dietro: il permesso di passare davanti ce l'ha chi ha avuto il clic, cioè il notch.
pub fn porta_davanti_programma(exe: &str) {
    unsafe extern "system" fn ognuna(h: HWND, l: LPARAM) -> BOOL {
        let (exe, trovata) = &mut *(l.0 as *mut (&str, Option<HWND>));
        if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid()) && GetWindowTextLengthW(h) > 0 {
            let mut p = 0;
            GetWindowThreadProcessId(h, Some(&mut p));
            if crate::gioco::percorso_processo(p).is_some_and(|q| q.eq_ignore_ascii_case(exe)) {
                *trovata = Some(h);
                return BOOL(0);
            }
        }
        TRUE
    }
    let mut c: (&str, Option<HWND>) = (exe, None);
    unsafe {
        let _ = EnumWindows(Some(ognuna), LPARAM(&mut c as *mut _ as isize));
    }
    if let Some(h) = c.1 {
        porta_davanti(h);
    }
}

pub fn porta_davanti(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

/// Il Terminale di Windows ha tante schede in una finestra sola, e non dice quale programma sta in quale.
/// Quello che le lega è il titolo: ogni console ha il suo, e la scheda lo ripete.
mod schede {
    use super::*;
    use windows::core::VARIANT;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Console::{AttachConsole, FreeConsole, GetConsoleTitleW, SetConsoleCtrlHandler, SetConsoleTitleW};
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationSelectionItemPattern, TreeScope_Descendants, UIA_ControlTypePropertyId,
        UIA_SelectionItemPatternId, UIA_TabItemControlTypeId,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;

    /// Alla console di un altro ci si attacca uno alla volta.
    static CONSOLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    pub fn e_terminale(h: HWND) -> bool {
        let mut c = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut c) } as usize;
        String::from_utf16_lossy(&c[..n]) == TERMINALE
    }

    pub fn titolo(h: HWND) -> String {
        let mut c = [0u16; 512];
        let n = unsafe { GetWindowTextW(h, &mut c) }.max(0) as usize;
        String::from_utf16_lossy(&c[..n])
    }

    fn nella_console<T>(pid: u32, f: impl FnOnce() -> T) -> Option<T> {
        let _uno = CONSOLE.lock().ok()?;
        unsafe {
            AttachConsole(pid).ok()?;
            // Un Ctrl+C dato lì in questo istante non deve chiudere il notch
            let _ = SetConsoleCtrlHandler(None, true);
            let r = f();
            let _ = FreeConsole();
            let _ = SetConsoleCtrlHandler(None, false);
            Some(r)
        }
    }

    fn leggi() -> String {
        let mut c = [0u16; 512];
        let n = unsafe { GetConsoleTitleW(&mut c) } as usize;
        String::from_utf16_lossy(&c[..n.min(c.len())])
    }

    pub fn titolo_console(pid: u32) -> Option<String> {
        nella_console(pid, leggi).filter(|t| !t.is_empty())
    }

    fn tutte(ui: &IUIAutomation) -> Vec<(isize, String, IUIAutomationElement)> {
        unsafe extern "system" fn ognuna(h: HWND, l: LPARAM) -> BOOL {
            if IsWindowVisible(h).as_bool() && e_terminale(h) {
                (*(l.0 as *mut Vec<HWND>)).push(h);
            }
            TRUE
        }
        let (mut finestre, mut v) = (Vec::<HWND>::new(), Vec::new());
        unsafe {
            let _ = EnumWindows(Some(ognuna), LPARAM(&mut finestre as *mut _ as isize));
            let Ok(e_scheda) = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0)) else { return v };
            for h in finestre {
                let Ok(l) = ui.ElementFromHandle(h).and_then(|e| e.FindAll(TreeScope_Descendants, &e_scheda)) else { continue };
                for i in 0..l.Length().unwrap_or(0) {
                    if let Ok(e) = l.GetElement(i) {
                        v.push((h.0 as isize, e.CurrentName().map(|n| n.to_string()).unwrap_or_default(), e));
                    }
                }
            }
        }
        v
    }

    /// Mostra la scheda in cui gira quel processo e dice in quale finestra sta.
    pub fn scegli(pid: u32) -> Option<isize> {
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let r = (|| {
                let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
                let t = titolo_console(pid)?;
                let mut trovate: Vec<_> = tutte(&ui).into_iter().filter(|s| s.1 == t).collect();
                if trovate.len() != 1 {
                    // Due schede con lo stesso titolo, o un titolo che gira: per un istante gliene si dà uno unico
                    let segno = format!("{t} · {pid}");
                    let w: Vec<u16> = segno.encode_utf16().chain([0]).collect();
                    trovate = nella_console(pid, || {
                        let _ = SetConsoleTitleW(windows::core::PCWSTR(w.as_ptr()));
                        let mut v = Vec::new();
                        for _ in 0..8 {
                            std::thread::sleep(Duration::from_millis(50));
                            v = tutte(&ui).into_iter().filter(|s| s.1 == segno).collect();
                            if !v.is_empty() {
                                break;
                            }
                        }
                        // Se nel frattempo l'agente ne ha scritto uno suo, vale quello
                        if leggi() == segno {
                            let w: Vec<u16> = t.encode_utf16().chain([0]).collect();
                            let _ = SetConsoleTitleW(windows::core::PCWSTR(w.as_ptr()));
                        }
                        v
                    })?;
                }
                let (h, _, e) = trovate.into_iter().next()?;
                e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok()?.Select().ok()?;
                Some(h)
            })();
            if com {
                CoUninitialize();
            }
            r
        }
    }
}

/// La classe delle finestre del Terminale di Windows.
const TERMINALE: &str = "CASCADIA_HOSTING_WINDOW_CLASS";

/// La finestra in cui sta girando un processo: del primo antenato che ne ha una, altrimenti Terminale di Windows.
fn finestra_di(proc: &Processi, pid: u32) -> Option<HWND> {
    if pid == 0 {
        return None;
    }
    unsafe extern "system" fn ognuna(h: HWND, l: LPARAM) -> BOOL {
        let v = &mut *(l.0 as *mut Vec<(HWND, u32, bool)>);
        if IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |o| o.is_invalid()) && GetWindowTextLengthW(h) > 0 {
            let mut p = 0;
            GetWindowThreadProcessId(h, Some(&mut p));
            v.push((h, p, schede::e_terminale(h)));
        }
        TRUE
    }
    let mut v: Vec<(HWND, u32, bool)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(ognuna), LPARAM(&mut v as *mut _ as isize));
    }
    // Il desktop ha avviato tutti, ma non è di nessuno
    std::iter::once(pid).chain(proc.antenati(pid)).take_while(|p| proc.nome(*p) != Some("explorer.exe"))
        .find_map(|p| v.iter().find(|w| w.1 == p))
        .or_else(|| v.iter().find(|w| w.2))
        .map(|w| w.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_terminale_di_t3_non_e_una_sua_chat() {
        let con = |v: &'static [(&str, &str)]| dal_terminale_di_t3(move |n| v.iter().find(|x| x.0 == n).map(|x| x.1.to_string()));
        assert!(con(&[("TERM_PROGRAM", "t3code")]));
        assert!(!con(&[("TERM_PROGRAM", "t3code"), ("T3CODE_THREAD_ID", "a")]));
        assert!(!con(&[("TERM_PROGRAM", "vscode")]) && !con(&[]), "un agente avviato da T3, anche senza numero di chat");
    }

    /// Un clic non spegne la luce, se poi ci si accorge della risposta.
    #[test]
    fn il_clic_vale_solo_se_non_c_e_altro_modo() {
        let b = |agente: &str, diario: Option<PathBuf>| Biglietto { agente: agente.into(), cartella: String::new(), diario, pid: 0, nato: 0, inizio: 0, chat: None, ..Default::default() };
        let vero = std::env::current_exe().unwrap();
        assert!(si_capisce_da_se(&b("claude", Some(vero.clone()))) && si_capisce_da_se(&b("codex", Some(vero))));
        assert!(si_capisce_da_se(&b("opencode", None)) && si_capisce_da_se(&b("kilo", None)));
        assert!(!si_capisce_da_se(&b("gemini", None)) && !si_capisce_da_se(&b("claude", Some("Z:/non/esiste.jsonl".into()))));
    }

    #[test]
    fn antigravity_dice_nel_titolo_quando_aspetta() {
        assert_eq!(dal_titolo("⚑ 1 needs you · Antigravity CLI · Sistema · il menu").as_deref(), Some("Antigravity · Sistema · il menu"));
        assert_eq!(dal_titolo("⚑ 3 need you · Antigravity CLI").as_deref(), Some("Antigravity"));
        assert_eq!(dal_titolo("Antigravity CLI · Sistema il menu"), None);
        assert_eq!(dal_titolo("⚑ altro · Antigravity CLI · x"), None);

        let mut a = Antigravity::default();
        let v = |p: u32, t: &str| (p, 7, t.to_string());
        assert_eq!(a.passa(vec![v(1, "uno")], 5000).len(), 1);
        assert!(a.passa(vec![v(1, "uno, col nome")], 6000).is_empty(), "è la stessa attesa");
        assert_eq!(&*a.attese[0].2.titolo, "uno, col nome");
        let n = a.passa(vec![v(1, "uno"), v(2, "due")], 7000);
        assert_eq!((n.len(), pid_di(&n[0].thread)), (1, Some(2)));
        assert!(a.passa(vec![v(2, "due")], 8000).is_empty() && a.attese.len() == 1);
        assert_eq!(a.passa(vec![v(1, "uno"), v(2, "due")], 9000).len(), 1, "una domanda nuova");
        assert_eq!(pid_di("cli:claude-12:5"), None);
    }

    #[test]
    fn la_chat_dell_app_di_codex_si_apre_col_suo_numero() {
        assert_eq!(chat_codex("codex", "019b-a1").as_deref(), Some("codex://threads/019b-a1"));
        assert_eq!(chat_codex("codex", "a/../b"), None);
        assert_eq!(chat_codex("codex", ""), None);
        assert_eq!(chat_codex("claude", "019b-a1"), None);
    }

    const EXE: &str = r"C:\Program Files\L'app\Island.exe";

    fn cfg() -> AppConfig {
        AppConfig::default()
    }

    fn con_codex(si: bool) -> AppConfig {
        AppConfig { rispondi_codex: si, ..cfg() }
    }

    fn strumento(chiave: &str) -> &'static Strumento {
        STRUMENTI.iter().find(|s| s.chiave == chiave).unwrap()
    }

    fn prova(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("island-attese-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn collegarsi_e_staccarsi_lascia_tutto_com_era() {
        let d = prova("voci");
        let p = d.join("settings.json");
        let suo = "{\n  \"zeta\": 1,\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"suona.exe\"\n          }\n        ]\n      }\n    ]\n  },\n  \"alfa\": \"è\"\n}\n";
        for s in STRUMENTI.iter().filter(|s| matches!(s.modo, Modo::Voci(..))) {
            std::fs::write(&p, suo).unwrap();
            s.scrivi(&p, EXE, true, &cfg()).unwrap();
            let v = leggi_json(&std::fs::read(&p).unwrap()).unwrap();
            assert!(ha_voci(&v, s.chiave), "{}", s.nome);
            assert_eq!(v["hooks"].to_string().matches("suona.exe").count(), 1, "{}", s.nome);
            // Due volte non raddoppia, e con il programma altrove cambia solo il percorso
            let una = std::fs::read(&p).unwrap();
            s.scrivi(&p, EXE, true, &cfg()).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), una);
            s.scrivi(&p, r"D:\qui.exe", true, &cfg()).unwrap();
            let v = leggi_json(&std::fs::read(&p).unwrap()).unwrap();
            assert!(!v.to_string().contains("Program Files") && v.to_string().contains("qui.exe"));
            // Tolto, il file è identico a prima: stesso ordine, stesse voci sue
            s.scrivi(&p, EXE, false, &cfg()).unwrap();
            assert_eq!(std::fs::read_to_string(&p).unwrap(), suo, "{}", s.nome);
            assert_eq!(std::fs::read_to_string(accanto(&p, "before-island")).unwrap(), suo);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn codex_aspetta_solo_se_glielo_si_chiede() {
        let d = prova("codex");
        let p = d.join("hooks.json");
        let leggi = |si| {
            strumento("codex").scrivi(&p, EXE, true, &con_codex(si)).unwrap();
            let v = leggi_json(&std::fs::read(&p).unwrap()).unwrap();
            let g = &v["hooks"]["PermissionRequest"];
            assert_eq!(g.as_array().unwrap().len(), 1);
            let g = &g[0]["hooks"][0];
            (g["command"].as_str().unwrap().rsplit(' ').next().unwrap().to_string(), g["timeout"].as_u64().unwrap(), v["hooks"]["Stop"][0]["hooks"][0]["timeout"].as_u64())
        };
        assert_eq!(leggi(false), ("chiede".into(), 10, Some(10)));
        assert_eq!(leggi(true), ("aspetta".into(), 45, Some(10)));
        assert_eq!(leggi(false).0, "chiede");
        // Agli altri non cambia niente
        strumento("claude").scrivi(&p, EXE, true, &cfg()).unwrap();
        let prima = std::fs::read(&p).unwrap();
        strumento("claude").scrivi(&p, EXE, true, &con_codex(true)).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), prima);
        // Si torna a guardare Codex: il gancio se ne va, ma l'attesa resta
        let io = std::process::id();
        let b = Biglietto { agente: "codex".into(), pid: io, nato: nascita(io).unwrap(), inizio: adesso_ms(), ascolta: Some((io, 1)), ..Default::default() };
        let p = d.join("codex-1.json");
        std::fs::write(&p, serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(attendi(&p, &b, || true), None);
        let resta = leggi_cassetta(&d).into_iter().find(|x| x.0 == p).unwrap().1;
        assert_eq!(resta, Biglietto { ascolta: None, ..b });
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn un_file_che_non_si_capisce_non_si_tocca() {
        let d = prova("rotto");
        let p = d.join("settings.json");
        for testo in ["{ // commento\n \"a\": 1 }", "{\"a\":", "[1]", "{\"hooks\": 3}", "{\"hooks\": {\"Stop\": {}, \"Notification\": {}, \"PermissionRequest\": {}}}"] {
            for s in STRUMENTI.iter().filter(|s| matches!(s.modo, Modo::Voci(..))) {
                std::fs::write(&p, testo).unwrap();
                assert!(s.scrivi(&p, EXE, true, &cfg()).is_none(), "{testo}");
                assert_eq!(std::fs::read_to_string(&p).unwrap(), testo);
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn chi_era_collegato_a_liquidnotch_passa_a_island() {
        let d = prova("eredita");
        for s in STRUMENTI.iter().filter(|s| !matches!(s.modo, Modo::Voci(..))) {
            let casa = d.join(s.chiave);
            let vecchio = casa.join(s.file.replace("island-notch", "liquidnotch"));
            std::fs::create_dir_all(vecchio.parent().unwrap()).unwrap();
            std::fs::write(&vecchio, format!("{OPZIONE} {}", s.chiave)).unwrap();
            s.eredita(&casa, EXE, &cfg());
            assert!(!vecchio.exists() && std::fs::read_to_string(casa.join(s.file)).unwrap().contains("Island.exe"), "{}", s.nome);
            // Con quel nome ma non nostro: resta
            std::fs::write(&vecchio, "di un altro").unwrap();
            s.eredita(&casa, EXE, &cfg());
            assert!(vecchio.exists());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn si_riconosce_una_cartella_temporanea() {
        assert!(sta_in(Path::new(r"C:\T\x.zip.1\Island.exe"), Path::new(r"c:\t\")));
        assert!(!sta_in(Path::new(r"C:\Tools\Island.exe"), Path::new(r"C:\T")));
        let d = prova("temporanea");
        assert!(sta_in(&d, &std::env::temp_dir()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn i_file_tutti_nostri_vanno_e_vengono() {
        let d = prova("nostri");
        for s in STRUMENTI.iter().filter(|s| !matches!(s.modo, Modo::Voci(..))) {
            let p = d.join(s.chiave).join(s.file);
            s.scrivi(&p, EXE, true, &cfg()).unwrap();
            let t = std::fs::read_to_string(&p).unwrap();
            assert!(t.contains(r"C:\\Program Files\\L'app\\Island.exe") && t.contains(s.chiave) && !t.contains('@'), "{t}");
            s.scrivi(&p, EXE, false, &cfg()).unwrap();
            assert!(!p.exists());
            s.scrivi(&p, EXE, false, &cfg()).unwrap();
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copilot_risponde_dal_notch_solo_se_glielo_si_chiede() {
        let d = prova("copilot");
        let p = d.join("island-notch.json");
        let leggi = |exe: &str, si: bool| {
            let c = AppConfig { rispondi_copilot: si, ..cfg() };
            strumento("copilot").scrivi(&p, exe, true, &c).unwrap();
            leggi_json(&std::fs::read(&p).unwrap()).unwrap()["hooks"]["permissionRequest"].clone()
        };
        assert!(leggi(EXE, false).is_null());
        let g = &leggi(EXE, true)[0];
        assert!(g["exec"].as_str().unwrap().to_lowercase().ends_with(r"\system32\cmd.exe"));
        let args: Vec<&str> = g["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args, ["/d", "/c", "if", "exist", EXE, EXE, "--agente", "copilot", "aspetta", "&", "exit", "/b", "0"]);
        assert!(g["timeoutSec"].as_u64().unwrap() > PAZIENZA_COPILOT.as_secs());
        // Un percorso che cmd spezzerebbe non si scrive
        assert!(leggi(r"C:\R&D\Island.exe", true).is_null() && !leggi(r"C:\Mie cose\R&D\Island.exe", true).is_null());

        // Se non si aspetta più, la sua richiesta la fa lui: il biglietto va via
        let io = std::process::id();
        let b = Biglietto { agente: "copilot".into(), pid: io, nato: nascita(io).unwrap(), inizio: adesso_ms(), ascolta: Some((io, nascita(io).unwrap())), ..Default::default() };
        let q = d.join("copilot-1.json");
        std::fs::write(&q, serde_json::to_string(&b).unwrap()).unwrap();
        let proc = Processi::adesso();
        assert!(!finita(&b, &mut Ricordo::default(), &proc, adesso_ms()), "finché ascolta resta");
        assert_eq!(attendi(&q, &b, || true), None);
        assert!(!q.exists());
        // Chi ascoltava è stato chiuso
        assert!(finita(&Biglietto { ascolta: Some((io, 1)), ..b }, &mut Ricordo::default(), &proc, adesso_ms()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_riga_di_comando_giusta_per_ogni_shell() {
        let c = |f| gancio_per(f, "x", EXE, "chiede");
        assert_eq!(c(Forma::Diretta)["command"], "C:/Program Files/L'app/Island.exe");
        assert_eq!(c(Forma::Riga)["command"], r#"cmd /d /c "C:\Program Files\L'app\Island.exe" --agente x chiede"#);
        assert_eq!(c(Forma::PowerShell)["command"], r"& 'C:\Program Files\L''app\Island.exe' --agente x chiede | Out-Null");
        assert!([Forma::Diretta, Forma::Riga, Forma::PowerShell].into_iter().all(|f| nostro(&c(f), "x") && !nostro(&c(f), "y")));
    }

    #[test]
    fn l_attesa_finisce_quando_il_diario_si_muove() {
        let mut r = Ricordo::default();
        // La domanda sta ancora finendo sul diario
        assert!(!r.mosso(300, Some(10)) && !r.mosso(900, Some(20)));
        assert!(!r.mosso(1600, Some(30)) && !r.mosso(60_000, Some(30)));
        // Un diario che non si legge non vuol dire niente
        assert!(!r.mosso(61_000, None));
        assert!(r.mosso(62_000, Some(31)));
    }

    #[test]
    fn codex_scrive_anche_mentre_aspetta() {
        let d = prova("codex-diario");
        let p = d.join("d.jsonl");
        let scrivi = |t: &str| std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).create(true).open(&p).unwrap(), t.as_bytes()).unwrap();
        scrivi("{\"payload\":{\"type\":\"custom_tool_call\",\"name\":\"exec\"}}\n");
        let mut r = Ricordo::default();
        assert!(!r.mosso_codex(2000, &p));
        // Dopo mezzo minuto dice che è ancora fermo, e torna ad aspettare
        scrivi("{\"payload\":{\"type\":\"custom_tool_call_output\",\"output\":[{\"text\":\"Script running with cell ID 1\\nWall time 31.1 seconds\"}]}}\n{\"payload\":{\"type\":\"token_count\"}}\n");
        assert!(!r.mosso_codex(33_000, &p));
        scrivi("{\"payload\":{\"type\":\"function_call\",\"name\":\"wait\"}}\n{\"payload\":{\"type\":\"function_call_out");
        assert!(!r.mosso_codex(34_000, &p) && !r.mosso_codex(35_000, &p));
        // La riga lasciata a metà, una volta intera, dice com'è andata
        scrivi("put\",\"output\":\"Script completed\"}}\n");
        assert!(r.mosso_codex(36_000, &p));
        let v = |t: &str| dice_com_e_andata(&json!({ "payload": { "type": t } }));
        assert!(v("turn_aborted") && v("task_complete") && !v("reasoning") && !v("agent_message"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn l_attesa_finisce_quando_parte_un_comando_vero() {
        let (mut r, t) = (Ricordo::default(), Instant::now());
        let s = Duration::from_secs;
        // Un suono di due secondi non conta, nemmeno se ne parte un altro
        assert!(!r.riparte(&[7], t) && !r.riparte(&[7], t + s(2)));
        assert!(!r.riparte(&[8], t + s(5)) && !r.riparte(&[8], t + s(8)));
        assert!(r.riparte(&[8], t + s(9)));
    }

    #[test]
    fn ogni_sessione_ha_il_suo_diario() {
        let detto = || Some(r"C:\u\.claude\projects\p\abc.jsonl".to_string());
        assert_eq!(diario(strumento("claude"), "abc", "", detto()), detto().map(PathBuf::from));
        assert_eq!(diario(strumento("claude"), "abc", "a1", detto()), Some(PathBuf::from(r"C:\u\.claude\projects\p\abc\subagents\agent-a1.jsonl")));
        assert!(diario(strumento("copilot"), r"..\..\altro", "", None).is_none());
    }

    #[test]
    fn il_titolo_dice_agente_e_cartella() {
        let b = |c: &str| Biglietto { agente: "codex".into(), cartella: c.into(), diario: None, pid: 0, nato: 0, inizio: 0, chat: None, ..Default::default() };
        assert_eq!([titolo(&b(r"C:\lavori\sito\")), titolo(&b("/x/api")), titolo(&b(""))], ["Codex · sito", "Codex · api", "Codex"]);
        assert_eq!([in_breve("Codex · sito"), in_breve("Codex · a · b"), in_breve("Codex")], ["sito", "a · b", "Codex"]);
    }

    #[test]
    fn dal_pulsante_al_gancio() {
        let d = prova("risposta");
        let io = std::process::id();
        let mio = nascita(io).unwrap();
        let chiede = Richiesta::nuova(crate::richiesta::Che::Comando, "npm test");
        let lascia = |nome: &str, inizio: u64, thread: Option<&str>| {
            let b = Biglietto { agente: "claude".into(), pid: io, nato: mio, inizio, thread: thread.map(String::from), ascolta: Some((io, mio)), chiede: Some(chiede.clone()), ..Default::default() };
            let p = d.join(format!("{nome}.json"));
            std::fs::write(&p, serde_json::to_string(&b).unwrap()).unwrap();
            (p, b)
        };
        let (data, mut ricordi) = (SharedData::default(), HashMap::new());
        let mut passa = || {
            giro(&data, &d, &mut ricordi, |_, _| false);
            let g = data.lock().unwrap();
            (g.t3.iter().filter(|l| l.aspetta).count(), g.richieste.iter().map(|(t, r)| (t.to_string(), r.ascolta.clone())).collect::<Vec<_>>())
        };
        // Nel terminale: la riga e la richiesta, a cui si può rispondere
        let ora = adesso_ms();
        let (p, b) = lascia("claude-1", ora, None);
        let filo1 = format!("cli:claude-1:{ora}");
        assert_eq!(passa(), (1, vec![(filo1.clone(), Some(filo1.as_str().into()))]));
        let gancio = std::thread::spawn({ let (p, b) = (p.clone(), b.clone()); move || attendi(&p, &b, || false) });
        rispondi_in(&d, &filo1, &filo1, "si", &data).unwrap();
        assert_eq!(gancio.join().unwrap().as_deref(), Some("si"));
        assert!(!p.exists() && !posto_risposta(&p).exists());
        assert_eq!(passa(), (0, vec![]));
        // Una risposta per la richiesta di prima non vale per quella dopo
        let (p, b) = lascia("claude-1", ora + 1, None);
        rispondi_in(&d, &filo1, &filo1, "si", &data).unwrap();
        assert_eq!(attendi(&p, &b, || false), None);
        // Hanno risposto altrove: il biglietto sparisce e il gancio se ne va zitto
        let (p, b) = lascia("claude-1", ora + 2, None);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(attendi(&p, &b, || false), None);
        // In T3 Code la riga la mette lui. Due richieste insieme: risposto alla prima, aspetta ancora
        data.lock().unwrap().t3 = vec![Lavoro { thread: "t".into(), titolo: "t".into(), chi: "Claude".into(), inizio: 0, aspetta: true }];
        lascia("claude-2", ora - 9000, Some("t"));
        lascia("claude-3", ora - 8000, Some("t"));
        let (n, r) = passa();
        assert_eq!((n, r.len()), (1, 2));
        rispondi_in(&d, "t", r[0].1.as_deref().unwrap(), "no", &data).unwrap();
        let (n, r) = passa();
        assert_eq!((n, r.len(), appena_risposto("t")), (1, 1, false));
        rispondi_in(&d, "t", r[0].1.as_deref().unwrap(), "no", &data).unwrap();
        assert_eq!((passa(), appena_risposto("t")), ((0, vec![]), true));
        // Risposto dentro T3 Code: il biglietto non serve più
        std::fs::remove_file(d.join("claude-2.risposta")).unwrap();
        passa();
        assert!(d.join("claude-2.json").exists(), "T3 Code può non averlo ancora detto");
        std::thread::sleep(TREGUA);
        assert_eq!(passa().1.len(), 0);
        assert!(!d.join("claude-2.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn chi_si_chiude_non_aspetta_piu() {
        let proc = Processi::adesso();
        let io = std::process::id();
        let mut b = Biglietto { agente: "claude".into(), cartella: String::new(), diario: None, pid: io, nato: nascita(io).unwrap(), inizio: adesso_ms(), chat: None, ..Default::default() };
        assert!(!finita(&b, &mut Ricordo::default(), &proc, adesso_ms()));
        // Stesso numero, altro processo
        b.nato += 1;
        assert!(finita(&b, &mut Ricordo::default(), &proc, adesso_ms()));
        // Senza un processo da guardare, dopo un'ora si lascia perdere
        b.pid = 0;
        assert!(!finita(&b, &mut Ricordo::default(), &proc, adesso_ms()));
        assert!(finita(&b, &mut Ricordo::default(), &proc, b.inizio + 3_600_001));
    }

    #[test]
    fn dal_biglietto_alla_luce_e_ritorno() {
        let d = prova("giro");
        let (dir, diario) = (d.join("attese"), d.join("d.jsonl"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&diario, "domanda\n").unwrap();
        let io = std::process::id();
        let lascia = |inizio| {
            let b = Biglietto { agente: "claude".into(), cartella: r"C:\lavori\sito".into(), diario: Some(diario.clone()), pid: io, nato: nascita(io).unwrap(), inizio, chat: None, ..Default::default() };
            std::fs::write(dir.join("claude-1.json"), serde_json::to_string(&b).unwrap()).unwrap();
        };
        let (data, mut ricordi) = (SharedData::default(), HashMap::new());
        let mut passa = || {
            giro(&data, &dir, &mut ricordi, |_, _| false);
            let g = data.lock().unwrap();
            (g.t3.iter().map(|l| l.titolo.to_string()).collect::<Vec<_>>(), g.eventi.len())
        };
        assert_eq!(passa(), (vec![], 0));
        // Chiesto due secondi fa: si accende e lo dice una volta sola
        lascia(adesso_ms() - 2000);
        assert_eq!(passa(), (vec!["Claude Code · sito".into()], 1));
        assert_eq!(passa(), (vec!["Claude Code · sito".into()], 1));
        // Risposto: il diario va avanti, si spegne e il biglietto sparisce
        std::fs::write(&diario, "domanda\nrisposta\n").unwrap();
        assert_eq!(passa(), (vec![], 1));
        assert!(leggi_cassetta(&dir).is_empty());
        // La stessa sessione chiede ancora: è un'attesa nuova. Poi arriva un altro messaggio e il gancio la toglie
        lascia(adesso_ms());
        assert_eq!(passa(), (vec!["Claude Code · sito".into()], 2));
        std::fs::remove_file(dir.join("claude-1.json")).unwrap();
        assert_eq!(passa(), (vec![], 2));
        let _ = std::fs::remove_dir_all(&d);
    }
}
