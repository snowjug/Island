//! Banco di hello: esegue un copione fisso fuori schermo e salva i fotogrammi, senza finestre.
use std::sync::Arc;
use std::time::Instant;

use crate::animation::{HitId, MotionState};
use crate::monitors::backdrop::process_backdrop;
use crate::renderer::Renderer;
use crate::state::*;
use crate::theme::{CANVAS_H, CANVAS_W};

const HZ: f32 = 164.0;

fn dati(sfondo: &[u8], w: u32, h: u32) -> AppData {
    let p = process_backdrop(sfondo, (w * 4) as usize, w, h, 0, 0, w, h, 4, 16.0 * w as f32 / CANVAS_W, 1.35);
    let mut d = AppData::default();
    d.config.style = NotchStyle::FloatingPill;
    d.config.glass_theme = if std::env::var_os("CRISTALLO").is_some() { GlassTheme::Crystal } else { GlassTheme::Smoked };
    d.backdrop.available = true;
    d.backdrop.frame = Some(BackdropFrame {
        id: 1,
        origin_x: 0,
        origin_y: 0,
        phys_w: w,
        phys_h: h,
        width: p.width,
        height: p.height,
        bgra_premul: Arc::new(p.bgra_premul),
        sharp_w: p.sharp_w,
        sharp_h: p.sharp_h,
        sharp_bgra: Arc::new(p.sharp_bgra),
        avg_luma: p.avg_luma,
    });
    d.clock_hhmm = "21:47".into();
    d.date_short = "Sun 27 Dec".into();
    d.gpu = GpuStats {
        available: true,
        name: "RTX 5070".into(),
        temp_c: 52,
        util_pct: 37,
        power_w: 118,
        fan_pct: 34,
        vram_used_gb: 4.8,
        vram_total_gb: 12.0,
    };
    d.cpu_pct = 23;
    d.cpu_temp = Some(56);
    d.ram_used_gb = 14.2;
    d.ram_total_gb = 32.0;
    d.ram_pct = 44;
    for i in 0..32 {
        let f = i as f32;
        d.cpu_history.push(24.0 + 14.0 * (f * 0.5).sin());
        d.gpu_history.push(38.0 + 20.0 * (f * 0.33).cos());
        d.watt_history.push(110.0 + 40.0 * (f * 0.4).sin());
        d.net_history.push(30.0 + 26.0 * (f * 0.7).sin());
    }
    d.net_down_mbps = 48.0;
    d.net_up_mbps = 6.0;
    d.disks = vec![DiskInfo { mount: "C:".into(), free_gb: 412.0, total_gb: 1000.0 }];
    d.weather.available = true;
    d.weather.temp_c = 6;
    d.weather.min_c = 1;
    d.weather.max_c = 9;
    d.weather.is_day = false;
    d.weather.desc = "Sereno".into();
    d.audio.volume = 0.62;
    d.audio.active_device_name = "PRO X 2".into();
    d.audio.devices = vec![
        AudioDeviceInfo { id: "a".into(), name: "PRO X 2".into(), is_default: true },
        AudioDeviceInfo { id: "b".into(), name: "Odyssey G5".into(), is_default: false },
    ];
    d.audio.sessions = vec![AppAudioSession { pid: std::process::id(), name: "Spotify".into(), volume: 0.8, muted: false, active: true }];
    d.mic = MicState { available: true, name: "PRO X 2".into(), volume: 0.7, muted: false, peak: 0.0 };
    d.brightness.available = true;
    d.brightness.level = 0.8;
    let n = 96u32;
    let mut art = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let disco = ((fx - 0.62).powi(2) + (fy - 0.4).powi(2)).sqrt() < 0.24;
            let (r, g, b) = if disco { (255.0, 214.0, 150.0) } else { (210.0 - 120.0 * fy, 60.0 + 40.0 * fx, 130.0 + 90.0 * fy) };
            art.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
        }
    }
    d.media = MediaInfo {
        has_session: true,
        playing: false,
        title: "Midnight Harbour".into(),
        artist: "The Example Band".into(),
        album: "Banco".into(),
        source_app: "Spotify".into(),
        app: "Spotify.exe".into(),
        position_secs: 74.0,
        duration_secs: 212.0,
        can_seek: true,
        album_art: Some(AlbumArt { id: 1, width: n, height: n, bgra_premul: Arc::new(art) }),
        accent_rgb: [232, 96, 160],
    };
    d
}

/// PILLOLA=80 PANNELLO=100: le due dimensioni, mai oltre 100 perché lo sfondo è quello.
fn taglia(nome: &str) -> u32 {
    std::env::var(nome).ok().and_then(|s| s.parse().ok()).unwrap_or(100)
}

