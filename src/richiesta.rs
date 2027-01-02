//! Cosa chiede un agente quando si ferma, e come gli si risponde dal notch.
//!
//! La regola è una: si può dire di sì solo a quello che si vede per intero. Una richiesta troppo lunga o troppo
//! larga per la bolla, o con dentro qualcosa che non si vede, manda nella chat.
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::caratteri::FISSO;
use crate::lingua::{tf, tr};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Che {
    Comando,
    File,
    Altro,
    Domanda,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Richiesta {
    pub che: Che,
    pub testo: String,
    /// Nel testo c'è davvero tutto
    pub intera: bool,
    /// Le risposte già pronte di una domanda
    pub scelte: Vec<String>,
    /// Chi sta ad ascoltare la risposta: senza, si può solo guardare
    #[serde(skip)]
    pub ascolta: Option<Arc<str>>,
}

/// Oltre questa lunghezza non si legge più, si scorre: resta l'inizio e la risposta si dà nella chat.
const MASSIMO: usize = 2000;
/// Tante scelte quante sono i pulsanti.
pub const SCELTE: usize = 4;
/// Corpo e peso di quello che si legge: servono a disegnarlo e a misurarlo.
pub const COMANDO: (f32, i32) = (11.5, FISSO);
pub const DOMANDA: (f32, i32) = (13.0, 550);
pub const SCELTA: (f32, i32) = (12.5, 650);
/// Il pannello più largo che c'è: quello che qui non ci sta si legge nella chat.
pub const LARGA: f32 = 520.0;

impl Richiesta {
    pub fn nuova(che: Che, testo: &str) -> Self {
        let (mut testo, nascosti) = pulisci(testo);
        let lungo = testo.chars().count() > MASSIMO;
        if lungo {
            testo = testo.chars().take(MASSIMO).collect();
        }
        // Con scritture da destra a sinistra spazi e segni cambiano posto: un comando si leggerebbe al contrario
        let rovesciate = che != Che::Domanda && testo.chars().any(da_destra);
        Self { che, testo, intera: !nascosti && !lungo && !rovesciate, scelte: Vec::new(), ascolta: None }
    }

    /// Da quello che l'agente racconta al gancio: lo strumento che vuole usare e con che argomenti.
    pub fn dal_gancio(v: &Value) -> Option<Self> {
        if let Some(nome) = v["toolName"].as_str().filter(|n| !n.is_empty() && !v["toolInput"].is_null()) {
            return Some(Self::da_copilot(nome, &v["toolInput"]));
        }
        let (nome, a) = (v["tool_name"].as_str().filter(|n| !n.is_empty())?, &v["tool_input"]);
        let s = |k: &str| a[k].as_str().unwrap_or_default();
        let acceso = |k: &str| !matches!(a[k], Value::Null | Value::Bool(false));
        let casa = std::env::var("USERPROFILE").unwrap_or_default();
        let file = || in_casa(s("file_path"), &casa);
        let righe = |k: &str, segno: char| s(k).lines().map(|l| format!("\n{segno} {l}")).collect::<String>();
        let r = match nome {
            "AskUserQuestion" => return Self::da_domande(&a["questions"]),
            "ExitPlanMode" => {
                // Un piano va letto prima di dire di sì
                let mut r = Self::nuova(Che::Altro, tr("Il piano è pronto da leggere"));
                r.intera = false;
                r
            }
            "apply_patch" => Self::nuova(Che::File, &(da_patch(s("command"), &casa) + &altri(a, &["command"]))),
            // Solo chi esegue comandi si riduce al comando: di un altro strumento con "command" si vede tutto
            "Bash" | "PowerShell" if !s("command").is_empty() => {
                let fuori = if acceso("dangerouslyDisableSandbox") { format!("\n{}", tr("(fuori dalla sandbox)")) } else { String::new() };
                let di_piu = altri(a, &["command", "description", "timeout", "run_in_background", "dangerouslyDisableSandbox"]);
                Self::nuova(Che::Comando, &format!("{}{fuori}{di_piu}", s("command")))
            }
            // Di un file si vede cosa ci finisce dentro, non solo quante righe
            "Write" => {
                let nuovo = if s("content").is_empty() { format!("\n{}", tr("(file vuoto)")) } else { righe("content", '+') };
                Self::nuova(Che::File, &format!("{}{nuovo}{}", file(), altri(a, &["file_path", "content"])))
            }
            "Edit" => {
                let ovunque = if acceso("replace_all") { format!("\n{}", tr("(in tutto il file)")) } else { String::new() };
                let di_piu = altri(a, &["file_path", "old_string", "new_string", "replace_all"]);
                Self::nuova(Che::File, &format!("{}{}{}{ovunque}{di_piu}", file(), righe("old_string", '-'), righe("new_string", '+')))
            }
            "WebFetch" if a.as_object().is_some_and(|o| o.len() == 1) && !s("url").is_empty() => Self::nuova(Che::Altro, s("url")),
            _ => {
                // Di uno strumento che non si conosce si dice tutto quello che gli viene passato
                let nome = nome.strip_prefix("mcp__").unwrap_or(nome).replace("__", " · ");
                Self::nuova(Che::Altro, &format!("{nome}{}", altri(a, &[])))
            }
        };
        Some(r)
    }

    /// Copilot CLI: nomi suoi, e di un file le modifiche come le mostrerebbe git.
    fn da_copilot(nome: &str, a: &Value) -> Self {
        let s = |k: &str| a[k].as_str().unwrap_or_default();
        match nome {
            "bash" | "powershell" if !s("command").is_empty() => {
                let di_piu = altri(a, &["command", "description", "mode", "initial_wait", "shellId"]);
                Self::nuova(Che::Comando, &format!("{}{di_piu}", s("command")))
            }
            _ if !s("diff").is_empty() => {
                let casa = std::env::var("USERPROFILE").unwrap_or_default();
                let (modifiche, si_vedono) = da_diff(s("diff"), s("file_path"));
                let file = in_casa(s("file_path"), &casa);
                let mut r = Self::nuova(Che::File, &format!("{file}\n{modifiche}{}", altri(a, &["file_path", "diff"])));
                r.intera &= si_vedono;
                r
            }
            "web_fetch" if a.as_object().is_some_and(|o| o.len() == 1) && !s("url").is_empty() => Self::nuova(Che::Altro, s("url")),
            _ => Self::nuova(Che::Altro, &format!("{nome}{}", altri(a, &[]))),
        }
    }

    /// Dall'archivio di T3 Code: si sa cosa chiede, ma da lì non si può rispondere.
    pub fn da_t3(tipo: &str, testo: &str, domande: &str) -> Option<Self> {
        if !domande.is_empty() {
            return Self::da_domande(&serde_json::from_str(domande).ok()?);
        }
        let che = match tipo {
            "command" => Che::Comando,
            "file-change" => Che::File,
            _ => Che::Altro,
        };
        (!testo.trim().is_empty()).then(|| Self::nuova(che, testo))
    }

    fn da_domande(v: &Value) -> Option<Self> {
        let tutte = v.as_array().filter(|a| !a.is_empty())?;
        let q = &tutte[0];
        let testo = q["question"].as_str()?;
        let testo = if tutte.len() > 1 { format!("{testo}\n{}", tf("e altre {}", &[&(tutte.len() - 1)])) } else { testo.into() };
        let mut r = Self::nuova(Che::Domanda, &testo);
        let scelte: Vec<(String, bool)> = q["options"].as_array().into_iter().flatten().filter_map(|o| Some(pulisci(o["label"].as_str()?))).collect();
        // Più domande insieme, più risposte insieme o troppe scelte: se ne parla nella chat
        r.intera &= tutte.len() == 1 && q["multiSelect"] != true && (1..=SCELTE).contains(&scelte.len()) && scelte.iter().all(|s| !s.1 && !s.0.trim().is_empty());
        if r.intera {
            r.scelte = scelte.into_iter().map(|s| s.0.replace('\n', " ")).collect();
        }
        Some(r)
    }

    /// La stessa richiesta vista da un'altra parte: T3 di un file scrive solo il nome.
    pub fn stessa(&self, altra: &Self) -> bool {
        let prima = |r: &Self| r.testo.lines().next().unwrap_or_default().trim().to_string();
        let (a, b) = (prima(self), prima(altra));
        !b.is_empty() && (a == b || self.che == Che::File && a.ends_with(&b))
    }

    /// "vuole eseguire un comando", da mettere dopo il nome di chi chiede.
    pub fn cosa(&self) -> &'static str {
        match self.che {
            Che::Comando => tr("vuole eseguire"),
            Che::File => tr("vuole modificare un file"),
            Che::Altro => tr("chiede un permesso"),
            Che::Domanda => tr("ti fa una domanda"),
        }
    }

    /// Una riga sola, per gli elenchi.
    pub fn in_breve(&self) -> String {
        self.testo.split_whitespace().take(40).collect::<Vec<_>>().join(" ")
    }

    /// Impagina la richiesta in uno spazio alto così. `largo` misura un testo col suo corpo e il suo peso.
    pub fn scheda(&self, spazio: f32, largo: impl Fn(&str, f32, i32) -> f32) -> Scheda {
        let domanda = self.che == Che::Domanda;
        let mut righe = a_capo(&self.testo, if domanda { COLONNE_DOMANDA } else { COLONNE });
        let sotto = |m: Modo| match m {
            Modo::Guarda => 0.0,
            Modo::Scegli => self.scelte.len() as f32 * PASSO_SCELTA + 4.0,
            _ => PULSANTE + 8.0,
        };
        let quante = |m: Modo| (((spazio - sotto(m) - 2.0 * BORDO - 10.0) / RIGA) as usize).max(1);
        let mut modo = match &self.ascolta {
            None => Modo::Guarda,
            Some(_) if !self.intera => Modo::Leggi,
            Some(_) if domanda => Modo::Scegli,
            Some(_) => Modo::Consenti,
        };
        if matches!(modo, Modo::Consenti | Modo::Scegli) && righe.len() > quante(modo) {
            modo = Modo::Leggi;
        }
        // Se si guarda e basta non serve riempire lo schermo
        let piu = if modo == Modo::Guarda { quante(modo).min(4) } else { quante(modo) };
        if righe.len() > piu {
            righe.truncate(piu);
            if let Some(u) = righe.last_mut() {
                *u = format!("{}…", u.chars().take(COLONNE - 2).collect::<String>());
            }
        }
        // Le colonne non bastano: emoji e caratteri di riserva sono larghi a modo loro, e si misurano
        let (corpo, peso) = if domanda { DOMANDA } else { COMANDO };
        let mut larga = righe.iter().map(|r| largo(r, corpo, peso) + 44.0).fold(0.0, f32::max);
        if modo == Modo::Scegli {
            larga = self.scelte.iter().map(|s| largo(s, SCELTA.0, SCELTA.1) + 56.0).fold(larga, f32::max);
        }
        if larga > LARGA && matches!(modo, Modo::Consenti | Modo::Scegli) {
            modo = Modo::Leggi;
        }
        Scheda { alta: righe.len() as f32 * RIGA + 2.0 * BORDO + sotto(modo) + 10.0, righe, modo, larga }
    }
}

