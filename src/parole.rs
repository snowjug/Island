//! Testi delle canzoni a tempo, da lrclib.net. Spenti finché non si accendono: per cercarli vanno mandati
//! titolo e artista del brano. Restano solo in memoria.
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::state::{AppData, MediaInfo, SharedData};

#[derive(Debug, PartialEq)]
pub struct Parole {
    chiave: String,
    /// Secondi dall'inizio e riga
    righe: Vec<(f32, String)>,
}

fn chiave(m: &MediaInfo) -> String {
    format!("{}\n{}", m.title, m.artist)
}

/// "[01:12.34][02:03]riga": la stessa riga può tornare più volte.
fn leggi(s: &str) -> Vec<(f32, String)> {
    let mut v = Vec::new();
    for riga in s.lines() {
        let (mut resto, mut tempi) = (riga.trim(), Vec::new());
        while let Some((dentro, dopo)) = resto.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some((m, s)) = dentro.split_once(':') else { break };
            let (Ok(m), Ok(s)) = (m.parse::<f32>(), s.replace(',', ".").parse::<f32>()) else { break };
            tempi.push(m * 60.0 + s);
            resto = dopo.trim_start();
        }
        v.extend(tempi.into_iter().map(|t| (t, resto.trim().to_string())));
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// La riga che si canta adesso; None nelle pause e quando non c'è il testo.
pub fn adesso(d: &AppData) -> Option<&str> {
    let p = d.parole.as_ref().filter(|_| d.config.parole)?;
    // Un filo in anticipo: si legge prima di sentire
    let t = d.media.position_secs + 0.30;
    let i = p.righe.partition_point(|r| r.0 <= t).checked_sub(1)?;
    (p.chiave == chiave(&d.media)).then(|| p.righe[i].1.as_str()).filter(|r| !r.is_empty())
}

/// Nei video del browser il titolo porta dietro di tutto: "Artista - Brano (Official Video)".
fn pulito(titolo: &str, artista: &str) -> (String, String) {
    let mut t = String::new();
    let mut resto = titolo;
    while let Some(i) = resto.find(['(', '[']) {
        let chiude = if resto[i..].starts_with('(') { ')' } else { ']' };
        let Some(f) = resto[i..].find(chiude) else { break };
        let dentro = resto[i..i + f].to_lowercase();
        t.push_str(&resto[..i]);
        if !["official", "video", "audio", "lyric", "remaster", "visualizer", "hd", "4k", "testo"].iter().any(|p| dentro.contains(p)) {
            t.push_str(&resto[i..=i + f]);
        }
        resto = &resto[i + f + 1..];
    }
    t.push_str(resto);
    let a = artista.trim_end_matches(" - Topic").trim_end_matches("VEVO").trim();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.split_once(" - ") {
        // "Artista - Brano": vale quello scritto nel titolo, il canale può essere di chiunque
        Some((x, y)) if !x.is_empty() && !y.is_empty() && !y.to_lowercase().contains("remaster") => (y.trim().into(), x.trim().into()),
        Some((x, y)) if y.to_lowercase().contains("remaster") => (x.trim().into(), a.into()),
        _ => (t, a.into()),
    }
}

/// Fra i risultati quello sincronizzato che dura più o meno uguale.
fn scegli(v: &Value, durata: f32) -> Option<String> {
    v.as_array()?.iter()
        .filter_map(|x| Some((x.get("syncedLyrics")?.as_str().filter(|s| !s.is_empty())?, x.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as f32)))
        .map(|(s, l)| (s, if durata > 1.0 { (l - durata).abs() } else { 0.0 }))
        .filter(|x| x.1 <= 4.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0.to_string())
}

/// Err = rete assente, si riprova; Ok(None) = quel brano non c'è.
fn cerca(m: &MediaInfo) -> Result<Option<String>, ()> {
    let (t, a) = pulito(&m.title, &m.artist);
    if t.is_empty() || a.is_empty() {
        return Ok(None);
    }
    let r = ureq::get("https://lrclib.net/api/search")
        .timeout(Duration::from_secs(10))
        .set("User-Agent", concat!("LiquidNotch/", env!("CARGO_PKG_VERSION")))
        .query("track_name", &t)
        .query("artist_name", &a)
        .call();
    match r {
        Ok(r) => Ok(r.into_json::<Value>().ok().and_then(|v| scegli(&v, m.duration_secs))),
        Err(ureq::Error::Status(c, _)) if c < 500 && c != 429 => Ok(None),
        Err(_) => Err(()),
    }
}

pub fn avvia(data: SharedData) {
    std::thread::spawn(move || {
        let (mut fatta, mut vista) = (String::new(), String::new());
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let Ok(m) = data.lock().map(|g| (g.config.parole && g.media.playing && !g.media.title.is_empty()).then(|| MediaInfo { album_art: None, ..g.media.clone() })) else { return };
            let Some(m) = m else { continue };
            let k = chiave(&m);
            // I lettori aggiornano titolo e artista a pezzi: si cerca quando stanno fermi, una volta per brano
            if k == fatta || std::mem::replace(&mut vista, k.clone()) != k || m.duration_secs < 1.0 {
                continue;
            }
            match cerca(&m) {
                Ok(s) => {
                    let righe = s.map(|s| leggi(&s)).unwrap_or_default();
                    if let Ok(mut g) = data.lock() {
                        g.parole = (!righe.is_empty()).then(|| Arc::new(Parole { chiave: k.clone(), righe }));
                    }
                    fatta = k;
                    crate::sveglia();
                }
                Err(()) => std::thread::sleep(Duration::from_secs(20)),
            }
        }
    });
}

