//! Copilot CLI chiama il gancio del permesso prima di guardare le sue regole, quindi anche per quello che farebbe
//! comunque da sé: letture, comandi già approvati, tutto quanto con allow-all o in autopilot. Finché il gancio non
//! finisce, Copilot non mostra niente: lì non lo si deve trattenere. Sbagliarsi non apre niente: nel dubbio in più
//! Copilot aspetta un po', nel dubbio in meno chiede da sé come sempre.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{CloseHandle, UNICODE_STRING};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// Comandi che guardano e basta: Copilot li esegue senza chiedere.
const LETTURE: &[&str] = &[
    "?", "cat", "cd", "date", "dir", "echo", "findstr", "fl", "format-list", "format-table", "ft", "gc", "gci", "get-childitem", "get-command",
    "get-content", "get-date", "get-item", "get-itemproperty", "get-location", "get-process", "get-service", "gl", "grep", "head", "hostname",
    "ls", "measure", "measure-object", "out-host", "out-string", "pwd", "resolve-path", "rg", "select", "select-object", "select-string",
    "set-location", "sl", "sls", "sort", "sort-object", "tail", "test-path", "tree", "type", "wc", "where", "where-object", "which", "whoami",
    "write-host", "write-output", "git diff", "git log", "git ls-files", "git rev-parse", "git show", "git status",
];
/// Programmi con sottocomandi: "git status" e "git push" non sono la stessa cosa.
const A_DUE: &[&str] = &["az", "cargo", "docker", "dotnet", "gh", "git", "go", "kubectl", "npm", "npx", "pip", "pnpm", "winget", "yarn"];
const SCRITTURE: &[&str] = &["apply_patch", "create", "edit", "str_replace_editor", "write"];
/// Del diario si legge al massimo la coda.
const CODA: u64 = 32 << 20;

/// Copilot andrebbe avanti da sé, o un sì da qui non basterebbe: non c'è niente da chiedere sul notch.
/// `v` è la richiesta, `avvio` le righe di comando con cui è partito, `casa` la sua cartella.
pub fn fa_da_se(v: &Value, diario: Option<&Path>, casa: Option<&Path>, avvio: &[String]) -> bool {
    let argomenti = &v["toolInput"];
    // Uscire dalla sandbox si conferma sempre dal terminale
    if argomenti["requestSandboxBypass"] == true {
        return true;
    }
    let cartella = v["cwd"].as_str().unwrap_or_default();
    let mut s = Sessione::default();
    if let Some(r) = diario.and_then(coda) {
        s.dal_diario(r, cartella);
    }
    if let Some(t) = casa.and_then(|c| std::fs::read_to_string(c.join("permissions-config.json")).ok()) {
        s.dal_file(&t, cartella);
    }
    let (tutto, autopilot) = all_avvio(avvio);
    let tutto = s.tutto.unwrap_or(tutto || std::env::var("COPILOT_ALLOW_ALL").is_ok_and(|x| x.eq_ignore_ascii_case("true")));
    if tutto || s.autopilot.unwrap_or(autopilot) {
        return true;
    }
    match v["toolName"].as_str().unwrap_or_default() {
        "bash" | "powershell" => nomi(argomenti["command"].as_str().unwrap_or_default()).is_some_and(|n| n.iter().all(|x| s.noto(x))),
        n if SCRITTURE.contains(&n) => s.scrittura || s.da_solo.contains("write"),
        n => s.da_solo.contains(n),
    }
}

/// Quello che la sessione ha già detto.
#[derive(Default)]
struct Sessione {
    /// Allow-all e autopilot come li ha cambiati l'utente: None se non ne ha parlato
    tutto: Option<bool>,
    autopilot: Option<bool>,
    approvati: HashSet<String>,
    /// Quello che Copilot ha fatto senza chiedere niente
    da_solo: HashSet<String>,
    scrittura: bool,
}

impl Sessione {
    fn noto(&self, nome: &str) -> bool {
        let primo = nome.split(' ').next().unwrap_or_default();
        LETTURE.contains(&nome) || self.approvati.contains(nome) || self.approvati.contains(primo) || self.da_solo.contains(nome)
    }