/// Cosa si può fare con la richiesta che si vede.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modo {
    /// Nessuno ascolta da qui: un clic porta nella chat
    Guarda,
    /// Non si vede tutta: si può dire di no, il sì si dà nella chat
    Leggi,
    Consenti,
    Scegli,
}

/// La richiesta impaginata, sotto alla riga di chi chiede.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheda {
    pub righe: Vec<String>,
    pub modo: Modo,
    pub alta: f32,
    /// Quanto dev'essere largo il pannello perché non resti fuori niente
    pub larga: f32,
}

pub const COLONNE: usize = 72;
const COLONNE_DOMANDA: usize = 62;
pub const RIGA: f32 = 15.5;
pub const BORDO: f32 = 8.0;
pub const PULSANTE: f32 = 30.0;
pub const PASSO_SCELTA: f32 = 29.0;

/// I percorsi nella cartella dell'utente cominciano tutti uguali: "~" basta e si legge il resto.
fn in_casa(p: &str, casa: &str) -> String {
    let dritto = |s: &str| s.replace('/', "\\").to_lowercase();
    match p.get(casa.len()..) {
        Some(resto) if !casa.is_empty() && resto.starts_with(['\\', '/']) && dritto(p).starts_with(&dritto(casa)) => format!("~{resto}"),
        _ => p.into(),
    }
}