pub fn esegui(sfondo_path: &str, out: &str) {
    // SCALA=2 per foto nitide: anche lo sfondo dev'essere grande il doppio
    let scala: f32 = std::env::var("SCALA").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let (w, h) = ((CANVAS_W * scala) as u32, (CANVAS_H * scala) as u32);
    let sfondo = if std::env::var_os("FILM").is_some() { vec![255; (w * h * 4) as usize] } else { std::fs::read(sfondo_path).expect("sfondo") };
    assert_eq!(sfondo.len(), (w * h * 4) as usize, "lo sfondo deve essere {w}x{h} bgra");
    std::fs::create_dir_all(out).unwrap();
    crate::lingua::imposta(if std::env::var_os("ITALIANO").is_some() { crate::lingua::Lingua::Italiano } else { crate::lingua::Lingua::English });
    let mut d = dati(&sfondo, w, h);
    if std::env::var_os("FINESTRA").is_some() {
        d.novita = crate::aggiorna::finta("1.3.0", crate::aggiorna::Stato::Fermo);
        d.config.t3 = true;
        d.config.in_vista = vec![crate::voci::Voce::Gpu, crate::voci::Voce::Cpu, crate::voci::Voce::Agente];
        let l = |minuti, usato| crate::agenti::Limite { minuti, usato, azzera: Some(crate::t3::adesso() + 9000) };
        d.agenti = ["Claude", "Codex"].map(|n| crate::agenti::Agente { nome: n.into(), gruppo: String::new(), istanza: String::new(), letto: 0, limiti: vec![l(300, 44.0), l(10080, 57.0)] }).to_vec();
        let d = Arc::new(std::sync::Mutex::new(d));
        for sez in 0..9 {
            let (px, w, h) = crate::finestra::foto(d.clone(), sez, scala);
            std::fs::write(format!("{out}/finestra_{sez}.png"), encode_premul_bgra_to_png(&px, w, h)).unwrap();
        }
        use crate::aggiorna::{finta, Guaio, Novita, Stato};
        let nuova = |s| finta("1.3.0", s);
        let sola = |stato| Novita { stato, uscita: None };
        for (i, n) in [
            sola(Stato::Fermo), sola(Stato::Cerco), sola(Stato::Attuale), sola(Stato::Fallito(Guaio::Rete)), nuova(Stato::Scarico(43)),
            nuova(Stato::Fallito(Guaio::Rete)), nuova(Stato::Fallito(Guaio::Zip)), nuova(Stato::Fallito(Guaio::Cartella)), nuova(Stato::Fallito(Guaio::Avvio)),
        ].into_iter().enumerate() {
            d.lock().unwrap().novita = n;
            let (px, w, h) = crate::finestra::foto(d.clone(), crate::finestra::INFORMAZIONI, scala);
            std::fs::write(format!("{out}/versione_{i}.png"), encode_premul_bgra_to_png(&px, w, h)).unwrap();
        }
        return;
    }
    if std::env::var_os("FILM").is_some() {
        return film(d, w, h, scala);
    }
    let mut r = Renderer::new((96.0 * scala) as u32, taglia("PILLOLA"), taglia("PANNELLO")).expect("renderer");
    let mut m = MotionState::new();
    let mut tab = ActiveTab::ControlCenter;
    let mut aperto = false;
    let mut hover: Option<HitId> = None;
    let (mut mixer, mut pannello_notif) = (false, false);

    if std::env::var_os("VERE").is_some() {
        return notifiche_vere(&sfondo, out, d, r);
    }
    if std::env::var_os("SENZA_CITTA").is_some() {
        d.weather = Default::default();
        d.weather.desc = crate::state::SENZA_CITTA.into();
    }
    if std::env::var_os("RIPIANO").is_some() {
        return ripiano(&sfondo, out, d, r);
    }
    if std::env::var_os("PILLOLE").is_some() {
        return pillole(&sfondo, out, d, r);
    }
    if std::env::var_os("NOVITA").is_some() {
        return novita(&sfondo, out, d, r);
    }
    if std::env::var_os("ATTIVITA").is_some() {
        return attivita(&sfondo, out, d, r, m);
    }

    // (ms dall'inizio, evento)
    let eventi: &[(u32, &str)] = &[
        (300, "apri"), (1200, "media"), (1900, "sistema"), (2600, "timer"), (3300, "centro"),
        (3700, "clic"), (4300, "chiudi"), (5000, "musica"), (6000, "notifica"), (7600, "volume"),
        (9800, "timer_on"), (11200, "apri"), (12000, "chiudi"),
        (13000, "timer_off"), (13500, "apri"), (13900, "mixer"), (14900, "notifiche"), (15900, "chiudi"),
        (16700, "bordo"), (17800, "apri"), (18900, "chiudi"),
    ];
    let foto: &[u32] = &[
        280, 330, 360, 400, 450, 520, 1150, 1240, 1290, 1360, 1850, 1960, 2550, 2660, 3250, 3740,
        3800, 3880, 4340, 4390, 4450, 4540, 4900, 5080, 5900, 6040, 6090, 6150, 6240, 7000, 7640,
        7700, 8300, 9860, 9920, 10000, 11100, 11260, 12080, 12900,
        13450, 14000, 14080, 14800, 14960, 15040, 15800, 17700, 17900, 18000, 18800,
    ];
    let (mut ie, mut ifo) = (0, 0);
    let (mut tempi, mut n) = (Vec::new(), 0u32);
    while ifo < foto.len() {
        let ms = (n as f32 * 1000.0 / HZ) as u32;
        while ie < eventi.len() && ms >= eventi[ie].0 {
            match eventi[ie].1 {
                "apri" => aperto = true,
                "chiudi" => aperto = false,
                "media" => tab = ActiveTab::Media,
                "sistema" => tab = ActiveTab::Monitor,
                "timer" => tab = ActiveTab::Timer,
                "centro" => tab = ActiveTab::ControlCenter,
                "clic" => {
                    hover = Some(HitId::ActSnip);
                    m.trigger_press(HitId::ActSnip, 400.0, 150.0);
                    m.set_cursor(400.0, 150.0, true);
                }
                "musica" => {
                    hover = None;
                    m.set_cursor(0.0, 0.0, false);
                    d.media.playing = true;
                }
                "notifica" => {
                    d.notifications.available = true;
                    d.notifications.latest_seq += 1;
                    d.notifications.unread_count = 2;
                    d.notifications.items = vec![NotificationItem {
                        id: 9,
                        app_id: "com.squirrel.Discord.Discord".into(),
                        app_name: "Discord".into(),
                        app_accent_rgb: [88, 101, 242],
                        title: "Alex".into(),
                        body: "Are we still on for tonight at 8?".into(),
                        time_hhmm: "21:47".into(),
                        arrival_unix: 0,
                        read: false, attiva: String::new(), protocollo: false,
                    }];
                    for (i, (a, n)) in [("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "WhatsApp"), ("MSEdge", "Edge"), ("nessuna", "Sistema")].into_iter().enumerate() {
                        let mut x = d.notifications.items[0].clone();
                        (x.id, x.app_id, x.app_name, x.title) = (i as u64, a.into(), n.into(), format!("Prova {n}"));
                        d.notifications.items.push(x);
                    }
                }
                "volume" => {
                    m.dismiss_hud();
                    d.audio.volume = 0.78;
                    d.audio.hud_seq += 1;
                }
                "timer_off" => d.timer.running = false,
                "mixer" => {
                    tab = ActiveTab::ControlCenter;
                    mixer = true;
                }
                "notifiche" => pannello_notif = true,
                "bordo" => {
                    d.config.style = NotchStyle::BezelNotch;
                    d.media.playing = false;
                }
                "timer_on" => {
                    d.timer.running = true;
                    d.timer.remaining_secs = 1187;
                }
                _ => {}
            }
            ie += 1;
        }
        if d.media.playing {
            let t = n as f32 / HZ;
            d.audio.peak = 0.45 + 0.3 * (t * 7.0).sin().abs();
            for i in 0..5 {
                d.audio.bands[i] = (0.45 + 0.45 * (t * (5.0 + i as f32 * 1.7) + i as f32).sin()).clamp(0.0, 1.0);
            }
        }
        m.sync_targets(aperto, tab, pannello_notif, mixer, false, false, false, &d, None, None, None, None);
        m.step_dt(1.0 / HZ, hover, false, &d);
        let t0 = Instant::now();
        r.render_and_present(0, 0, tab, pannello_notif, mixer, None, &m, &d);
        tempi.push((m.w.vel.abs() + m.h.vel.abs() > 85.0, t0.elapsed().as_secs_f64() * 1000.0));
        if ms >= foto[ifo] {
            scatta(&r, &sfondo, out, foto[ifo]);
            ifo += 1;
        }
        n += 1;
    }
    let stat = |morph: bool| {
        let mut v: Vec<f64> = tempi.iter().skip(20).filter(|t| t.0 == morph).map(|t| t.1).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
        format!("n {} media {:.2} ms  p99 {:.2}  max {:.2}", v.len(), m, v[v.len() * 99 / 100], v[v.len() - 1])
    };
    std::fs::write(format!("{out}/tempi.txt"), format!("in movimento: {}\nda fermo:     {}\n", stat(true), stat(false))).unwrap();
}

fn scatta(r: &Renderer, sfondo: &[u8], out: &str, ms: u32) {
    scatta_in(r, sfondo, &format!("{out}/{ms:05}.png"));
}

fn scatta_in(r: &Renderer, sfondo: &[u8], file: &str) {
    let px = r.leggi_pixel();
    let mut fin = sfondo.to_vec();
    for (o, s) in fin.chunks_exact_mut(4).zip(px.chunks_exact(4)) {
        let ia = 255 - s[3] as u32;
        for c in 0..3 {
            o[c] = (s[c] as u32 + (o[c] as u32 * ia + 127) / 255).min(255) as u8;
        }
        o[3] = 255;
    }
    std::fs::write(file, encode_premul_bgra_to_png(&fin, r.phys_size().0 as u32, r.phys_size().1 as u32)).unwrap();
}

/// Copione del ripiano: vuoto, file che passano sopra, rilascio, molti file, scorrimento, chiuso con la bolla.
fn ripiano(sfondo: &[u8], out: &str, mut d: AppData, mut r: Renderer) {
    let voce = |id: u64, p: &str| crate::ripiano::Voce { id, percorso: p.into(), nome: p.rsplit('\\').next().unwrap().into() };
    let tutti = [
        "C:\\Windows\\Web\\Wallpaper\\Windows\\img0.jpg", "C:\\Windows\\Web\\Screen\\img100.jpg", "C:\\Windows\\explorer.exe",
        "C:\\Windows\\Media", "C:\\Windows\\win.ini", "C:\\Windows\\Web\\Screen\\img103.jpg", "C:\\Windows\\System32\\license.rtf",
    ];
    let mut m = MotionState::new();
    let foto = [600u32, 900, 1300, 1620, 1700, 1800, 2400, 3100, 3700, 4600, 4800, 5000, 5200, 5400, 5600];
    let (mut n, mut ifo, mut passo) = (0u32, 0, 0);
    let mut hover = None;
    while ifo < foto.len() {
        let ms = (n as f32 * 1000.0 / HZ) as u32;
        let fasi = [800, 1500, 2700, 3300, 4000];
        if passo < fasi.len() && ms >= fasi[passo] {
            match passo {
                0 => m.trascina = true,
                1 => {
                    m.trascina = false;
                    d.ripiano = tutti[..3].iter().enumerate().map(|(i, p)| voce(i as u64 + 1, p)).collect();
                    m.onda_da(300.0, 130.0, 1.0);
                }
                2 => {
                    let nuovi = tutti[3..].iter().enumerate().map(|(i, p)| voce(i as u64 + 10, p));
                    d.ripiano = nuovi.chain(d.ripiano.clone()).collect();
                    hover = Some(HitId::Rip1);
                }
                3 => m.rip_scroll.set_target(2.0),
                _ => hover = None,
            }
            passo += 1;
        }
        if ms >= 4650 {
            // Scala dei colori: gli stessi gradi per tutte e due
            let t = [36, 58, 68, 76, 88][((ms - 4650) / 200).min(4) as usize];
            d.gpu.temp_c = t;
            d.cpu_temp = Some(t);
        }
        m.sync_targets(passo < 5, ActiveTab::File, false, false, false, false, false, &d, None, None, None, None);
        m.step_dt(1.0 / HZ, hover, false, &d);
        r.render_and_present(0, 0, ActiveTab::File, false, false, None, &m, &d);
        if n % 40 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(90)); // le anteprime arrivano da un altro thread
        }
        if ms >= foto[ifo] {
            scatta(&r, sfondo, out, foto[ifo]);
            ifo += 1;
        }
        n += 1;
    }
}

/// Le ultime notifiche vere, una foto ciascuna appena ferme.
fn notifiche_vere(sfondo: &[u8], out: &str, mut d: AppData, mut r: Renderer) {
    let v = crate::monitors::notifications::ultime();
    for (i, n) in v.into_iter().take(6).enumerate() {
        let mut m = MotionState::new();
        for f in 0..260 {
            if f == 5 {
                d.notifications.latest_seq += 1;
                d.notifications.items = vec![n.clone()];
            }
            m.sync_targets(false, ActiveTab::ControlCenter, false, false, false, false, false, &d, None, None, None, None);
            m.step_dt(1.0 / HZ, None, false, &d);
            r.render_and_present(0, 0, ActiveTab::ControlCenter, false, false, None, &m, &d);
            if f == 40 {
                std::thread::sleep(std::time::Duration::from_millis(400)); // l'icona arriva da un altro thread
            }
        }
        scatta(&r, sfondo, out, i as u32);
        // Poi la bolla accanto alla pillola
        d.notifications.unread_count = 1 + i as u32;
        for _ in 0..1100 {
            m.sync_targets(false, ActiveTab::ControlCenter, false, false, false, false, false, &d, None, None, None, None);
            m.step_dt(1.0 / HZ, None, false, &d);
        }
        r.render_and_present(0, 0, ActiveTab::ControlCenter, false, false, None, &m, &d);
        scatta(&r, sfondo, out, 10 + i as u32);
    }
}