#[cfg(any(test, feature = "banco"))]
pub fn finte(m: &MediaInfo, s: &str) -> Arc<Parole> {
    Arc::new(Parole { chiave: chiave(m), righe: leggi(s) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segue_il_tempo_e_tace_nelle_pause() {
        let mut d = AppData::default();
        d.config.parole = true;
        (d.media.title, d.media.artist) = ("Brano".into(), "Tizio".into());
        d.parole = Some(finte(&d.media, "[ar:Tizio]\n[00:10.00]prima\n[00:05.50][00:20,00] ritornello\n[00:15.00]\n"));
        let mut a = |t: f32| {
            d.media.position_secs = t;
            adesso(&d).map(String::from)
        };
        assert_eq!([a(1.0), a(5.4), a(12.0), a(16.0), a(30.0)], [None, Some("ritornello".into()), Some("prima".into()), None, Some("ritornello".into())]);
        d.media.title = "Un altro".into();
        assert_eq!(adesso(&d), None, "le parole di prima non valgono per il brano nuovo");
    }

    #[test]
    fn ripulisce_i_titoli_dei_video() {
        let p = |t: &str, a: &str| pulito(t, a);
        assert_eq!(p("The Band - Song Name (Official Video) [HD]", "Canale"), ("Song Name".into(), "The Band".into()));
        assert_eq!(p("Song (feat. Someone)", "The Band - Topic"), ("Song (feat. Someone)".into(), "The Band".into()));
        assert_eq!(p("Song - 2011 Remaster", "The Band"), ("Song".into(), "The Band".into()));
    }

    #[test]
    fn prende_quello_della_durata_giusta() {
        let v = serde_json::json!([{"syncedLyrics": null, "duration": 200}, {"syncedLyrics": "[00:01]no", "duration": 260}, {"syncedLyrics": "[00:01]sì", "duration": 201.0}]);
        assert_eq!(scegli(&v, 200.0).as_deref(), Some("[00:01]sì"));
        assert_eq!(scegli(&v, 100.0), None);
    }

    /// Dal vivo: `cargo test -- --ignored lrclib`
    #[test]
    #[ignore]
    fn lrclib_risponde() {
        let m = MediaInfo { title: "Bohemian Rhapsody - Remastered 2011".into(), artist: "Queen".into(), duration_secs: 354.0, ..Default::default() };
        let r = leggi(&cerca(&m).unwrap().unwrap());
        assert!(r.len() > 20, "{r:?}");
    }
}