/// Gli argomenti che non si raccontano in un altro modo, uno per riga: nessuno passa senza essere visto.
fn altri(a: &Value, noti: &[&str]) -> String {
    match a {
        Value::Object(o) => o.iter().filter(|(k, _)| !noti.contains(&k.as_str()))
            .map(|(k, v)| format!("\n{k}: {}", v.as_str().map_or_else(|| v.to_string(), String::from))).collect(),
        Value::Null => String::new(),
        v => format!("\n{v}"),
    }
}

/// Le modifiche di Codex, file per file: quello che si toglie e quello che si mette. Le righe di contorno restano
/// fuori. Quello che non si riconosce si mostra com'è.
fn da_patch(p: &str, casa: &str) -> String {
    let (mut v, mut testa) = (Vec::<String>::new(), None::<usize>);
    for l in p.lines() {
        if let Some((che, file)) = l.strip_prefix("*** ").and_then(|l| l.split_once(": ")) {
            let file = in_casa(file.trim(), casa);
            match (che, testa) {
                ("Add File", _) => v.push(tf("crea {}", &[&file])),
                ("Delete File", _) => v.push(tf("elimina {}", &[&file])),
                ("Update File", _) => v.push(file),
                ("Move to", Some(i)) => v[i].push_str(&format!(" → {file}")),
                _ => return p.into(),
            }
            if che != "Move to" {
                testa = Some(v.len() - 1);
            }
        } else if testa.is_some() && l.starts_with(['+', '-']) {
            v.push(l.into());
        } else if !(l.is_empty() || l.starts_with(' ') || l.starts_with("@@") || matches!(l, "*** Begin Patch" | "*** End Patch" | "*** End of File")) {
            return p.into();
        }
    }
    if testa.is_none() { p.into() } else { v.join("\n") }
}

