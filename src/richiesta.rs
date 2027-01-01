//! Cosa chiede un agente quando si ferma, e come gli si risponde dal notch.
//!
//! La regola è una: si può dire di sì solo a quello che si vede per intero. Una richiesta troppo lunga per la
//! bolla, o con dentro qualcosa che non si vede, manda nella chat.
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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

impl Richiesta {
    pub fn nuova(che: Che, testo: &str) -> Self {
        let (mut testo, nascosti) = pulisci(testo);
        let lungo = testo.chars().count() > MASSIMO;
        if lungo {
            testo = testo.chars().take(MASSIMO).collect();
        }
        Self { che, testo, intera: !nascosti && !lungo, scelte: Vec::new(), ascolta: None }
    }

    /// Da quello che l'agente racconta al gancio: lo strumento che vuole usare e con che argomenti.
    pub fn dal_gancio(v: &Value) -> Option<Self> {
        let (nome, a) = (v["tool_name"].as_str().filter(|n| !n.is_empty())?, &v["tool_input"]);
        let s = |k: &str| a[k].as_str().unwrap_or_default();
        let righe = |k: &str| match s(k).lines().count() {
            1 => tr("1 riga").to_string(),
            n => tf("{} righe", &[&n]),
        };
        let file = || in_casa(s("file_path"), &std::env::var("USERPROFILE").unwrap_or_default());
        let r = match nome {
            "AskUserQuestion" => return Self::da_domande(&a["questions"]),
            "ExitPlanMode" => {
                // Un piano va letto prima di dire di sì
                let mut r = Self::nuova(Che::Altro, tr("Il piano è pronto da leggere"));
                r.intera = false;
                r
            }
            "apply_patch" => Self::nuova(Che::File, &da_patch(s("command"), &std::env::var("USERPROFILE").unwrap_or_default())),
            _ if !s("command").is_empty() => {
                let fuori = if a["dangerouslyDisableSandbox"] == true { format!("\n{}", tr("(fuori dalla sandbox)")) } else { String::new() };
                Self::nuova(Che::Comando, &format!("{}{fuori}", s("command")))
            }
            "Write" => Self::nuova(Che::File, &format!("{}\n{}", file(), tf("scrive {}", &[&righe("content")]))),
            "Edit" => Self::nuova(Che::File, &format!("{}\n{}", file(), tf("toglie {}, ne mette {}", &[&righe("old_string"), &righe("new_string")]))),
            _ if a.as_object().is_some_and(|o| o.len() == 1) && !s("url").is_empty() => Self::nuova(Che::Altro, s("url")),
            _ => {
                // Di uno strumento che non si conosce si dice tutto quello che gli viene passato
                let nome = nome.strip_prefix("mcp__").unwrap_or(nome).replace("__", " · ");
                let campi = a.as_object().into_iter().flatten().map(|(k, v)| format!("\n{k}: {}", v.as_str().map_or_else(|| v.to_string(), String::from)));
                Self::nuova(Che::Altro, &format!("{nome}{}", campi.collect::<String>()))
            }
        };
        Some(r)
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

    /// Impagina la richiesta in uno spazio alto così.
    pub fn scheda(&self, spazio: f32) -> Scheda {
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
        Scheda { alta: righe.len() as f32 * RIGA + 2.0 * BORDO + sotto(modo) + 10.0, righe, modo }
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

/// Le modifiche di Codex: una riga per file. Quello che non si riconosce si mostra com'è.
fn da_patch(p: &str, casa: &str) -> String {
    let mut v: Vec<(String, usize, usize)> = Vec::new();
    for l in p.lines() {
        if let Some((che, file)) = l.strip_prefix("*** ").and_then(|l| l.split_once(": ")) {
            let file = in_casa(file.trim(), casa);
            match che {
                "Add File" => v.push((tf("crea {}", &[&file]), 0, 0)),
                "Delete File" => v.push((tf("elimina {}", &[&file]), 0, 0)),
                "Update File" => v.push((file, 0, 0)),
                "Move to" if !v.is_empty() => v.last_mut().unwrap().0 += &format!(" → {file}"),
                _ => return p.into(),
            }
        } else if let Some(u) = v.last_mut() {
            u.1 += l.starts_with('+') as usize;
            u.2 += l.starts_with('-') as usize;
        }
    }
    if v.is_empty() {
        return p.into();
    }
    let righe = v.into_iter().map(|(f, piu, meno)| if piu + meno == 0 { f } else { format!("{f}  +{piu} −{meno}") });
    righe.collect::<Vec<_>>().join("\n")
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

impl Scheda {
    /// Quanto è larga la riga più lunga, in caratteri.
    pub fn colonne(&self) -> usize {
        self.righe.iter().map(|r| r.chars().map(posti).sum()).max().unwrap_or(0)
    }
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

/// Quello che il gancio risponde a Claude Code. `v` è la richiesta così come è arrivata: si approva quella e non altro.
pub fn risposta(v: &Value, detto: &str) -> Option<Value> {
    let d = match detto {
        SI => json!({ "behavior": "allow" }),
        NO => json!({ "behavior": "deny", "message": "The user declined this request." }),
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

    #[test]
    fn le_modifiche_di_codex_si_leggono() {
        let p = "*** Begin Patch\n*** Update File: C:\\u\\io\\a.txt\n@@\n-uno\n+due\n+tre\n*** Add File: b.txt\n+ciao\n*** Delete File: c.txt\n*** Update File: d.txt\n*** Move to: e.txt\n*** End Patch";
        assert_eq!(da_patch(p, r"C:\u\io"), format!("~\\a.txt  +2 −1\n{}  +1 −0\n{}\nd.txt → e.txt", tf("crea {}", &[&"b.txt"]), tf("elimina {}", &[&"c.txt"])));
        for strano in ["", "rm -rf /", "*** Begin Patch\n*** Altro File: x\n"] {
            assert_eq!(da_patch(strano, ""), strano);
        }
        let r = Richiesta::dal_gancio(&json!({ "tool_name": "apply_patch", "tool_input": { "command": p } })).unwrap();
        assert!(r.che == Che::File && r.intera);
    }

    #[test]
    fn si_dice_di_si_solo_a_quello_che_si_vede_tutto() {
        let r = comando("npm test");
        assert_eq!((r.che, r.scheda(182.0).modo, r.scheda(182.0).righe), (Che::Comando, Modo::Consenti, vec!["npm test".to_string()]));
        // Senza nessuno che ascolta si guarda e basta
        assert_eq!(Richiesta { ascolta: None, ..r }.scheda(182.0).modo, Modo::Guarda);
        // Troppo lungo, spinto in fondo da righe vuote, o con dentro qualcosa che non si vede
        for c in ["x ".repeat(400), format!("ls{}rm -rf /", "\n".repeat(30)), "ls \u{202e}fr- mr".into(), "a\u{200b}b".into(), "ls\u{8}\u{8}rm".into(), "y".repeat(9000)] {
            let r = comando(&c);
            let s = r.scheda(182.0);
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
        let g = |n: &str, a: Value| Richiesta::dal_gancio(&json!({ "tool_name": n, "tool_input": a })).unwrap();
        let w = g("Write", json!({ "file_path": "C:\\a\\prova.txt", "content": "1\n2" }));
        assert!(w.che == Che::File && w.testo.starts_with("C:\\a\\prova.txt\n") && w.testo.contains('2'));
        assert!(w.stessa(&Richiesta::da_t3("file-change", "prova.txt", "").unwrap()));
        assert!(!w.stessa(&Richiesta::da_t3("file-change", "altro.txt", "").unwrap()));
        let c = |p| in_casa(p, "C:\\Users\\Al");
        assert_eq!([c("C:/users/al/x.txt"), c("C:\\Users\\Alba\\x"), c("C:\\Users\\Al"), c("è")], ["~/x.txt", "C:\\Users\\Alba\\x", "C:\\Users\\Al", "è"]);
        let m = g("mcp__github__create_issue", json!({ "title": "Ciao", "n": 3 }));
        assert!(m.testo.starts_with("github · create_issue\n") && m.testo.contains("title: Ciao") && m.testo.contains("n: 3"));
        // WebFetch passa anche altro: si vede tutto
        assert_eq!(g("WebFetch", json!({ "url": "https://a.it" })).testo, "https://a.it");
        assert!(g("WebFetch", json!({ "url": "https://a.it", "prompt": "leggi" })).testo.contains("prompt: leggi"));
        assert!(comando("ls").stessa(&Richiesta::da_t3("command", "ls", "").unwrap()));
        assert!(!g("ExitPlanMode", json!({ "plan": "1" })).intera);
        assert!(Richiesta::dal_gancio(&json!({ "hook_event_name": "Notification" })).is_none());
        assert!(g("Bash", json!({ "command": "ls", "dangerouslyDisableSandbox": true })).testo.lines().count() == 2);
    }

    #[test]
    fn le_domande_semplici_si_scelgono_da_qui() {
        let q = |n: usize, tante: bool| json!({ "question": "Che colore?", "header": "Colore", "multiSelect": tante, "options": (0..n).map(|i| json!({ "label": format!("c{i}"), "description": "" })).collect::<Vec<_>>() });
        let g = |d: Value| ascoltata(Richiesta::dal_gancio(&json!({ "tool_name": "AskUserQuestion", "tool_input": { "questions": d } })).unwrap());
        let r = g(json!([q(3, false)]));
        assert_eq!((r.scheda(182.0).modo, r.scelte.len()), (Modo::Scegli, 3));
        for d in [json!([q(3, true)]), json!([q(5, false)]), json!([q(0, false)]), json!([q(2, false), q(2, false)])] {
            let r = g(d);
            assert!(r.scheda(182.0).modo == Modo::Leggi && r.scelte.is_empty());
        }
        assert!(Richiesta::da_t3("", "", &json!([q(2, false)]).to_string()).unwrap().che == Che::Domanda);
        assert!(Richiesta::da_t3("command", " ", "").is_none());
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