/// La pillola con varie scelte in primo piano, ferma e con la musica, e la scheda Media col testo.
fn pillole(sfondo: &[u8], out: &str, mut d: AppData, mut r: Renderer) {
    use crate::voci::Voce::*;
    let ora = crate::t3::adesso();
    let l = |minuti, usato, tra| crate::agenti::Limite { minuti, usato, azzera: Some(ora + tra) };
    d.agenti = vec![crate::agenti::Agente { nome: "Claude".into(), gruppo: String::new(), istanza: String::new(), letto: ora, limiti: vec![l(300, 44.0, 10_230), l(10080, 57.0, 446_000)] }];
    d.batteria = Some(crate::batteria::Batteria { pct: 57, in_carica: true });
    d.config.luminosita = std::env::var_os("LUMINOSITA").is_some();
    let testo = "[00:01.00]City lights are fading out behind us\n[00:30.00]Later";
    let casi: Vec<(&str, Vec<crate::voci::Voce>, u8)> = vec![
        ("base", vec![Gpu, Cpu, Meteo], 0), ("niente", vec![], 0), ("carichi", vec![Gpu, CaricoGpu, Cpu, CaricoCpu], 0), ("rete", vec![Rete, Ram, Watt], 0),
        ("agente", vec![Agente, Meteo], 0), ("agente_pieno", vec![Agente, Gpu, Cpu], 0), ("data", vec![Data, Batteria, Vram], 0), ("quattro", vec![Data, Rete, Agente, Vram], 0),
        ("musica", vec![Gpu, Cpu, Meteo], 1), ("musica_agente", vec![Agente, Gpu], 1), ("musica_niente", vec![], 1), ("musica_mie", vec![Gpu, Cpu, Meteo], 2), ("testo", vec![Gpu, Cpu, Meteo], 3),
        ("spia", vec![Gpu, Cpu], 4), ("spia_musica", vec![Gpu, Cpu], 5), ("aperta_media", vec![Gpu, Cpu], 6), ("aperta_centro", vec![Gpu, Cpu], 7),
        ("casa_quattro", vec![Gpu, Agente, Rete, Meteo], 8), ("casa_tre", vec![Gpu, Cpu, Meteo], 8), ("casa_altre", vec![Ram, Vram, Watt, Data], 8), ("casa_due", vec![Agente, Batteria], 8), ("casa_finita", vec![Gpu, Agente, Cpu, Meteo], 8), ("casa_finita_brano", vec![Agente, Meteo], 9), ("agente_finito", vec![Agente, Gpu], 0), ("insieme", vec![Gpu, Cpu, Meteo, Agente], 0), ("insieme_tre", vec![Gpu, Cpu, Meteo, Agente], 0), ("casa_insieme", vec![Gpu, Cpu, Meteo, Agente], 8), ("casa_insieme_tre", vec![Gpu, Cpu, Meteo, Agente], 8), ("casa_insieme_brano", vec![Gpu, Cpu, Meteo, Agente], 9), ("casa_insieme_due", vec![Agente, Gpu], 8), ("casa_insieme_due_brano", vec![Agente, Gpu], 9), ("casa_una", vec![CaricoGpu], 8), ("casa_vuota", vec![], 8),
        ("casa_brano", vec![Gpu, Agente, Rete, Meteo], 9), ("casa_brano_altre", vec![Cpu, Ram, Vram, Data], 9), ("casa_brano_due", vec![Agente, Meteo], 10), ("casa_brano_vuota", vec![], 9),
    ];
    let mut m = MotionState::new();
    for (nome, voci, come) in casi {
        d.config.in_vista = voci;
        (d.agenti[0].limiti[0].usato, d.agenti[0].limiti[1].usato) = if nome == "agente_pieno" { (92.0, 78.0) } else { (44.0, 57.0) };
        (d.agenti[0].nome, d.agenti[0].gruppo) = ("Claude".into(), String::new());
        d.agenti.truncate(1);
        d.usati.clear();
        if nome.contains("insieme") {
            for (i, (n, g, s, w)) in [("Antigravity", "Gemini", 23.0, 6.0), ("Codex", "", 71.0, 40.0)].into_iter().take(if nome.contains("tre") { 2 } else { 1 }).enumerate() {
                let i = format!("i{i}");
                d.usati.push(crate::agenti::Uso { istanza: i.clone(), modello: "gemini".into(), fine: None });
                d.agenti.push(crate::agenti::Agente { nome: n.into(), gruppo: g.into(), istanza: i, letto: ora, limiti: vec![l(300, s, 9000), l(10080, w, 90_000)] });
            }
            d.agenti[0].istanza = "c".into();
            d.usati.push(crate::agenti::Uso { istanza: "c".into(), modello: "claude".into(), fine: None });
        }
        if nome.contains("finit") {
            (d.agenti[0].nome, d.agenti[0].gruppo) = ("Antigravity".into(), "Claude + GPT".into());
            (d.agenti[0].limiti[0].usato, d.agenti[0].limiti[1].usato) = (12.0, 100.0);
        }
        d.media.playing = matches!(come, 1..=3 | 5 | 6 | 9 | 10);
        d.config.musica_davanti = come != 2;
        d.config.parole = matches!(come, 3 | 6 | 10);
        d.media.has_session = come != 8;
        d.media.position_secs = 12.0;
        d.parole = Some(crate::parole::finte(&d.media, testo));
        d.in_uso = if matches!(come, 4 | 5) { [Some("Discord".into()), Some("Camera".into())] } else { [None, None] };
        let tab = match come {
            6 => ActiveTab::Media,
            8.. => ActiveTab::Casa,
            _ => ActiveTab::ControlCenter,
        };
        d.audio.bands = [0.5, 0.8, 0.4, 0.9, 0.6];
        d.audio.peak = 0.5;
        for _ in 0..260 {
            m.sync_targets(come >= 6, tab, false, false, false, false, false, &d, None, None, None, None);
            m.step_dt(1.0 / HZ, None, false, &d);
            r.render_and_present(0, 0, tab, false, false, None, &m, &d);
        }
        scatta_in(&r, sfondo, &format!("{out}/{nome}.png"));
    }
}