/// Un diff di git ridotto a quello che cambia: le righe tolte e messe, più i file diversi da `file`. Dice anche se
/// si vede tutto: di un file binario no.
fn da_diff(diff: &str, file: &str) -> (String, bool) {
    let (mut v, mut dentro, mut nuovo, mut si_vedono) = (Vec::<String>::new(), false, false, true);
    let stesso = |x: &str| x.replace('/', "\\").eq_ignore_ascii_case(&file.replace('/', "\\"));
    for l in diff.lines() {
        if let Some(nomi) = l.strip_prefix("diff --git ") {
            dentro = false;
            match nomi.rsplit_once(" b/") {
                Some((_, b)) if stesso(b) => {}
                Some((_, b)) => v.push(format!("→ {b}")),
                None => v.push(l.into()),
            }
        } else if l.starts_with("@@") {
            dentro = true;
        } else if dentro {
            match l.chars().next() {
                Some(c @ ('+' | '-')) => v.push(format!("{c} {}", &l[1..])),
                Some(' ' | '\\') | None => {}
                _ => v.push(l.into()),
            }
        } else if l == "--- /dev/null" || l == "--- a/dev/null" || l.starts_with("new file mode") || l.starts_with("create file mode") {
            nuovo = true;
        } else if l.starts_with("deleted file mode") {
            v.push(tf("elimina {}", &[&file]));
        } else if !(l.is_empty() || l.starts_with("index ") || l.starts_with("--- ") || l.starts_with("+++ ")) {
            si_vedono &= !l.starts_with("Binary files") && !l.starts_with("GIT binary patch");
            v.push(l.into());
        }
    }
    if v.is_empty() {
        // Niente di riconoscibile: si mostra com'è
        v.push(if nuovo { tr("(file vuoto)").into() } else { diff.trim_end().into() });
    }
    (v.join("\n"), si_vedono)
}