    fn approva(&mut self, a: &Value) {
        match a["kind"].as_str() {
            Some("commands") => self.approvati.extend(a["commandIdentifiers"].as_array().into_iter().flatten().filter_map(|c| Some(c.as_str()?.to_lowercase()))),
            Some("write") => self.scrittura = true,
            _ => {}
        }
    }

    fn dal_diario(&mut self, righe: impl Iterator<Item = String>, cartella: &str) {
        const UTILI: [&str; 6] = ["session.permissions_changed", "session.mode_changed", "tool.execution_start", "permission.requested", "permission.completed", "tool.execution_complete"];
        let (mut avviati, mut chiesti) = (HashMap::new(), HashSet::new());
        for riga in righe.filter(|r| UTILI.iter().any(|t| r.contains(t))) {
            let Ok(v) = serde_json::from_str::<Value>(&riga) else { continue };
            let d = &v["data"];
            let id = d["toolCallId"].as_str().unwrap_or_default().to_string();
            match v["type"].as_str().unwrap_or_default() {
                "session.permissions_changed" => self.tutto = d["allowAllPermissions"].as_bool().or(self.tutto),
                "session.mode_changed" => self.autopilot = d["newMode"].as_str().map(|m| m == "autopilot").or(self.autopilot),
                "tool.execution_start" => {
                    avviati.insert(id, (d["toolName"].as_str().unwrap_or_default().to_string(), d["arguments"].clone()));
                }
                "permission.requested" => chiesti.extend(d["permissionRequest"]["toolCallId"].as_str().map(String::from)),
                "permission.completed" if d["result"]["kind"].as_str().is_some_and(|k| k.starts_with("approved-for-")) => self.approva(&d["result"]["approval"]),
                // Con allow-all passa tutto: non dice niente su cosa farebbe senza
                "tool.execution_complete" if d["success"] == true && self.tutto != Some(true) && self.autopilot != Some(true) => {
                    let Some((nome, a)) = avviati.remove(&id).filter(|_| !chiesti.contains(&id)) else { continue };
                    match nome.as_str() {
                        "bash" | "powershell" => self.da_solo.extend(nomi(a["command"].as_str().unwrap_or_default()).unwrap_or_default()),
                        // Fuori dal progetto Copilot scrive le sue note senza chiedere: quello non conta
                        n if SCRITTURE.contains(&n) => {
                            if a["path"].as_str().is_some_and(|p| dentro(p, cartella)) {
                                self.da_solo.insert("write".into());
                            }
                        }
                        _ => {
                            self.da_solo.insert(nome);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Quello che si è approvato per sempre in quella cartella.
    fn dal_file(&mut self, testo: &str, cartella: &str) {
        let Ok(v) = serde_json::from_str::<Value>(testo) else { return };
        for (dove, x) in v["locations"].as_object().into_iter().flatten() {
            if dentro(cartella, dove) {
                x["tool_approvals"].as_array().into_iter().flatten().for_each(|a| self.approva(a));
            }
        }
    }
}

fn coda(p: &Path) -> Option<impl Iterator<Item = String>> {
    let mut f = std::fs::File::open(p).ok()?;
    let lungo = f.metadata().ok()?.len();
    let mut salta = 0;
    if lungo > CODA {
        f.seek(SeekFrom::Start(lungo - CODA)).ok()?;
        // La prima riga è a metà
        salta = 1;
    }
    Some(std::io::BufReader::new(f).split(b'\n').skip(salta).map_while(Result::ok).map(|r| String::from_utf8_lossy(&r).into_owned()))
}

/// `p` è dentro `cartella`, o è lei.
fn dentro(p: &str, cartella: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (p, c) = (n(p), n(cartella));
    !c.is_empty() && p.starts_with(&c) && (p.len() == c.len() || p[c.len()..].starts_with('\\')) && !p.contains("\\..\\")
}

/// I programmi che una riga di comando fa partire. None se scrive su un file o ne nasconde altri: lì Copilot chiede.
fn nomi(riga: &str) -> Option<Vec<String>> {
    // Queste redirezioni non scrivono niente
    let mut r = riga.to_string();
    for innocua in ["2>&1", "*>$null", "2>$null", ">$null", "2>/dev/null", ">/dev/null", "2>nul", ">nul"] {
        r = r.replace(innocua, " ");
    }
    if r.contains("$(") {
        return None;
    }
    let (mut pezzi, mut ora, mut apici) = (Vec::new(), String::new(), None);
    for c in r.chars() {
        match apici {
            Some(q) if c == q => apici = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => apici = Some(c),
            None if c == '>' => return None,
            None if matches!(c, '|' | ';' | '&' | '\n') => {
                pezzi.push(std::mem::take(&mut ora));
                continue;
            }
            None => {}
        }
        ora.push(c);
    }
    pezzi.push(ora);
    Some(pezzi.iter().filter_map(|p| {
        let parole: Vec<&str> = p.split_whitespace().collect();
        let primo = parole.first()?.trim_start_matches('(').trim_matches(['"', '\'']).to_lowercase();
        let primo = primo.rsplit(['\\', '/']).next().unwrap_or_default().trim_end_matches(".exe").to_string();
        // Chiedere la versione o l'aiuto non cambia niente
        if parole.len() == 2 && matches!(parole[1], "--version" | "--help" | "version") {
            return None;
        }
        match parole.get(1).filter(|_| A_DUE.contains(&primo.as_str())) {
            Some(secondo) => Some(format!("{primo} {}", secondo.to_lowercase())),
            None => Some(primo).filter(|p| !p.is_empty()),
        }
    }).collect())
}

/// Allow-all e autopilot scelti all'avvio.
fn all_avvio(righe: &[String]) -> (bool, bool) {
    let (mut tutto, mut autopilot) = (false, false);
    for riga in righe {
        let a = argomenti(riga);
        tutto |= a.iter().any(|x| matches!(x.as_str(), "--allow-all" | "--yolo" | "--allow-all-tools"));
        autopilot |= a.iter().any(|x| matches!(x.as_str(), "--autopilot" | "--mode=autopilot")) || a.windows(2).any(|w| w[0] == "--mode" && w[1] == "autopilot");
    }
    (tutto, autopilot)
}

/// Le parole di una riga di comando: quello che sta tra virgolette è una sola.
fn argomenti(riga: &str) -> Vec<String> {
    let (mut v, mut ora, mut dentro) = (Vec::new(), String::new(), false);
    for c in riga.chars() {
        match c {
            '"' => dentro = !dentro,
            c if c.is_whitespace() && !dentro => {
                if !ora.is_empty() {
                    v.push(std::mem::take(&mut ora));
                }
            }
            c => ora.push(c),
        }
    }
    v.push(ora);
    v
}

/// Con che riga di comando è partito un processo.
pub fn riga_di_comando(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        // Di 64 bit, così la struttura in testa è allineata
        let mut b = vec![0u64; 8192];
        let mut n = 0;
        let stato = NtQueryInformationProcess(h, ProcessCommandLineInformation, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut n);
        let _ = CloseHandle(h);
        stato.ok().ok()?;
        let u = &*(b.as_ptr() as *const UNICODE_STRING);
        (!u.Buffer.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(u.Buffer.0, u.Length as usize / 2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn riga(tipo: &str, dati: Value) -> String {
        json!({ "type": tipo, "data": dati }).to_string()
    }

    /// Un comando partito e finito bene, con o senza che Copilot lo abbia chiesto.
    fn eseguito(id: &str, nome: &str, a: Value, chiesto: bool) -> Vec<String> {
        let mut v = vec![riga("tool.execution_start", json!({ "toolCallId": id, "toolName": nome, "arguments": a }))];
        if chiesto {
            v.push(riga("permission.requested", json!({ "permissionRequest": { "toolCallId": id } })));
        }
        v.push(riga("tool.execution_complete", json!({ "toolCallId": id, "success": true })));
        v
    }

    fn sessione(righe: Vec<String>) -> Sessione {
        let mut s = Sessione::default();
        s.dal_diario(righe.into_iter(), r"C:\lavori\sito");
        s
    }

    #[test]
    fn di_un_comando_si_leggono_tutti_i_programmi() {
        let n = |c: &str| nomi(c).map(|v| v.join(","));
        for (comando, atteso) in [
            ("git push origin main", Some("git push")),
            ("Get-ChildItem . | Measure-Object", Some("get-childitem,measure-object")),
            ("npm test; rm -rf .", Some("npm test,rm")),
            ("cd x && C:\\Tools\\Gh.exe pr list", Some("cd,gh pr")),
            ("rg 'a|b;c' src", Some("rg")),
            ("git status 2>&1", Some("git status")),
            ("git --version", Some("")),
            ("(Get-Content a).Count", Some("get-content")),
            ("echo ciao > f.txt", None),
            ("echo $(Remove-Item x)", None),
        ] {
            assert_eq!(n(comando).as_deref(), atteso, "{comando}");
        }
    }

    #[test]
    fn si_impara_solo_da_quello_che_copilot_fa_senza_chiedere() {
        let mut righe = eseguito("1", "powershell", json!({ "command": "python --help; Get-Foo" }), false);
        righe.extend(eseguito("2", "powershell", json!({ "command": "npm install" }), true));
        righe.extend(eseguito("3", "create", json!({ "path": r"C:\Users\x\.copilot\session-state\plan.md" }), false));
        righe.extend(eseguito("4", "github-mcp-get_me", json!({}), false));
        let s = sessione(righe.clone());
        assert!(s.noto("get-foo") && !s.noto("npm install") && !s.da_solo.contains("write") && s.da_solo.contains("github-mcp-get_me"));
        righe.extend(eseguito("5", "edit", json!({ "path": "C:/lavori/sito/a.txt" }), false));
        assert!(sessione(righe).da_solo.contains("write"));
        // Passato per allow-all non insegna niente
        let mut righe = vec![riga("session.permissions_changed", json!({ "allowAllPermissions": true }))];
        righe.extend(eseguito("6", "powershell", json!({ "command": "Get-Bar" }), false));
        righe.push(riga("session.permissions_changed", json!({ "allowAllPermissions": false })));
        let s = sessione(righe);
        assert!(s.tutto == Some(false) && !s.noto("get-bar"));
    }

    #[test]
    fn si_rispettano_le_approvazioni_e_i_modi() {
        let s = sessione(vec![
            riga("permission.completed", json!({ "result": { "kind": "approved-for-session", "approval": { "kind": "commands", "commandIdentifiers": ["git push", "npm"] } } })),
            riga("session.mode_changed", json!({ "newMode": "autopilot" })),
        ]);
        assert!(s.noto("git push") && s.noto("npm run") && !s.noto("git reset") && s.autopilot == Some(true));
        let mut s = Sessione::default();
        let file = r#"{"locations":{"C:\\lavori":{"tool_approvals":[{"kind":"commands","commandIdentifiers":["winget"]},{"kind":"write"}]}}}"#;
        s.dal_file(file, r"C:\altro");
        assert!(!s.noto("winget upgrade") && !s.scrittura);
        s.dal_file(file, r"C:\lavori\sito");
        assert!(s.noto("winget upgrade") && s.scrittura);
    }

    #[test]
    fn allow_all_e_autopilot_si_vedono_dall_avvio() {
        let a = |r: &str| all_avvio(&[r.to_string()]);
        assert_eq!(a(r#""C:\x\copilot.exe" --yolo"#), (true, false));
        assert_eq!(a("copilot --mode autopilot"), (false, true));
        assert_eq!(a("copilot --allow-all-tools --autopilot"), (true, true));
        assert_eq!(a(r#"copilot -i "spiega --yolo e --autopilot""#), (false, false));
        let v = json!({ "toolName": "powershell", "toolInput": { "command": "npm install" }, "cwd": "C:\\x" });
        assert!(!fa_da_se(&v, None, None, &[]));
        assert!(fa_da_se(&v, None, None, &["copilot --yolo".into()]));
        let fuori_sandbox = json!({ "toolName": "powershell", "toolInput": { "command": "npm install", "requestSandboxBypass": true } });
        assert!(fa_da_se(&fuori_sandbox, None, None, &[]));
    }

    #[test]
    fn di_un_processo_si_legge_la_riga_di_comando() {
        let riga = riga_di_comando(std::process::id()).unwrap();
        let io = std::env::current_exe().unwrap();
        assert!(riga.contains(io.file_stem().unwrap().to_str().unwrap()), "{riga}");
    }
}