/// Il video dimostrativo (`docs/demo.py`): da stdin arriva lo sfondo di ogni fotogramma, su stdout escono
/// il puntatore (x, y, opacità, premuto), dove finisce il notch in basso e i suoi pixel. FILM=promo, update e reply sono quelli corti (`docs/promo.py`), show la presentazione con la telecamera (`docs/show.py`).
fn film(mut d: AppData, w: u32, h: u32, scala: f32) {
    use crate::animation::Spring;
    use crate::appunti::{Cosa, Miniatura, Ritaglio};
    use crate::eventi::{Evento, Tipo};
    use crate::voci::Voce;
    use std::io::{Read, Write};
    const FPS: f32 = 60.0;
    let ora = crate::t3::adesso();
    let l = |minuti, usato, tra| crate::agenti::Limite { minuti, usato, azzera: Some(ora + tra) };
    let a = |n: &str, g: &str, s: f32, w: f32| crate::agenti::Agente { nome: n.into(), gruppo: g.into(), istanza: n.into(), letto: ora, limiti: vec![l(300, s, 10_230), l(10080, w, 446_000)] };
    d.agenti = vec![a("Claude", "", 44.0, 57.0), a("Antigravity", "Gemini", 23.0, 6.0), a("Codex", "", 71.0, 40.0)];
    d.usati = [("Antigravity", "gemini"), ("Claude", "claude")].map(|(i, m)| crate::agenti::Uso { istanza: i.into(), modello: m.into(), fine: None }).to_vec();
    d.config.in_vista = vec![Voce::Gpu, Voce::Cpu, Voce::Meteo, Voce::Agente];
    d.config.parole = true;
    d.notturna = Some(false);
    d.media.has_session = false;
    d.media.position_secs = 11.0;
    d.parole = Some(crate::parole::finte(&d.media, "[00:08.00]Streetlights are painting the water\n[00:13.60]City lights are fading out behind us\n[00:17.20]And the harbour hums a melody\n[00:20.40]Hold on, the night is still ours\n[00:24.00]Till the morning comes"));
    d.primo_processo = Some(crate::processi::Processo { nome: "Discord".into(), pid: std::process::id(), cpu: 6.4, mb: 812.0, protetto: false, finestra: true, fase: crate::processi::Fase::Niente });
    let px = (0..160 * 90u32).flat_map(|i| [220 - (i % 160) as u8 / 2, 90 + (i / 160) as u8, 60 + (i % 160) as u8, 255]).collect();
    let v = |id, cosa, t: &str| Ritaglio { id, anteprima: t.into(), cosa, quando: Instant::now() };
    let testo = |id, t: &str| v(id, Cosa::Testo(t.into()), t);
    d.appunti = [testo(1, "See you at 9 in front of the cinema?"), v(2, Cosa::Immagine { dib: Arc::new(Vec::new()), mini: Arc::new(Miniatura { w: 160, h: 90, px }), w: 2560, h: 1440 }, "2560 × 1440"), testo(3, "https://example.com/a/long/page"), testo(4, "184 726")].into_iter().collect();

    enum Fa { Va(f32, f32), Su(HitId), Clic, Apri, Chiudi, Tira(bool), Via, Musica, Zitta, Notifica, Basta, ApriSu(ActiveTab), Aspetta(&'static str, &'static str), Fatto, Risposto, Chiede(&'static str, &'static str, &'static str), Tolto(&'static str), Lavora(&'static str, &'static str, &'static str), Finisce(&'static str), Domanda(&'static str, Option<&'static str>), Risponde(&'static str), Vista(&'static str), Elenco, Prendi(u64), Lascia(bool), SuAnello, Gira(f32) }
    use Fa::*;
    // I primi due secondi e mezzo non si vedono: servono a partire con la canzone già in corso
    let promo = [
        (0.5, Musica), (2.5, Basta), (2.55, Va(270.0, 36.0)), (3.4, ApriSu(ActiveTab::Media)), (4.5, Su(HitId::MediaPlayPause)),
        (7.0, Su(HitId::TabCasa)), (7.45, Clic), (8.2, Su(HitId::Casa3)),
        (9.4, Su(HitId::TabControl)), (9.85, Clic), (10.4, Su(HitId::CcVolSlider)), (10.95, Tira(true)), (11.0, Va(-60.0, 0.0)), (11.5, Va(85.0, 0.0)), (12.1, Tira(false)),
        (12.2, Su(HitId::TabAgenti)), (12.65, Clic), (14.5, Va(330.0, 330.0)), (14.7, Chiudi), (14.75, Via), (14.8, Zitta),
        (15.6, Aspetta("Fix the checkout page", "a")), (17.7, Va(250.0, 66.0)), (18.7, Clic), (18.8, Risposto), (19.1, Va(300.0, 330.0)), (19.3, Via),
        (19.8, Notifica), (22.2, Basta), (25.0, Musica),
    ];
    let update = [
        (2.45, Aspetta("Fix the checkout page", "a")), (5.0, Basta), (5.6, Su(HitId::Bolla)), (6.7, Clic), (6.8, Risposto), (7.1, Va(330.0, 330.0)), (7.2, Via), (7.3, Fatto), (9.0, Basta),
        (9.5, Aspetta("Claude Code · website", "cli:claude-1:1")), (12.5, Risposto),
        (12.9, Musica), (13.7, Basta), (14.3, Aspetta("Write the release notes", "b")), (16.9, Risposto), (17.3, Zitta),
        (20.0, Aspetta("Fix the checkout page", "a")),
    ];
    let reply = [
        (2.36, Chiede("Claude Code", "Claude Code · website", "cli:claude-1:1")), (5.75, Chiede("Codex", "Codex · shop-api", "cli:codex-1:1")),
        (8.75, Chiede("Antigravity", "Antigravity · Release notes", "cli:agy-1:1")), (11.45, Chiede("Claude", "Settings page", "a")),
        (13.0, Va(380.0, 330.0)), (13.45, Su(HitId::Attesa2)), (14.25, Clic), (14.3, Basta), (14.75, Va(420.0, 380.0)), (14.95, Via), (16.55, Tolto("cli:agy-1:1")),
        (20.0, Risposto), (20.36, Chiede("Claude Code", "Claude Code · website", "cli:claude-1:1")),
    ];
    // Prima gli agenti, poi il resto
    let demo = [
        (0.6, Lavora("Claude", "Refactor the settings page", "a")), (1.2, Lavora("Codex", "Fix the checkout page", "b")), (1.8, Lavora("Gemini", "Landing page", "c")),
        (3.3, Va(500.0, 150.0)), (3.8, Su(HitId::Bolla)), (4.7, Su(HitId::Bolla1)), (5.6, Su(HitId::Bolla2)), (6.5, Va(430.0, 190.0)), (6.7, Via),
        (7.2, Finisce("c")), (9.0, Basta),
        (11.4, Domanda("a", None)), (12.3, Va(330.0, 200.0)), (12.9, Su(HitId::RispSi)), (14.2, Clic), (14.3, Risponde("a")), (14.7, Va(330.0, 250.0)), (14.9, Via),
        (16.0, Domanda("a", Some("Which layout should the page use?"))), (16.9, Va(320.0, 210.0)), (17.6, Su(HitId::Scelta1)), (18.9, Clic), (19.0, Risponde("a")), (19.4, Va(330.0, 260.0)),
        (20.6, Su(HitId::Bolla)), (22.2, Clic), (22.25, Vista("c")), (22.7, Va(420.0, 200.0)), (22.9, Via),
        (23.6, Va(330.0, 34.0)), (24.2, Apri), (25.0, Su(HitId::Casa1)),
        (26.6, Su(HitId::TabAgenti)), (27.1, Clic),
        (29.3, Su(HitId::TabControl)), (29.8, Clic), (30.4, Su(HitId::CcVolSlider)), (31.0, Tira(true)), (31.1, Va(-70.0, 0.0)), (31.7, Va(60.0, 0.0)), (32.4, Tira(false)),
        (32.7, Su(HitId::TabMonitor)), (33.2, Clic), (35.2, Va(330.0, 320.0)), (35.5, Chiudi), (35.7, Via),
        (36.2, Musica), (38.0, Basta), (40.6, Notifica), (43.2, Basta), (43.7, Zitta), (43.8, Finisce("a")), (45.4, Basta), (45.5, Vista("a")), (45.6, Risposto),
    ];
    // La presentazione: una battuta ogni 0,6 secondi, le scene cambiano a tempo. I primi due secondi e mezzo non si vedono
    let show = [
        (-2.4, Lavora("Claude", "Refactor the settings page", "a")), (-2.3, Lavora("Codex", "Fix the checkout page", "b")), (-2.2, Lavora("Gemini", "Landing page", "c")),
        (-0.25, Domanda("a", None)), (0.3, Va(400.0, 210.0)), (1.0, Su(HitId::RispSi)), (2.35, Clic), (2.45, Risponde("a")), (2.55, Va(560.0, 70.0)),
        (3.7, Su(HitId::Bolla)), (4.6, Su(HitId::Bolla1)), (5.5, Va(590.0, 60.0)), (5.7, Via), (5.75, Finisce("c")), (7.05, Basta),
        (7.3, Musica), (8.7, Basta), (9.3, Va(300.0, 26.0)), (10.0, ApriSu(ActiveTab::Media)), (10.6, Su(HitId::MediaPlayPause)),
        (11.7, Elenco), (11.75, Su(HitId::NotifBellToggle)), (12.1, Risposto), (12.15, Vista("c")), (12.2, Clic), (12.9, Su(HitId::NotifCard1)), (13.5, Prendi(51)), (13.6, Va(150.0, 6.0)), (14.4, Lascia(true)),
        (14.75, Va(430.0, 165.0)), (15.3, Prendi(52)), (15.35, Va(-210.0, 3.0)), (15.65, Lascia(true)),
        (16.3, Su(HitId::TabTimer)), (16.75, Clic), (17.2, SuAnello), (17.75, Prendi(0)), (17.8, Gira(50.0)), (18.9, Gira(10.0)), (20.0, Lascia(false)), (20.1, Su(HitId::TimerStartPause)), (20.7, Clic),
        (21.2, Su(HitId::TabControl)), (21.6, Clic), (22.0, Su(HitId::CcVolSlider)), (22.5, Tira(true)), (22.6, Va(170.0, 4.0)), (23.6, Va(-215.0, 0.0)), (24.6, Tira(false)),
        (24.8, Su(HitId::TabAgenti)), (25.45, Clic), (26.0, Va(300.0, 200.0)), (26.7, Su(HitId::TabCasa)), (27.1, Clic), (27.7, Su(HitId::Casa1)),
        (28.2, Lavora("Claude", "Refactor the settings page", "a")), (28.4, Va(420.0, 300.0)), (28.6, Chiudi), (28.7, Via),
    ];
    let film = std::env::var("FILM").unwrap_or_default();
    let anticipo = if film == "show" { 2.5 } else { 0.0 };
    let copione: &[(f32, Fa)] = match film.as_str() {
        "promo" => &promo,
        "update" => &update,
        "reply" => &reply,
        "show" => &show,
        _ => &demo,
    };
    let mut r = Renderer::new((96.0 * scala) as u32, taglia("PILLOLA"), taglia("PANNELLO")).expect("renderer");
    let mut m = MotionState::new();
    let (mut tab, mut aperto, mut tira) = (ActiveTab::Casa, false, false);
    let (mut notif, mut presa, mut anello, mut corsa) = (false, None::<(u64, f32)>, None::<Spring>, 0.0f32);
    let (mut cx, mut cy, mut ca) = (Spring::molla(420.0, 0.55, 1.0), Spring::molla(320.0, 0.55, 1.0), Spring::molla(0.0, 0.3, 1.0));
    let mut premuto = 0.0f32;
    let (mut n, mut ic) = (0u64, 0);
    let mut sfondo = vec![0u8; (w * h * 4) as usize];
    let (mut dentro, mut fuori) = (std::io::stdin().lock(), std::io::stdout().lock());
    while dentro.read_exact(&mut sfondo).is_ok() {
        let t = n as f32 / FPS - anticipo;
        let p = process_backdrop(&sfondo, (w * 4) as usize, w, h, 0, 0, w, h, 4, 16.0 * w as f32 / CANVAS_W, 1.35);
        d.backdrop.frame = Some(BackdropFrame {
            id: n + 1, origin_x: 0, origin_y: 0, phys_w: w, phys_h: h, width: p.width, height: p.height, bgra_premul: Arc::new(p.bgra_premul),
            sharp_w: p.sharp_w, sharp_h: p.sharp_h, sharp_bgra: Arc::new(p.sharp_bgra), avg_luma: p.avg_luma,
        });
        let sotto = |r: &Renderer, x: f32, y: f32| r.hit_zones.iter().rev().find(|z| z.contains(x, y)).map(|z| z.id);
        while ic < copione.len() && t >= copione[ic].0 {
            let mut evento = |tipo, a: &str, b: &str| {
                d.eventi_seq += 1;
                d.eventi = vec![Evento { id: d.eventi_seq, tipo, titolo: a.into(), sotto: b.into(), apri: String::new(), quando: Instant::now(), mini: None }];
            };
            match copione[ic].1 {
                Va(x, y) if tira || presa.is_some() => { cx.set_target(cx.target + x); cy.set_target(cy.target + y); }
                // Le posizioni dei copioni sono scritte per una tela larga 616
                Va(x, y) => { cx.set_target(x + (CANVAS_W - 616.0) * 0.5); cy.set_target(y); ca.set_target(1.0); }
                Su(id) => if let Some(z) = r.hit_zones.iter().find(|z| z.id == id) {
                    cx.set_target((z.rect.left + z.rect.right) * 0.5);
                    cy.set_target((z.rect.top + z.rect.bottom) * 0.5);
                } else { eprintln!("{t:.1}: {id:?} non c'è") },
                Clic => if let Some(id) = sotto(&r, cx.pos, cy.pos) {
                    premuto = 1.0;
                    m.trigger_press(id, cx.pos, cy.pos);
                    tab = match id {
                        HitId::TabCasa => ActiveTab::Casa, HitId::TabControl => ActiveTab::ControlCenter, HitId::TabMedia => ActiveTab::Media, HitId::TabMonitor => ActiveTab::Monitor,
                        HitId::TabAppunti => ActiveTab::Appunti, HitId::TabAgenti => ActiveTab::Agenti, HitId::TabTimer => ActiveTab::Timer, _ => tab,
                    };
                    notif = id == HitId::NotifBellToggle;
                    d.timer.running |= id == HitId::TimerStartPause;
                } else { eprintln!("{t:.1}: clic a vuoto") },
                Apri => (aperto, tab) = (true, ActiveTab::Casa),
                ApriSu(t) => (aperto, tab) = (true, t),
                Aspetta(titolo, thread) => {
                    d.t3 = vec![crate::t3::Lavoro { thread: thread.into(), titolo: titolo.into(), chi: "Claude".into(), inizio: ora, aspetta: true }];
                    evento(Tipo::T3Aspetta, titolo, "Waiting for your reply");
                    d.eventi[0].apri = thread.into();
                }
                Chiede(chi, titolo, thread) => {
                    d.t3.push(crate::t3::Lavoro { thread: thread.into(), titolo: titolo.into(), chi: chi.into(), inizio: ora, aspetta: true });
                    evento(Tipo::T3Aspetta, titolo, "Waiting for your reply");
                    d.eventi[0].apri = thread.into();
                }
                Lavora(chi, titolo, thread) => d.t3.insert(0, crate::t3::Lavoro { thread: thread.into(), titolo: titolo.into(), chi: chi.into(), inizio: ora - 60 * (4 + 3 * d.t3.len() as i64), aspetta: false }),
                Finisce(thread) => if let Some(i) = d.t3.iter().position(|l| *l.thread == *thread) {
                    let lavoro = d.t3.remove(i);
                    evento(Tipo::T3Finito, &lavoro.titolo, "Finished · 12 min");
                    d.eventi[0].apri = thread.into();
                    d.finite.push(crate::t3::Finita { lavoro, fine: ora, errore: false });
                },
                Vista(thread) => d.finite.retain(|f| *f.lavoro.thread != *thread),
                Domanda(thread, domanda) => if let Some(l) = d.t3.iter_mut().find(|l| *l.thread == *thread) {
                    use crate::richiesta::{Che, Richiesta};
                    l.aspetta = true;
                    let mut r = match domanda {
                        Some(q) => Richiesta { scelte: ["Sidebar", "Tabs on top", "One long page"].map(String::from).to_vec(), ..Richiesta::nuova(Che::Domanda, q) },
                        None => Richiesta::nuova(Che::Comando, "npm run build"),
                    };
                    r.ascolta = Some("cli:x:1".into());
                    evento(Tipo::T3Aspetta, &l.titolo, "Waiting for your reply");
                    d.eventi[0].apri = thread.into();
                    d.richieste = vec![(thread.into(), Arc::new(r))];
                },
                Risponde(thread) => {
                    d.richieste.clear();
                    d.t3.iter_mut().filter(|l| *l.thread == *thread).for_each(|l| l.aspetta = false);
                }
                Tolto(thread) => d.t3.retain(|l| &*l.thread != thread),
                Fatto => evento(Tipo::T3Finito, "Fix the checkout page", "Finished · 4 min"),
                Risposto => d.t3.clear(),
                Chiudi => aperto = false,
                Tira(si) => {
                    tira = si;
                    if !si {
                        m.tiro[0].regola(0.42, 0.5);
                        m.tiro[0].set_target(0.0);
                    }
                }
                Elenco => {
                    let di = |id, app: &str, chi: &str, titolo: &str, testo: &str, ora_s: &str| NotificationItem {
                        id, app_id: app.into(), app_name: chi.into(), app_accent_rgb: [88, 101, 242], title: titolo.into(), body: testo.into(), time_hhmm: ora_s.into(),
                        arrival_unix: 0, read: true, attiva: String::new(), protocollo: false,
                    };
                    d.notifications.available = true;
                    d.notifications.items = vec![
                        di(50, "com.squirrel.Discord.Discord", "Discord", "Alex", "Are we still on for tonight at 8?", "21:46"),
                        di(51, "MSEdge", "Edge", "Flash sale!", "Only today, 70% off everything", "21:40"),
                        di(52, "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "WhatsApp", "Group chat", "147 new messages", "21:32"),
                    ];
                }
                // 0 = l'anello del timer, il resto è una notifica
                Prendi(0) => anello = Some(Spring::molla(d.timer.total_secs as f32 / 60.0, 0.75, 1.0)),
                Prendi(id) => presa = Some((id, cx.pos)),
                Lascia(via) => {
                    anello = None;
                    if let Some((id, da)) = presa.take() {
                        m.pile.lascia(id, via.then_some(cx.pos - da));
                        if via {
                            d.notifications.items.retain(|n| n.id != id);
                        }
                    }
                }
                SuAnello => if let Some((x, y)) = r.anello {
                    let a = d.timer.total_secs as f32 / 3600.0 * std::f32::consts::TAU;
                    cx.set_target(x + a.sin() * 73.0);
                    cy.set_target(y - a.cos() * 73.0);
                    ca.set_target(1.0);
                },
                Gira(minuti) => if let Some(s) = &mut anello {
                    s.set_target(minuti);
                },
                Via => ca.set_target(0.0),
                Musica => {
                    (d.media.has_session, d.media.playing) = (true, true);
                    evento(Tipo::Brano, "Midnight Harbour", "The Example Band");
                }
                Zitta => (d.media.has_session, d.media.playing) = (false, false),
                Notifica => {
                    d.notifications.available = true;
                    d.notifications.latest_seq += 1;
                    d.notifications.unread_count = 1;
                    d.notifications.items = vec![NotificationItem {
                        id: 9, app_id: "com.squirrel.Discord.Discord".into(), app_name: "Discord".into(), app_accent_rgb: [88, 101, 242],
                        title: "Alex".into(), body: "Are we still on for tonight at 8?".into(), time_hhmm: "21:47".into(), arrival_unix: ora, read: false, attiva: String::new(), protocollo: false,
                    }];
                }
                Basta => {
                    m.dismiss_hud();
                    d.notifications.unread_count = 0;
                    d.notifications.items.iter_mut().for_each(|n| n.read = true);
                }
            }
            ic += 1;
        }
        if n % 90 == 0 {
            let k = t * 0.7;
            d.gpu.temp_c = 53 + (3.0 * k.sin()) as i32;
            d.cpu_temp = Some(56 + (4.0 * (k * 1.3).cos()) as i32);
            d.gpu.util_pct = (40.0 + 12.0 * (k * 1.7).sin()) as _;
            d.cpu_pct = (24.0 + 9.0 * (k * 2.1).cos()) as _;
            d.net_down_mbps = 48.0 + 20.0 * (k * 2.3).sin();
            for (v, x) in [(&mut d.cpu_history, d.cpu_pct as f32), (&mut d.gpu_history, d.gpu.util_pct as f32), (&mut d.net_history, d.net_down_mbps)] {
                v.remove(0);
                v.push(x);
            }
        }
        if d.media.playing {
            d.media.position_secs += 1.0 / FPS;
            d.audio.peak = 0.45 + 0.3 * (t * 7.0).sin().abs();
            for i in 0..5 {
                d.audio.bands[i] = (0.45 + 0.45 * (t * (5.0 + i as f32 * 1.7) + i as f32).sin()).clamp(0.0, 1.0);
            }
        }
        for s in [&mut cx, &mut cy, &mut ca] {
            s.step(1.0 / FPS);
        }
        premuto = (premuto - 4.0 / FPS).max(0.0);
        if let Some((id, da)) = presa {
            premuto = 1.0;
            m.pile.tira(id, cx.pos - da);
        }
        m.sopra = presa.map(|p| p.0);
        if let (Some(s), Some((x, y))) = (&mut anello, r.anello) {
            premuto = 1.0;
            s.step(1.0 / FPS);
            let a = s.pos / 60.0 * std::f32::consts::TAU;
            cx.snap(x + a.sin() * 73.0);
            cy.snap(y - a.cos() * 73.0);
            d.timer.total_secs = crate::animation::giro(None, a) * 60;
            d.timer.remaining_secs = d.timer.total_secs;
        }
        if d.timer.running && film == "show" {
            corsa += 1.0 / FPS;
            if corsa >= 1.0 {
                corsa -= 1.0;
                d.timer.remaining_secs -= 1;
            }
        }
        if tira {
            premuto = 1.0;
            if let Some(q) = r.cc_vol_slider_rect {
                d.audio.volume = ((cx.pos - q.left) / (q.right - q.left)).clamp(0.0, 1.0);
                let oltre = (cx.pos - q.right - 24.0).max(0.0) - (q.left - 24.0 - cx.pos).max(0.0);
                m.tiro[0].regola(0.16, 1.0);
                m.tiro[0].set_target(oltre.signum() * crate::pile::tende(oltre.abs(), 9.0));
            }
        }
        let hover = sotto(&r, cx.pos, cy.pos).filter(|id| aperto || HitId::ATTESA.contains(id) || HitId::BOLLE.contains(id) || HitId::SCELTA.contains(id) || matches!(id, HitId::RispSi | HitId::RispNo));
        m.set_cursor(cx.pos, cy.pos, ca.target > 0.5 && aperto && cy.pos < CANVAS_H);
        let vol = tira.then_some(d.audio.volume);
        m.sync_targets(aperto, tab, notif, false, tira, false, false, &d, None, vol, None, None);
        m.backdrop_fade = 1.0;
        for _ in 0..2 {
            m.step_dt(0.5 / FPS, hover, false, &d);
        }
        r.render_and_present(0, 0, tab, notif, false, None, &m, &d);
        if n < 4 {
            std::thread::sleep(std::time::Duration::from_millis(100)); // le icone arrivano da un altro thread
        }
        for x in [cx.pos * scala, cy.pos * scala, ca.pos, premuto, (m.top_y.pos + m.h.pos) * scala] {
            fuori.write_all(&x.to_le_bytes()).unwrap();
        }
        fuori.write_all(&r.leggi_pixel()).unwrap();
        fuori.flush().unwrap();
        n += 1;
    }
}

/// Una foto ferma per ogni pagina e stato nuovo.
fn novita(sfondo: &[u8], out: &str, mut d: AppData, mut r: Renderer) {
    use crate::appunti::{Cosa, Miniatura, Ritaglio};
    use crate::eventi::{Evento, Tipo::*};
    use crate::processi::{Fase, Processo};
    let mut m = MotionState::new();
    let lavoro = |t: &str, da: i64, aspetta: bool| crate::t3::Lavoro { thread: t.into(), titolo: t.into(), chi: "Claude".into(), inizio: crate::t3::adesso() - da, aspetta };
    let proc = |n: &str, cpu: f32, mb: f32, protetto: bool, fase: Fase| Processo { nome: n.into(), pid: std::process::id(), cpu, mb, protetto, finestra: !protetto, fase };
    let px: Vec<u8> = (0..160 * 90).flat_map(|i| [(i % 160) as u8 + 60, (i / 160 * 2) as u8, 180, 255]).collect();
    let foto = Cosa::Immagine { dib: Arc::new(Vec::new()), mini: Arc::new(Miniatura { w: 160, h: 90, px }), w: 2560, h: 1440 };
    let testi = ["See you at 9 in front of the cinema?", "184 726", "https://example.com/a/long/page?with=parameters", "fn main() {\n    println!(\"hello\");\n}", "Last one"];
    let passi: Vec<(&str, bool, ActiveTab, Option<HitId>)> = vec![
        ("centro", true, ActiveTab::ControlCenter, None), ("centro_acceso", true, ActiveTab::ControlCenter, Some(HitId::Sveglio)),
        ("sistema", true, ActiveTab::Monitor, Some(HitId::ProcApri)), ("processi", true, ActiveTab::Monitor, Some(HitId::ProcVia0)),
        ("processi_nome", true, ActiveTab::Monitor, Some(HitId::ProcNome1)), ("previsioni", true, ActiveTab::Monitor, Some(HitId::Citta)), ("media_apri", true, ActiveTab::Media, Some(HitId::MediaApri)),
        ("timer", true, ActiveTab::Timer, Some(HitId::MinutiPiu)), ("timer_corre", true, ActiveTab::Timer, None), ("timer_scrive", true, ActiveTab::Timer, None), ("timer_ora", true, ActiveTab::Timer, None), ("timer_no", true, ActiveTab::Timer, None), ("timer_lungo", true, ActiveTab::Timer, None), ("timer_finito", false, ActiveTab::Timer, None),
        ("scarica", false, ActiveTab::ControlCenter, None), ("scarica_su", false, ActiveTab::ControlCenter, Some(HitId::Bolla)), ("scarica_due", false, ActiveTab::ControlCenter, None), ("scarica_due_su", false, ActiveTab::ControlCenter, Some(HitId::Bolla1)),
        ("appunti_vuoti", true, ActiveTab::Appunti, None), ("appunti", true, ActiveTab::Appunti, Some(HitId::Rit1)), ("copiato", true, ActiveTab::Appunti, None), ("agenti", true, ActiveTab::Agenti, None), ("agenti_molti", true, ActiveTab::Agenti, None),
        ("notifiche", true, ActiveTab::ControlCenter, None),
        ("gruppi", true, ActiveTab::ControlCenter, None), ("gruppo_aperto", true, ActiveTab::ControlCenter, None), ("scarta", true, ActiveTab::ControlCenter, None), ("vuote", true, ActiveTab::ControlCenter, None),
        ("tira_x", true, ActiveTab::ControlCenter, Some(HitId::NotifCard1)), ("tira_poco", true, ActiveTab::ControlCenter, Some(HitId::NotifCard1)), ("tira_via", true, ActiveTab::ControlCenter, Some(HitId::NotifCard1)), ("tira_sinistra", true, ActiveTab::ControlCenter, Some(HitId::NotifCard1)), ("tira_barra", true, ActiveTab::ControlCenter, Some(HitId::CcVolSlider)),
        ("tira_anello", true, ActiveTab::Timer, Some(HitId::TimerAnello)), ("tira_scossa", true, ActiveTab::Timer, None),
        ("cifre_casa", true, ActiveTab::Casa, None), ("cifre_timer", true, ActiveTab::Timer, None),
        ("t3_una", false, ActiveTab::ControlCenter, None), ("t3_sbircia", false, ActiveTab::ControlCenter, Some(HitId::Bolla)),
        ("t3_due", false, ActiveTab::ControlCenter, None), ("t3_aspetta", false, ActiveTab::ControlCenter, None), ("t3_aspetta_sbircia", false, ActiveTab::ControlCenter, Some(HitId::Bolla)),
        ("t3_aspetta_notch", false, ActiveTab::ControlCenter, None), ("t3_aspetta_aperto", true, ActiveTab::ControlCenter, None),
        ("bolle", false, ActiveTab::ControlCenter, None), ("bolle_su", false, ActiveTab::ControlCenter, Some(HitId::Bolla1)), ("bolle_musica", false, ActiveTab::ControlCenter, None), ("bolle_tante", false, ActiveTab::ControlCenter, None), ("bolle_notch", false, ActiveTab::ControlCenter, None), ("bolle_elenco", true, ActiveTab::ControlCenter, None),
        ("t3_terminale", false, ActiveTab::ControlCenter, None), ("t3_terminale_sbircia", false, ActiveTab::ControlCenter, Some(HitId::Bolla)),
        ("ev_finito", false, ActiveTab::ControlCenter, None), ("ev_errore", false, ActiveTab::ControlCenter, None), ("ev_aspetta", false, ActiveTab::ControlCenter, None), ("ev_aspetta_voci", false, ActiveTab::ControlCenter, None), ("ev_aspetta_musica", false, ActiveTab::ControlCenter, None), ("ev_aspetta_due", false, ActiveTab::ControlCenter, Some(HitId::Attesa1)), ("ev_aspetta_tanti", false, ActiveTab::ControlCenter, None), ("ev_aspettano", false, ActiveTab::ControlCenter, None), ("ev_aspettano_sbircia", false, ActiveTab::ControlCenter, Some(HitId::Bolla)), ("ev_aspetta_via", false, ActiveTab::ControlCenter, None), ("ev_aspetta_notch", false, ActiveTab::ControlCenter, None),
        ("ch_comando", false, ActiveTab::ControlCenter, Some(HitId::RispSi)), ("ch_lungo", false, ActiveTab::ControlCenter, Some(HitId::RispVai)), ("ch_file", false, ActiveTab::ControlCenter, Some(HitId::RispNo)), ("ch_largo", false, ActiveTab::ControlCenter, Some(HitId::RispVai)), ("ch_domanda", false, ActiveTab::ControlCenter, Some(HitId::Scelta1)), ("ch_guarda", false, ActiveTab::ControlCenter, None), ("ch_tanti", false, ActiveTab::ControlCenter, None),
        ("ev_partita", false, ActiveTab::ControlCenter, None), ("ev_allarme", false, ActiveTab::ControlCenter, None), ("ev_schermata", false, ActiveTab::ControlCenter, None), ("ev_testo", false, ActiveTab::ControlCenter, None), ("ev_testo_no", false, ActiveTab::ControlCenter, None), ("centro_testo", true, ActiveTab::ControlCenter, Some(HitId::ActTesto)),
        ("da_leggere", true, ActiveTab::Agenti, None), ("da_leggere_su", true, ActiveTab::Casa, Some(HitId::NotifBellToggle)),
    ];
    for (nome, aperto, tab, hover) in passi {
        let mut notif = false;
        let mut ev = |tipo, a: &str, b: &str| {
            d.eventi_seq += 1;
            d.eventi = vec![Evento { id: d.eventi_seq, tipo, titolo: a.into(), sotto: b.into(), apri: if tipo == T3Aspetta { a.into() } else { String::new() }, quando: Instant::now(), mini: None }];
        };
        m.dismiss_hud();
        match nome {
            "ev_finito" => ev(T3Finito, "Refactor the settings page", "Finished · 12 min"),
            "ev_errore" => ev(T3Errore, "Landing page", "Stopped with an error"),
            "ev_aspetta" | "ev_aspetta_voci" | "ev_aspetta_musica" | "ev_aspetta_notch" | "ev_aspetta_due" | "ev_aspetta_tanti" => ev(T3Aspetta, "Landing page", "Waiting for your reply"),
            "ev_partita" => ev(Partita, "ELDEN RING", "1 h 24 min · GPU max 71° · CPU max 82°"),
            "ev_schermata" => {
                ev(Schermata, "Screenshot taken", "On the clipboard · click to save");
                let px = (0..160 * 90u32).flat_map(|i| [(i % 160) as u8 + 60, (i / 160) as u8 * 2, 120, 255]).collect();
                d.eventi[0].mini = Some((900, std::sync::Arc::new(crate::appunti::Miniatura { w: 160, h: 90, px })));
            }
            "ev_testo" => ev(Testo, "Text copied", "Invoice 4821 · total 96.00"),
            "ev_testo_no" => ev(TestoNo, "No text found", "Try a wider box"),
            "da_leggere" => (d.notifications.unread_count, d.clock_hhmm, d.date_short) = (12, "23:48".into(), "Mer 30 dic".into()),
            "da_leggere_su" => d.notifications.unread_count = 3,
            "ev_allarme" => ev(Allarme, "GPU at 86°", "Above your limit of 85°"),
            _ => {}
        }
        match nome {
            "centro" => d.notturna = Some(false),
            "centro_acceso" => (d.notturna, d.silenzio, d.sveglio, d.mic.muted, d.audio.volume, d.brightness.level) = (Some(true), true, true, true, 1.0, 0.9),
            "sistema" => {
                (d.silenzio, d.mic.muted) = (false, false);
                d.primo_processo = Some(proc("Discord", 6.4, 812.0, false, Fase::Niente));
            }
            "previsioni" => {
                (m.dentro, m.previsioni) = (true, true);
                d.weather.city = "Rome".into();
                d.weather.ore = (0..8u8).map(|i| ((22 + 2 * i) % 24, [0, 1, 3, 45, 61, 80, 95, 71][i as usize], i > 4, 6 - i as i32)).collect::<Vec<_>>().into();
                d.weather.giorni = [(4, 61, 2, 9), (5, 0, -1, 11), (6, 3, 4, 12), (0, 95, 6, 14), (1, 71, -4, 1)].into();
            }
            "media_apri" => m.dentro = false,
            "processi" | "processi_nome" => {
                (m.dentro, m.previsioni) = (true, false);
                d.processi = vec![proc("cod", 31.0, 9120.0, false, Fase::Niente), proc("chrome", 6.4, 2210.0, false, Fase::Chiede), proc("Discord", 2.1, 812.0, false, Fase::Forza), proc("dwm", 1.4, 190.0, true, Fase::Niente)];
            }
            "timer_corre" => (d.timer.running, d.timer.remaining_secs) = (true, 1187),
            "timer_scrive" | "timer_ora" | "timer_no" => {
                let t = match nome { "timer_scrive" => "20 pizza", "timer_ora" => "a very long note about the call with Anna 18:30 ", _ => "pizza" };
                m.scrive = Some(crate::animation::Scrive { testo: t.into(), no: nome == "timer_no" });
            }
            "timer_lungo" => (m.scrive, d.timer) = (None, crate::state::TimerState { running: true, remaining_secs: 5025, total_secs: 5400, finished_seq: 0, etichetta: "Sunday roast".into() }),
            "timer_finito" => (d.timer.running, d.timer.finished_seq) = (false, 1),
            "scarica" | "scarica_su" | "scarica_due" | "scarica_due_su" => {
                let s = |n: &str, mb: u64| crate::eventi::Scarico { nome: n.into(), percorso: n.into(), byte: mb << 20, al_secondo: 12.4e6 };
                (d.t3, d.finite) = (Vec::new(), Vec::new());
                d.scarichi = vec![s("holiday-photos.zip", 184)];
                if nome.starts_with("scarica_due") {
                    d.scarichi.push(s("", 40));
                    (d.timer.running, d.timer.remaining_secs) = (true, 1187);
                }
            }
            "appunti_vuoti" => (d.timer.running, d.scarichi) = (false, Vec::new()),
            "appunti" => {
                let v = |i: usize, c: Cosa, a: &str| Ritaglio { id: i as u64 + 1, anteprima: a.into(), cosa: c, quando: Instant::now() };
                d.appunti = testi.iter().enumerate().map(|(i, t)| v(i, Cosa::Testo((*t).into()), t)).collect();
                d.appunti.insert(1, v(20, foto.clone(), "2560 × 1440"));
            }
            "agenti" | "agenti_molti" => {
                let ora = crate::t3::adesso();
                let a = |n: &str, g: &str, s: f32, w: f32| crate::agenti::Agente { nome: n.into(), gruppo: g.into(), istanza: String::new(), letto: ora, limiti: vec![
                    crate::agenti::Limite { minuti: 300, usato: s, azzera: (s > 0.0).then_some(ora + 10_230) }, crate::agenti::Limite { minuti: 10080, usato: w, azzera: Some(ora + 446_000) }] };
                d.agenti = vec![a("Claude", "", 44.0, 57.0), a("Codex", "", 0.0, 21.0), a("Antigravity", "Gemini", 4.0, 1.0)];
                d.config.in_vista = vec![crate::voci::Voce::Gpu, crate::voci::Voce::Agente];
                if nome == "agenti_molti" {
                    d.agenti.extend([a("Cursor", "", 63.0, 82.0), a("Antigravity", "Claude + GPT", 12.0, 100.0)]);
                }
            }
            "copiato" => m.copiato = Some((1, -0.72)),
            "notifiche" => {
                notif = true;
                d.t3 = vec![lavoro("Refactor the settings page", 754, false), lavoro("Landing page", 260, true)];
                d.notifications.items = vec![NotificationItem {
                    id: 9, app_id: "com.squirrel.Discord.Discord".into(), app_name: "Discord".into(), app_accent_rgb: [88, 101, 242],
                    title: "Alex".into(), body: "Are we still on for tonight at 8?".into(), time_hhmm: "21:47".into(), arrival_unix: 0, read: false, attiva: String::new(), protocollo: false,
                }];
            }
            "gruppi" | "gruppo_aperto" | "scarta" => {
                notif = true;
                if nome == "gruppi" {
                    d.t3.truncate(1);
                    let app = [("com.squirrel.Discord.Discord", "Discord"), ("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "WhatsApp"), ("MSEdge", "Edge")];
                    d.notifications.items = (0..8u64).map(|i| {
                        let (a, n) = app[[0, 1, 0, 0, 1, 0, 2, 0][i as usize]];
                        NotificationItem {
                            id: 100 + i, app_id: a.into(), app_name: n.into(), app_accent_rgb: [88, 101, 242], title: ["Alex", "Sam", "Jordan", "Riley", "Casey", "Robin", "Morgan", "Jamie"][i as usize % 8].to_string(), body: "Here are the notes from this morning, tell me what you think".into(),
                            time_hhmm: "21:47".into(), arrival_unix: crate::t3::adesso() - 30 - i as i64 * 400, read: i > 2, attiva: String::new(), protocollo: false,
                        }
                    }).collect();
                    m.pile = Default::default();
                } else if nome == "gruppo_aperto" {
                    (m.pile.aperta, m.pile.in_cima) = (Some("com.squirrel.Discord.Discord".into()), true);
                } else {
                    d.notifications.items.remove(2);
                }
            }
            "vuote" => {
                notif = true;
                d.notifications.items.clear();
                d.t3.pop();
            }
            "t3_una" => {
                d.t3.push(lavoro("Refactor the settings page", 754, false));
            }
            "ev_aspetta" => d.t3 = vec![lavoro("Landing page", 42, true)],
            "ev_aspetta_voci" => d.config.in_vista = [crate::voci::Voce::Gpu, crate::voci::Voce::Cpu, crate::voci::Voce::Meteo, crate::voci::Voce::Rete].to_vec(),
            "ev_aspetta_musica" => d.media.playing = true,
            "ev_aspetta_due" => {
                d.t3.push(crate::t3::Lavoro { thread: "cli:codex-1:1".into(), titolo: "Codex · shop-api".into(), chi: "Codex".into(), inizio: crate::t3::adesso() - 3900, aspetta: true });
                d.t3.push(crate::t3::Lavoro { chi: "Antigravity".into(), ..lavoro("Write the release notes for the next version", 9, true) });
            }
            "ev_aspetta_tanti" => {
                d.media.playing = false;
                d.t3.extend([lavoro("Tests", 9, true), lavoro("Docs", 9, true)]);
            }
            "ev_aspettano" => d.t3.truncate(3),
            "ev_aspetta_via" => d.t3.truncate(1),
            "ev_aspetta_notch" => d.config.style = crate::state::NotchStyle::BezelNotch,
            "ev_partita" => d.config.style = crate::state::NotchStyle::FloatingPill,
            _ if nome.starts_with("ch_") => {
                use crate::richiesta::{Che, Richiesta};
                d.config.style = crate::state::NotchStyle::FloatingPill;
                d.media.playing = false;
                d.config.in_vista = crate::voci::di_partenza();
                d.t3 = vec![lavoro("Landing page", 260, true)];
                let mut r = match nome {
                    "ch_lungo" => Richiesta::nuova(Che::Comando, &"cargo test --locked && cargo build --release && powershell -File pack.ps1 -Version 1.0.0 ".repeat(9)),
                    "ch_file" => Richiesta::dal_gancio(&serde_json::json!({ "tool_name": "Edit", "tool_input": { "file_path": "C:\\Users\\Alex\\projects\\website\\src\\pages\\checkout.tsx",
                        "old_string": "const total = price;", "new_string": "const total = price + shipping;\nif (total < 0) return null;" } })).unwrap(),
                    // Poche colonne ma troppo larghe: si legge nella chat
                    "ch_largo" => Richiesta::nuova(Che::Comando, &format!("echo \"{}\" && rm -rf .", "✅".repeat(45))),
                    "ch_domanda" => Richiesta { scelte: ["Keep the current layout", "Two columns", "Start over"].map(String::from).to_vec(), ..Richiesta::nuova(Che::Domanda, "Which layout should the pricing page use?") },
                    _ => Richiesta::nuova(Che::Comando, "git push origin main"),
                };
                r.ascolta = Some("cli:x:1".into()).filter(|_| nome != "ch_guarda");
                d.richieste = vec![(d.t3[0].thread.clone(), std::sync::Arc::new(r))];
                if nome == "ch_tanti" {
                    d.t3.extend([lavoro("Tests", 95, true), lavoro("Docs", 4000, true)]);
                }
                m.mostra_attese(&d, None);
            }
            _ if nome.starts_with("bolle") => {
                d.config.style = if nome == "bolle_notch" { crate::state::NotchStyle::BezelNotch } else { crate::state::NotchStyle::FloatingPill };
                d.config.in_vista = crate::voci::di_partenza();
                let di = |t: &str, chi: &str, aspetta| crate::t3::Lavoro { thread: t.into(), chi: chi.into(), ..lavoro(t, 754, aspetta) };
                let finita = |t: &str, chi: &str, errore| crate::t3::Finita { lavoro: di(t, chi, false), fine: crate::t3::adesso() - 90, errore };
                d.media.playing = matches!(nome, "bolle_musica" | "bolle_tante");
                d.t3 = vec![di("Refactor the settings page", "Claude", false)];
                d.finite = vec![finita("Landing page", "Gemini", false)];
                if nome != "bolle" && nome != "bolle_su" {
                    d.t3.push(di("Fix the checkout page", "Codex", true));
                }
                if nome == "bolle_tante" {
                    d.t3.extend([di("Docs", "Claude", false), di("Tests", "Claude", false)]);
                    d.finite.push(finita("Release", "Codex", true));
                }
                notif = nome == "bolle_elenco";
            }
            "tira_x" | "tira_poco" | "tira_via" | "tira_sinistra" => {
                notif = true;
                let app = [("com.squirrel.Discord.Discord", "Discord"), ("MSEdge", "Edge"), ("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "WhatsApp")];
                d.notifications.items = (0..3u64).map(|i| NotificationItem {
                    id: 50 + i, app_id: app[i as usize].0.into(), app_name: app[i as usize].1.into(), app_accent_rgb: [88, 101, 242], title: ["Alex", "Order shipped", "Sam"][i as usize].into(),
                    body: ["Are we still on for tonight at 8?", "Your parcel arrives tomorrow", "Sent you the photos"][i as usize].into(), time_hhmm: "21:47".into(), arrival_unix: 0, read: true, attiva: String::new(), protocollo: false,
                }).collect();
            }
            "cifre_casa" => {
                d.config.in_vista = vec![crate::voci::Voce::Gpu, crate::voci::Voce::Cpu, crate::voci::Voce::Meteo, crate::voci::Voce::Agente];
                (d.cpu_temp, d.weather.temp_c) = (Some(99), 9);
            }
            "cifre_timer" => (d.timer.total_secs, d.timer.remaining_secs, d.timer.running) = (3600, 3600, true),
            "tira_barra" => (d.audio.volume, d.audio.muted) = (1.0, false),
            "tira_anello" => d.timer = crate::state::TimerState::default(),
            "tira_scossa" => m.scrive = Some(crate::animation::Scrive { testo: "pizza".into(), no: true }),
            "t3_due" => d.t3.push(lavoro("Landing page", 42, false)),
            "t3_aspetta" => d.t3[1].aspetta = true,
            "t3_terminale" => d.t3 = vec![crate::t3::Lavoro { thread: "cli:claude-1:1".into(), titolo: "Claude Code · website".into(), chi: "Claude Code".into(), inizio: crate::t3::adesso() - 42, aspetta: true }],
            "t3_aspetta_notch" => d.config.style = crate::state::NotchStyle::BezelNotch,
            "t3_aspetta_aperto" => d.config.style = crate::state::NotchStyle::FloatingPill,
            _ => {}
        }
        // SOLO=t3_ disegna soltanto le pagine che cominciano così
        if std::env::var("SOLO").is_ok_and(|s| !nome.starts_with(&s)) {
            continue;
        }
        for f in 0..220 {
            m.sync_targets(aperto, tab, notif, false, false, false, false, &d, None, None, None, None);
            if nome.starts_with("cifre") && f == 100 {
                (d.gpu.temp_c, d.cpu_temp, d.weather.temp_c) = (d.gpu.temp_c - 3, Some(100), 12);
                (d.timer.total_secs, d.timer.remaining_secs) = (3600, 3599);
            }
            match nome {
                "tira_x" => m.sopra = Some(51),
                "tira_poco" => m.pile.tira(51, 48.0),
                "tira_via" => m.pile.tira(51, 120.0),
                "tira_sinistra" => m.pile.tira(51, -120.0),
                "tira_barra" => m.tiro[0].snap(9.0),
                "tira_scossa" => m.scossa = 0.03,
                _ => {}
            }
            m.step_dt(1.0 / HZ, hover, false, &d);
            r.render_and_present(0, 0, tab, notif, false, None, &m, &d);
            if f % 100 == 20 {
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            // Anche a metà strada: apertura, espansione e scarto
            if nome.starts_with("cifre") && [106, 112, 120].contains(&f) {
                scatta_in(&r, sfondo, &format!("{out}/{nome}_{f}.png"));
            }
            if matches!(nome, "bolle_tante" | "gruppi" | "gruppo_aperto" | "scarta" | "ev_aspetta_voci" | "ev_aspetta_via") && [8, 16, 26, 40].contains(&f) {
                scatta_in(&r, sfondo, &format!("{out}/{nome}_{f:02}.png"));
            }
        }
        scatta_in(&r, sfondo, &format!("{out}/{nome}.png"));
    }
}

/// Copione delle attività dal vivo: una ogni 4,8 secondi, tre foto ciascuna. Poi una raffica di messaggi.
fn attivita(sfondo: &[u8], out: &str, mut d: AppData, mut r: Renderer, mut m: MotionState) {
    use crate::eventi::{Evento, Tipo::*};
    let voci = [
        (Brano, "Midnight Harbour", "The Example Band", ""), (Audio, "PRO X 2 LIGHTSPEED", "Audio output", ""),
        (Controller, "DualSense Edge", "Connected", ""), (Disco, "KINGSTON", "Connected as E:", "E:\\"),
        (Scaricato, "holiday-photos.zip", "Downloaded · 184 MB", "x"), (MicSpento, "Microphone off", "", ""),
        (Maiusc, "Caps Lock on", "", ""), (Sblocco, "Welcome back", "Sun 27 Dec · 21:47", ""),
        (UsaMic, "Discord", "Is using the microphone", ""),
    ];
    let mut foto = Vec::new();
    for i in 0..voci.len() as u32 {
        let base = 1000 + i * 4800;
        foto.extend([base + 130, base + 300, base + 1100]);
    }
    let fine = 1000 + voci.len() as u32 * 4800;
    foto.extend([900, fine - 200, fine + 700, fine + 1100, fine + 1500, fine + 8000]);
    foto.sort();
    let (mut n, mut fatti, mut ifo, mut msg) = (0u32, 0usize, 0usize, 0u32);
    while ifo < foto.len() {
        let ms = (n as f32 * 1000.0 / HZ) as u32;
        if fatti < voci.len() && ms >= 1000 + fatti as u32 * 4800 {
            let (tipo, a, b, c) = voci[fatti];
            d.media.playing = tipo == Brano;
            if tipo == UsaMic {
                d.in_uso = [Some("Discord".into()), Some("Camera".into())];
            }
            d.eventi_seq += 1;
            d.eventi = vec![Evento { id: d.eventi_seq, tipo, titolo: a.into(), sotto: b.into(), apri: c.into(), quando: Instant::now(), mini: None }];
            fatti += 1;
        }
        if msg < 3 && ms >= fine + msg * 400 {
            msg += 1;
            d.notifications.latest_seq += 1;
            d.notifications.items = vec![NotificationItem {
                id: msg as u64, app_id: "com.squirrel.Discord.Discord".into(), app_name: "Discord".into(), app_accent_rgb: [88, 101, 242],
                title: "Alex".into(), body: format!("Messaggio numero {msg} di fila"), time_hhmm: "21:47".into(), arrival_unix: 0, read: false, attiva: String::new(), protocollo: false,
            }];
            d.media.playing = true;
        }
        m.sync_targets(false, ActiveTab::ControlCenter, false, false, false, false, false, &d, None, None, None, None);
        m.step_dt(1.0 / HZ, None, false, &d);
        r.render_and_present(0, 0, ActiveTab::ControlCenter, false, false, None, &m, &d);
        if ms >= foto[ifo] {
            scatta(&r, sfondo, out, foto[ifo]);
            ifo += 1;
        }
        n += 1;
    }
    std::fs::write(format!("{out}/foto.txt"), foto.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(" ")).unwrap();
}

/// Pure-Rust zero-dependency RGBA32 PNG encoder (converts premultiplied BGRA DIB pixels to straight-alpha RGBA PNG).
fn encode_premul_bgra_to_png(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let row_bytes = 1 + w * 4;
    let mut raw = Vec::with_capacity(row_bytes * h);

    for y in 0..h {
        raw.push(0u8); // Filter type 0 (None)
        let row_off = y * w * 4;
        for x in 0..w {
            let i = row_off + x * 4;
            let b = bgra[i] as u32;
            let g = bgra[i + 1] as u32;
            let r = bgra[i + 2] as u32;
            let a = bgra[i + 3] as u32;
            if a == 0 {
                raw.extend_from_slice(&[0, 0, 0, 0]);
            } else if a >= 255 {
                raw.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
            } else {
                let ur = ((r * 255 + a / 2) / a).min(255) as u8;
                let ug = ((g * 255 + a / 2) / a).min(255) as u8;
                let ub = ((b * 255 + a / 2) / a).min(255) as u8;
                raw.extend_from_slice(&[ur, ug, ub, a as u8]);
            }
        }
    }

    // Wrap scanlines in standard Zlib + stored DEFLATE blocks (RFC 1950 / 1951)
    let mut zdata = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 2) * 5 + 6);
    zdata.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    if chunks.is_empty() {
        zdata.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        for (idx, ch) in chunks.iter().enumerate() {
            let is_last = idx + 1 == chunks.len();
            zdata.push(if is_last { 0x01 } else { 0x00 });
            let len = ch.len() as u16;
            let nlen = !len;
            zdata.extend_from_slice(&len.to_le_bytes());
            zdata.extend_from_slice(&nlen.to_le_bytes());
            zdata.extend_from_slice(ch);
        }
    }
    let adler = adler32_sum(&raw);
    zdata.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zdata.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // 8-bit depth
    ihdr[9] = 6; // Color type 6: Truecolor with alpha (RGBA)
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zdata);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let crc = crc32_png(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn adler32_sum(data: &[u8]) -> u32 {
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for chunk in data.chunks(5552) {
        for &b in chunk {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= 65521;
        s2 %= 65521;
    }
    (s2 << 16) | s1
}

fn crc32_png(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        let mut c = (crc ^ (b as u32)) & 0xFF;
        for _ in 0..8 {
            c = if (c & 1) != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        crc = (crc >> 8) ^ c;
    }
    !crc
}


// ── Prova dal vivo: con NOTCH_VIVO=file apre e chiude da sola e misura i fotogrammi veri ──

static VIVO: std::sync::Mutex<(u32, Vec<(f64, f64)>, Option<Instant>)> = std::sync::Mutex::new((0, Vec::new(), None));

pub fn vivo_fotogramma(t0: Instant, continua: bool, lento: bool) {
    let mut g = VIVO.lock().unwrap();
    if let Some(p) = g.2 {
        g.1.push(((t0 - p).as_secs_f64() * 1000.0, t0.elapsed().as_secs_f64() * 1000.0));
    }
    g.2 = (continua && !lento).then_some(t0);
}

pub fn vivo_passo() -> Option<u8> {
    let out = std::env::var("NOTCH_VIVO").ok()?;
    let mut g = VIVO.lock().unwrap();
    g.0 += 1;
    let n = g.0;
    if n >= 56 {
        let media = |f: fn(&(f64, f64)) -> f64| {
            let mut v: Vec<f64> = g.1.iter().map(f).collect();
            v.sort_by(|a, b| a.total_cmp(b));
            let q = |p: usize| v[(v.len() - 1) * p / 100];
            format!("n {} media {:.2} mediana {:.2} p99 {:.2} max {:.2}", v.len(), v.iter().sum::<f64>() / v.len() as f64, q(50), q(99), q(100))
        };
        let tardi = g.1.iter().filter(|x| x.0 > 9.2).count();
        std::fs::write(out, format!("intervallo ms: {}\nlavoro ms: {}\nfotogrammi in ritardo: {}\n", media(|x| x.0), media(|x| x.1), tardi)).unwrap();
        return Some(9);
    }
    Some(match n / 7 % 4 {
        1 => 1,
        3 => 2,
        _ => 0,
    })
}