/// Ebraico, arabo e le altre scritture da destra a sinistra.
fn da_destra(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Toglie quello che potrebbe far leggere una cosa per un'altra. Dice anche se c'era.
fn pulisci(s: &str) -> (String, bool) {
    let mut nascosti = false;
    let t = s.replace("\r\n", "\n").chars().map(|c| match c {
        '\n' => c,
        '\t' => ' ',
        // Scritte al contrario, larghezza zero, caratteri di controllo: a schermo non si vedono
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2028}'..='\u{2029}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{ad}' | '\u{61c}'
        | '\u{180e}' | '\u{115f}'..='\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}' => {
            nascosti = true;
            '\u{fffd}'
        }
        c if c.is_control() => {
            nascosti = true;
            '\u{fffd}'
        }
        c => c,
    }).collect::<String>();
    (t.trim_end().to_string(), nascosti)
}

/// Quanti posti occupa: ideogrammi ed emoji sono larghi il doppio.
fn posti(c: char) -> usize {
    1 + matches!(c as u32, 0x1100..=0x11ff | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0x1f000..=0x3ffff) as usize
}

/// Va a capo dove c'è uno spazio, se è vicino alla fine della riga. Non perde niente per strada.
fn a_capo(testo: &str, colonne: usize) -> Vec<String> {
    let mut v = Vec::new();
    for riga in testo.split('\n') {
        let (mut ora, mut larga) = (String::new(), 0);
        for c in riga.chars() {
            if larga + posti(c) > colonne {
                let taglio = ora.rfind(' ').map(|i| i + 1).filter(|i| *i > ora.len() * 2 / 3).unwrap_or(ora.len());
                let resto = ora.split_off(taglio);
                v.push(std::mem::replace(&mut ora, resto));
                larga = ora.chars().map(posti).sum();
            }
            ora.push(c);
            larga += posti(c);
        }
        v.push(ora);
    }
    v
}

// ── Dalla parte dell'agente ──────────────────────────────────────────────────

pub const SI: &str = "si";
pub const NO: &str = "no";

/// Quello che il gancio risponde a Claude Code, a Codex o a Copilot CLI. `v` è la richiesta così come è arrivata:
/// si approva quella e non altro.
pub fn risposta(v: &Value, detto: &str) -> Option<Value> {
    const RIFIUTO: &str = "The user declined this request.";
    // Copilot CLI vuole la decisione da sola
    if v["toolName"].is_string() {
        return match detto {
            SI => Some(json!({ "behavior": "allow" })),
            NO => Some(json!({ "behavior": "deny", "message": RIFIUTO })),
            _ => None,
        };
    }
    let d = match detto {
        SI => json!({ "behavior": "allow" }),
        NO => json!({ "behavior": "deny", "message": RIFIUTO }),
        n => {
            let i: usize = n.parse().ok()?;
            let q = &v["tool_input"]["questions"][0];
            let (domanda, scelta) = (q["question"].as_str()?, q["options"][i]["label"].as_str()?);
            let mut dentro = v["tool_input"].clone();
            dentro["answers"] = json!({ domanda: scelta });
            json!({ "behavior": "allow", "updatedInput": dentro })
        }
    };
    Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": d } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ascoltata(mut r: Richiesta) -> Richiesta {
        r.ascolta = Some("cli:x:1".into());
        r
    }

    fn comando(c: &str) -> Richiesta {
        ascoltata(Richiesta::dal_gancio(&json!({ "tool_name": "Bash", "tool_input": { "command": c } })).unwrap())
    }

    /// Impagina misurando con DirectWrite, come fa il notch.
    fn scheda(r: &Richiesta) -> Scheda {
        r.scheda(182.0, crate::caratteri::quanto_largo)
    }

    #[test]
    fn le_modifiche_di_codex_si_leggono() {
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        let p = "*** Begin Patch\n*** Update File: C:\\u\\io\\a.txt\n@@\n contorno\n-uno\n+due\n+tre\n*** Add File: b.txt\n+ciao\n*** Delete File: c.txt\n*** Update File: d.txt\n*** Move to: e.txt\n*** End Patch";
        assert_eq!(da_patch(p, r"C:\u\io"), format!("~\\a.txt\n-uno\n+due\n+tre\n{}\n+ciao\n{}\nd.txt → e.txt", tf("crea {}", &[&"b.txt"]), tf("elimina {}", &[&"c.txt"])));
        // Quello che non si riconosce si mostra tutto com'è
        for strano in ["", "rm -rf /", "*** Begin Patch\n*** Altro File: x\n", "*** Update File: a\nrm -rf /", "+prima di ogni file"] {
            assert_eq!(da_patch(strano, ""), strano);
        }
        let r = Richiesta::dal_gancio(&json!({ "tool_name": "apply_patch", "tool_input": { "command": p } })).unwrap();
        assert!(r.che == Che::File && r.intera);
    }

    #[test]
    fn si_dice_di_si_solo_a_quello_che_si_vede_tutto() {
        let r = comando("npm test");
        assert_eq!((r.che, scheda(&r).modo, scheda(&r).righe), (Che::Comando, Modo::Consenti, vec!["npm test".to_string()]));
        // Senza nessuno che ascolta si guarda e basta
        assert_eq!(scheda(&Richiesta { ascolta: None, ..r }).modo, Modo::Guarda);
        // Una riga piena di testo normale ci sta, anche con gli accenti
        assert_eq!(scheda(&comando(&"x".repeat(72))).modo, Modo::Consenti);
        assert_eq!(scheda(&comando("git commit -m 'perché è più così'")).modo, Modo::Consenti);
        // Troppo lungo, spinto in fondo da righe vuote, o con dentro qualcosa che non si vede
        for c in ["x ".repeat(400), format!("ls{}rm -rf /", "\n".repeat(30)), "ls \u{202e}fr- mr".into(), "a\u{200b}b".into(), "ls\u{8}\u{8}rm".into(), "y".repeat(9000),
            // Poche colonne ma larghissimo, o scritto da destra a sinistra
            format!("echo \"{}\" && rm -rf .", "\u{2705}".repeat(45)), "mv \u{5d0}\u{5d1}\u{5d2} \u{5d3}\u{5d4}\u{5d5}".into()] {
            let r = comando(&c);
            let s = scheda(&r);
            assert_eq!(s.modo, Modo::Leggi, "{c:?}");
            assert!(s.righe.len() <= 8 && s.alta <= 182.0);
        }
        assert!(comando("ls \u{202e}x").testo.contains('\u{fffd}'));
        assert!(comando("a\r\nb\tc").intera);
    }

    #[test]
    fn andando_a_capo_non_si_perde_niente() {
        for t in ["git commit -m 'una frase lunga che non ci sta tutta in una riga sola, e continua ancora' && git push", "漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字", "a b  c   d", ""] {
            for colonne in [10, 40, 72] {
                let v = a_capo(t, colonne);
                assert_eq!(v.concat(), t);
                assert!(v.iter().all(|r| r.chars().map(posti).sum::<usize>() <= colonne));
            }
        }
        assert_eq!(a_capo("uno\n\ndue", 10), ["uno", "", "due"]);
    }

    #[test]
    fn ogni_strumento_dice_cosa_vuole() {
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        let g = |n: &str, a: Value| Richiesta::dal_gancio(&json!({ "tool_name": n, "tool_input": a })).unwrap();
        let w = g("Write", json!({ "file_path": "C:\\a\\prova.txt", "content": "1\n2" }));
        assert_eq!((w.che, w.testo.as_str()), (Che::File, "C:\\a\\prova.txt\n+ 1\n+ 2"));
        assert!(w.stessa(&Richiesta::da_t3("file-change", "prova.txt", "").unwrap()));
        assert!(!w.stessa(&Richiesta::da_t3("file-change", "altro.txt", "").unwrap()));
        let e = g("Edit", json!({ "file_path": "C:\\a\\prova.txt", "old_string": "prima", "new_string": "dopo", "replace_all": true }));
        assert_eq!(e.testo, format!("C:\\a\\prova.txt\n- prima\n+ dopo\n{}", tr("(in tutto il file)")));
        let c = |p| in_casa(p, "C:\\Users\\Al");
        assert_eq!([c("C:/users/al/x.txt"), c("C:\\Users\\Alba\\x"), c("C:\\Users\\Al"), c("è")], ["~/x.txt", "C:\\Users\\Alba\\x", "C:\\Users\\Al", "è"]);
        let m = g("mcp__github__create_issue", json!({ "title": "Ciao", "n": 3 }));
        assert!(m.testo.starts_with("github · create_issue\n") && m.testo.contains("title: Ciao") && m.testo.contains("n: 3"));
        // Un "command" o un "url" non nascondono di chi sono, né il resto
        let m = g("mcp__ssh__exec", json!({ "command": "ls", "host": "produzione" }));
        assert_eq!((m.che, m.testo.as_str()), (Che::Altro, "ssh · exec\ncommand: ls\nhost: produzione"));
        assert_eq!(g("mcp__api__delete", json!({ "url": "https://a.it" })).testo, "api · delete\nurl: https://a.it");
        // WebFetch passa anche altro: si vede tutto
        assert_eq!(g("WebFetch", json!({ "url": "https://a.it" })).testo, "https://a.it");
        assert!(g("WebFetch", json!({ "url": "https://a.it", "prompt": "leggi" })).testo.contains("prompt: leggi"));
        assert!(comando("ls").stessa(&Richiesta::da_t3("command", "ls", "").unwrap()));
        assert!(!g("ExitPlanMode", json!({ "plan": "1" })).intera);
        assert!(Richiesta::dal_gancio(&json!({ "hook_event_name": "Notification" })).is_none());
        assert_eq!(g("Bash", json!({ "command": "ls", "description": "elenca", "dangerouslyDisableSandbox": true, "cwd": "C:\\" })).testo, format!("ls\n{}\ncwd: C:\\", tr("(fuori dalla sandbox)")));
    }

    #[test]
    fn le_domande_semplici_si_scelgono_da_qui() {
        let q = |n: usize, tante: bool| json!({ "question": "Che colore?", "header": "Colore", "multiSelect": tante, "options": (0..n).map(|i| json!({ "label": format!("c{i}"), "description": "" })).collect::<Vec<_>>() });
        let g = |d: Value| ascoltata(Richiesta::dal_gancio(&json!({ "tool_name": "AskUserQuestion", "tool_input": { "questions": d } })).unwrap());
        let r = g(json!([q(3, false)]));
        assert_eq!((scheda(&r).modo, r.scelte.len()), (Modo::Scegli, 3));
        for d in [json!([q(3, true)]), json!([q(5, false)]), json!([q(0, false)]), json!([q(2, false), q(2, false)])] {
            let r = g(d);
            assert!(scheda(&r).modo == Modo::Leggi && r.scelte.is_empty());
        }
        // Una risposta che non si leggerebbe per intero si sceglie nella chat
        let lunga = g(json!([{ "question": "Quale?", "options": [{ "label": "una risposta molto lunga ".repeat(5) }] }]));
        assert_eq!(scheda(&lunga).modo, Modo::Leggi);
        assert!(Richiesta::da_t3("", "", &json!([q(2, false)]).to_string()).unwrap().che == Che::Domanda);
        assert!(Richiesta::da_t3("command", " ", "").is_none());
    }

    #[test]
    fn di_copilot_si_legge_il_comando_e_la_modifica() {
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        // Come li manda davvero Copilot CLI 1.0.129
        let g = |n: &str, a: Value| Richiesta::dal_gancio(&json!({ "hookName": "permissionRequest", "toolName": n, "toolInput": a })).unwrap();
        let c = g("powershell", json!({ "command": "npm test", "description": "prove", "detach": true }));
        assert_eq!((c.che, c.testo.as_str()), (Che::Comando, "npm test\ndetach: true"));
        let modifica = "\ndiff --git a/C:/x/a.txt b/C:/x/a.txt\nindex 0000000..0000000 100644\n--- a/C:/x/a.txt\n+++ b/C:/x/a.txt\n@@ -1,2 +1,2 @@\n contorno\n-alpha\n+--- beta\n";
        let e = g("edit", json!({ "file_path": "C:\\x\\a.txt", "diff": modifica }));
        assert_eq!((e.che, e.testo.as_str(), e.intera), (Che::File, "C:\\x\\a.txt\n- alpha\n+ --- beta", true));
        let vuoto = "\ndiff --git a/C:/x/n b/C:/x/n\ncreate file mode 100644\nindex 0000000..0000000\n--- a/dev/null\n+++ b/C:/x/n\n";
        assert_eq!(g("edit", json!({ "file_path": "C:\\x\\n", "diff": vuoto })).testo, format!("C:\\x\\n\n{}", tr("(file vuoto)")));
        // Un altro file nello stesso diff si vede, uno binario non si approva da qui
        let due = format!("{modifica}diff --git a/C:/y b/C:/y\nBinary files a/C:/y and b/C:/y differ\n");
        let r = g("edit", json!({ "file_path": "C:\\x\\a.txt", "diff": due }));
        assert!(!r.intera && r.testo.contains("→ C:/y\nBinary files"), "{}", r.testo);
        assert_eq!(g("web_fetch", json!({ "url": "https://a.it" })).testo, "https://a.it");
        assert_eq!(g("github-create_issue", json!({ "title": "Ciao" })).testo, "github-create_issue\ntitle: Ciao");
        let v = json!({ "toolName": "powershell", "toolInput": { "command": "ls" } });
        assert_eq!(risposta(&v, SI), Some(json!({ "behavior": "allow" })));
        assert_eq!(risposta(&v, NO).unwrap()["behavior"], "deny");
        assert!(risposta(&v, "0").is_none());
    }

    #[test]
    fn la_risposta_riguarda_proprio_quella_richiesta() {
        let v = json!({ "tool_name": "AskUserQuestion", "tool_input": { "questions": [{ "question": "Quale?", "options": [{ "label": "A" }, { "label": "B" }] }], "altro": 1 } });
        let d = |r: &str| risposta(&v, r).map(|x| x["hookSpecificOutput"]["decision"].clone());
        assert_eq!(d(SI).unwrap(), json!({ "behavior": "allow" }));
        assert_eq!(d(NO).unwrap()["behavior"], "deny");
        let b = d("1").unwrap();
        assert_eq!((&b["updatedInput"]["answers"]["Quale?"], &b["updatedInput"]["altro"]), (&json!("B"), &json!(1)));
        assert!(d("7").is_none() && d("boh").is_none() && d("").is_none());
    }
}
