//! La finestra delle impostazioni e il benvenuto. Vive in un thread suo e si disegna da sola, solo quando cambia qualcosa.
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, FILETIME, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, HDC,
    GetMonitorInfoW, InvalidateRect, UpdateWindow, ValidateRect, HBRUSH, MONITORINFO,
};
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::aggiorna::{self, Guaio, Novita};
use crate::attese::{Stato, STRUMENTI};
use crate::caratteri::{Caratteri, Lato, ICONA, SEGNO};
use crate::lingua::{decimale, gradi, tf, tr, Lingua};
use crate::renderer::{self, pt, r};
use crate::schermi::{self, Schermo};
use crate::scorciatoia;
use crate::state::*;
use crate::theme::*;
use crate::voci::{self, Pezzo, Voce};

const LARGA: f32 = 860.0;
const ALTA: f32 = 612.0;
const LATO: f32 = 204.0;
const X0: f32 = LATO + 26.0;
const TESTATA: f32 = 74.0;
const RIGA: f32 = 60.0;
const FONDO: [u8; 3] = [21, 23, 31];
const T1: f32 = 0.96;
const T2: f32 = 0.68;
const T3: f32 = 0.54;

const WM_MOUSELEAVE: u32 = 0x02A3;
const OGNI_SECONDO: usize = 1;
/// Era già aperta: va alla pagina scritta nel messaggio
const WM_PAGINA: u32 = WM_APP + 1;

static APERTA: AtomicBool = AtomicBool::new(false);
static FINESTRA: AtomicIsize = AtomicIsize::new(0);

// ── Cosa c'è scritto ─────────────────────────────────────────────────────────

enum Ctrl {
    Interruttore(bool),
    Scelta(Vec<&'static str>, usize),
    Passi(String),
    /// Una barra da trascinare: la dimensione in percentuale
    Cursore(u32),
    Bottone(&'static str),
    /// Una sola per gruppo
    Spunta(bool),
    Niente,
}

#[derive(Clone, Copy)]
enum Fai {
    /// Cambia le impostazioni; il numero è la scelta, oppure 0 per meno e 1 per più
    Config(fn(&mut AppConfig, usize)),
    Avvio,
    /// Collega o stacca un agente del terminale
    Collega(u8),
    Citta,
    /// Su quale schermo stare: il numero è la voce di `quali_schermi`
    Schermo,
    /// Accende o spegne una voce della pillola: solo fra i risultati della ricerca
    Voce(Voce),
    /// Quale agente IA tenere nella pillola: 0 il più usato, poi quelli dell'elenco
    Agente(u8),
    Cartella,
    Licenze,
    Ripristina,
    Controlla,
    Aggiorna,
    /// La pagina di questa versione, o di quella nuova
    Novita,
    Niente,
}

struct Riga {
    icona: &'static str,
    titolo: Cow<'static, str>,
    spiega: Cow<'static, str>,
    ctrl: Ctrl,
    fai: Fai,
    attiva: bool,
}

impl Riga {
    fn new(icona: &'static str, titolo: impl Into<Cow<'static, str>>, spiega: impl Into<Cow<'static, str>>, ctrl: Ctrl, fai: Fai) -> Self {
        Self { icona, titolo: titolo.into(), spiega: spiega.into(), ctrl, fai, attiva: true }
    }
    fn se(mut self, si: bool) -> Self {
        self.attiva = si;
        self
    }
}

struct Gruppo {
    titolo: Cow<'static, str>,
    righe: Vec<Riga>,
}

fn g(titolo: impl Into<Cow<'static, str>>, righe: Vec<Riga>) -> Gruppo {
    Gruppo { titolo: titolo.into(), righe }
}

const SEZIONI: usize = 8;
const PRIMO_PIANO: usize = 2;
const PRESTAZIONI: usize = 6;
pub const GENERALE: usize = 0;
pub const INFORMAZIONI: usize = 7;
pub const BENVENUTO: usize = SEZIONI;
/// Al posto della sezione, mentre si cerca
const TROVATE: u8 = 100;

fn sezioni() -> [(&'static str, &'static str); SEZIONI] {
    [
        (tr("Generale"), "gear-six"),
        (tr("Aspetto"), "palette"),
        (tr("Primo piano"), "star"),
        (tr("Pannello"), "squares-four"),
        (tr("Avvisi"), "bell"),
        (tr("Giochi"), "game-controller"),
        (tr("Prestazioni"), "gauge"),
        (tr("Informazioni"), "info"),
    ]
}

/// Quello che serve a scrivere le pagine e che non sta nelle impostazioni.
#[derive(Clone, Default, PartialEq)]
struct Fatti {
    cfg: AppConfig,
    citta: Option<String>,
    gpu: bool,
    temp_cpu: bool,
    /// Claude Code o Codex si segnano le quote da soli
    quote: bool,
    t3: bool,
    /// Gli agenti da terminale trovati su questo PC
    terminale: Vec<(u8, crate::attese::Stato)>,
    antigravity: bool,
    /// Scorciatoie già prese da altri: pannello, testo, notifiche
    occupate: [bool; 6],
    sicuro: bool,
    batteria: bool,
    schermi: Vec<Schermo>,
    /// Com'è adesso la pillola, per l'anteprima
    ora: String,
    voci: Vec<Vec<Pezzo>>,
    /// Quelle che su questo PC si possono scegliere
    possibili: Vec<Voce>,
    agenti: Vec<crate::agenti::Agente>,
    /// Percentuale di processore e MB
    consumo: Option<(f32, f32)>,
    novita: Novita,
}

/// La riga che dice se c'è una versione nuova, con il suo pulsante.
fn versione(n: &Novita) -> Vec<Riga> {
    use aggiorna::Stato::*;
    let nuova = n.uscita.as_ref().map(|u| &u.versione);
    let riga = match (n.stato, nuova) {
        (Cerco, _) => Riga::new("arrows-clockwise", tr("Controllo..."), tr("Guardo se è uscita una versione nuova"), Ctrl::Niente, Fai::Niente),
        (Scarico(p), Some(v)) => Riga::new("download-simple", tf("Scarico la {}", &[v]), tr("Poi si riavvia da solo"), Ctrl::Passi(format!("{p}%")), Fai::Niente),
        (Fallito(Guaio::Rete), None) => Riga::new("arrows-clockwise", tr("Non riesco a controllare"), tr("GitHub non risponde: riprova fra un po'"), Ctrl::Bottone(tr("Riprova")), Fai::Controlla),
        (Fallito(Guaio::Rete), Some(v)) => Riga::new("download-simple", tf("La {} non si è scaricata", &[v]), tr("GitHub non risponde: riprova fra un po'"), Ctrl::Bottone(tr("Riprova")), Fai::Aggiorna),
        (Fallito(Guaio::Zip), Some(v)) => Riga::new("download-simple", tf("La {} non si è scaricata", &[v]), tr("Il file è arrivato rovinato e l'ho buttato"), Ctrl::Bottone(tr("Riprova")), Fai::Aggiorna),
        (Fallito(g), Some(v)) => Riga::new("download-simple", tf("La {} non si è installata", &[v]),
            if g == Guaio::Cartella { tr("Non posso scrivere nella cartella del programma") } else { tr("Non è partita, quindi è tornata quella di prima") },
            Ctrl::Bottone(tr("Scarica a mano")), Fai::Novita),
        (_, Some(v)) => Riga::new("download-simple", tf("È uscita la {}", &[v]), tr("Si scarica e si riavvia da solo. Impostazioni e file restano"), Ctrl::Bottone(tr("Aggiorna")), Fai::Aggiorna),
        (Attuale, None) => Riga::new("check-circle", tr("Island è aggiornato"), tr("Hai l'ultima versione"), Ctrl::Bottone(tr("Controlla")), Fai::Controlla),
        _ => Riga::new("arrows-clockwise", tr("Versione nuova"), tr("Guarda se ne è uscita una"), Ctrl::Bottone(tr("Controlla")), Fai::Controlla),
    };
    let mut v = vec![riga];
    if nuova.is_some() && !matches!(n.stato, Fallito(Guaio::Cartella | Guaio::Avvio)) {
        v.push(Riga::new("sparkle", tr("Novità"), tr("Cosa cambia, sulla pagina di GitHub"), Ctrl::Bottone(tr("Apri")), Fai::Novita));
    }
    v
}

fn pagina(sez: usize, f: &Fatti) -> Vec<Gruppo> {
    use Ctrl::*;
    use Fai::Config;
    let c = &f.cfg;
    let lingua = || {
        Riga::new("translate", tr("Lingua"), tr("Automatica segue la lingua di Windows"),
            Scelta(vec![tr("Automatica"), "English", "Italiano"], c.lingua as usize),
            Config(|c, i| c.lingua = [Lingua::Auto, Lingua::English, Lingua::Italiano][i]))
    };
    let avvio = || Riga::new("lightning", tr("Avvio con Windows"), tr("Parte da solo quando accendi il PC"), Interruttore(c.autostart), Fai::Avvio);
    let meteo = || {
        let citta = f.citta.clone().map_or(Cow::Borrowed(tr("Nessuna città scelta")), Cow::Owned);
        Riga::new("cloud-sun", tr("Meteo"), citta, Bottone(if f.citta.is_some() { tr("Cambia") } else { tr("Scegli") }), Fai::Citta)
    };
    let livello = || {
        let ora = c.livello();
        let mut nomi = vec![tr("Essenziale"), tr("Completo")];
        if ora == 2 || c.mie.is_some() {
            nomi.push(tr("Su misura"));
        }
        Riga::new("squares-four", tr("Quante cose mostrare"), [tr("Musica, meteo, notifiche e poco altro"), tr("Tutte le schede e tutti gli avvisi"), tr("Come le hai scelte tu, voce per voce")][ora],
            Scelta(nomi, ora), Config(|c, i| c.cambia_livello(i)))
    };
    let combinazioni = |v: &[(&'static str, HOT_KEY_MODIFIERS, u32)]| v.iter().map(|s| if s.0.is_empty() { tr("Nessuna") } else { s.0 }).collect::<Vec<_>>();
    match sez {
        0 => vec![
            g("", vec![
                lingua(),
                avvio(),
                livello(),
            ]),
            g("", vec![
                Riga::new("cursor-click", tr("Come si apre"), tr("Passandoci sopra o solo quando fai clic"),
                    Scelta(vec![tr("Passaggio"), tr("Clic")], c.apri_con_clic as usize), Config(|c, i| c.apri_con_clic = i == 1)),
                Riga::new("keyboard", tr("Scorciatoia"),
                    if f.occupate[0] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Apre e chiude il pannello ovunque sei") },
                    Scelta(combinazioni(&scorciatoia::SCELTE), c.scorciatoia as usize),
                    Config(|c, i| c.scorciatoia = i as u8)),
                Riga::new("bell", tr("Scorciatoia per le notifiche"),
                    if f.occupate[2] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Le apre ovunque sei, senza mouse") },
                    Scelta(combinazioni(&scorciatoia::PER_LE_NOTIFICHE), c.scorciatoia_notifiche as usize),
                    Config(|c, i| c.scorciatoia_notifiche = i as u8)),
                Riga::new("text-aa", tr("Scorciatoia per il testo"),
                    if f.occupate[1] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Copia il testo da una zona dello schermo") },
                    Scelta(combinazioni(&scorciatoia::PER_IL_TESTO), c.scorciatoia_testo as usize),
                    Config(|c, i| c.scorciatoia_testo = i as u8)).se(c.testo),
                Riga::new("microphone", tr("Scorciatoia per il microfono"),
                    if f.occupate[3] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Lo spegne e lo riaccende, anche in gioco") },
                    Scelta(combinazioni(&scorciatoia::PER_IL_MICROFONO), c.scorciatoia_microfono as usize),
                    Config(|c, i| c.scorciatoia_microfono = i as u8)),
                Riga::new("robot", tr("Scorciatoia per gli agenti"),
                    if f.occupate[4] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Va da chi ti aspetta, poi al prossimo") },
                    Scelta(combinazioni(&scorciatoia::PER_CHI_ASPETTA), c.scorciatoia_aspetta as usize),
                    Config(|c, i| c.scorciatoia_aspetta = i as u8)).se(c.t3),
            ]),
            g("", vec![
                Riga::new("clock", tr("Orologio"), tr("Formato dell'ora"), Scelta(vec![tr("24 ore"), tr("12 ore")], c.ore12 as usize), Config(|c, i| c.ore12 = i == 1)),
                Riga::new("thermometer-simple", tr("Temperature"), tr("Unità per meteo, scheda video e processore"),
                    Scelta(vec!["°C", "°F"], c.fahrenheit as usize), Config(|c, i| c.fahrenheit = i == 1)),
                meteo(),
            ]),
        ],
        1 => vec![
            g("", vec![
                Riga::new("drop", tr("Forma"), tr("Pillola staccata o notch attaccato al bordo"),
                    Scelta(vec![tr("Pillola"), tr("Notch")], (c.style == NotchStyle::BezelNotch) as usize),
                    Config(|c, i| c.style = if i == 0 { NotchStyle::FloatingPill } else { NotchStyle::BezelNotch })),
                Riga::new("circle-half", tr("Vetro"), tr("Scuro si legge meglio, chiaro è più trasparente"),
                    Scelta(vec![tr("Scuro"), tr("Chiaro")], (c.glass_theme == GlassTheme::Crystal) as usize),
                    Config(|c, i| c.glass_theme = if i == 0 { GlassTheme::Smoked } else { GlassTheme::Crystal })),
            ]),
            g(tr("Dimensione"), vec![
                Riga::new("resize", tr("Pillola"), tr("Da chiuso, con avvisi e richieste"), Cursore(c.scala_pillola), Config(|c, i| c.scala_pillola = percento(i))),
                Riga::new("app-window", tr("Pannello"), tr("Da aperto. Si apre mentre la cambi"), Cursore(c.scala), Config(|c, i| c.scala = percento(i))),
            ]),
            g("", schermo(f).into_iter().chain([
                Riga::new("frame-corners", tr("Visibile negli screenshot"), tr("Se spento non compare in catture e dirette"), Interruttore(c.capturable), Config(|c, _| c.capturable = !c.capturable)),
            ]).collect()),
        ],
        PRIMO_PIANO => {
            let mut v = vec![Riga::new("music-notes", tr("Mentre suona qualcosa"), tr("Il brano, oppure la pillola di sempre"),
                Scelta(vec![tr("Brano"), tr("Le mie voci")], !c.musica_davanti as usize), Config(|c, i| c.musica_davanti = i == 0))];
            if c.in_vista.contains(&Voce::Agente) {
                let nome = f.agenti.first().map(|a| a.chiave()).unwrap_or_default();
                let riga = Riga::new("robot", tf("Agente: {}", &[&nome]), tr("Cerchio fuori: sessione. Cerchio dentro: settimana"), Niente, Fai::Niente);
                if f.agenti.len() == 1 {
                    v.push(riga);
                }
            }
            if !f.agenti.is_empty() {
                v.push(Riga::new("gauge", tr("Quote degli agenti"), tr("Quanto resta, oppure quanto hai usato"),
                    Scelta(vec![tr("Rimasto"), tr("Usato")], !c.quota_rimasta as usize), Config(|c, i| c.quota_rimasta = i == 0)));
            }
            if c.in_vista.contains(&Voce::Meteo) {
                v.push(meteo());
            }
            let mut b = vec![
                Riga::new("timer", tr("Timer"), tr("Quanto manca, mentre corre"), Interruttore(c.bolla.timer), Config(|c, _| c.bolla.timer = !c.bolla.timer)),
                Riga::new("download-simple", tr("Download"), tr("Finché scaricano, nella cartella Download"), Interruttore(c.bolla.scarichi), Config(|c, _| c.bolla.scarichi = !c.bolla.scarichi)),
                Riga::new("tray", tr("Ripiano"), tr("Quanti file ci hai lasciato"), Interruttore(c.bolla.ripiano), Config(|c, _| c.bolla.ripiano = !c.bolla.ripiano)),
                Riga::new("bell", tr("Notifiche da leggere"), tr("L'icona di chi ha scritto, finché non le apri"), Interruttore(c.bolla.notifiche), Config(|c, _| c.bolla.notifiche = !c.bolla.notifiche)),
            ];
            if f.t3 || !f.terminale.is_empty() {
                b.insert(0, Riga::new("check-circle", tr("Agenti che hanno finito"), tr("Con un pallino, finché non apri la chat"), Interruttore(c.bolla.finiti), Config(|c, _| c.bolla.finiti = !c.bolla.finiti)).se(f.t3 && c.bolla.t3));
                b.insert(0, Riga::new("chat-circle-dots", if f.terminale.is_empty() { "T3 Code" } else { tr("Agenti IA") }, tr("Conversazioni al lavoro o che aspettano te"), Interruttore(c.bolla.t3), Config(|c, _| c.bolla.t3 = !c.bolla.t3)));
            }
            let mut gruppi = vec![g("", v), g(tr("Nelle bolle accanto"), b)];
            if c.in_vista.contains(&Voce::Agente) && f.agenti.len() > 1 {
                let scelto = voci::agente_scelto(&f.agenti, &c.agente);
                let mut righe = vec![Riga::new("sparkle", tr("Automatico"), if f.t3 { tr("Tutti quelli che stai usando in T3 Code, anche insieme") } else { tr("Quello che ha consumato di più") }, Spunta(scelto.is_none()), Fai::Agente(0))];
                righe.extend(f.agenti.iter().enumerate().map(|(i, a)| {
                    let quote = a.limiti.iter().map(|l| format!("{} {}", l.nome(), l.quota(c.quota_rimasta).numero())).collect::<Vec<_>>().join(" · ");
                    let quote = format!("{} {}", quote, crate::agenti::parola(c.quota_rimasta));
                    Riga::new("robot", a.chiave(), quote, Spunta(scelto.is_some_and(|s| std::ptr::eq(s, a))), Fai::Agente(i as u8 + 1))
                }));
                gruppi.insert(0, g(tr("Agente nella pillola"), righe));
            }
            gruppi
        }
        3 => {
            let mut v = vec![
            Riga::new("house-simple", "Home", tr("Quello che hai scelto per la pillola, in grande. Si apre per prima"), Interruttore(c.schede.casa), Config(|c, _| c.schede.casa = !c.schede.casa)),
            Riga::new("music-notes", tr("Media"), tr("Brano in ascolto e controlli"), Interruttore(c.schede.media), Config(|c, _| c.schede.media = !c.schede.media)),
            Riga::new("gauge", tr("Sistema"), tr("Consumi, temperature e programmi"), Interruttore(c.schede.sistema), Config(|c, _| c.schede.sistema = !c.schede.sistema)),
            Riga::new("timer", tr("Timer"), tr("Conto alla rovescia"), Interruttore(c.schede.timer), Config(|c, _| c.schede.timer = !c.schede.timer)),
            Riga::new("tray", tr("Ripiano"), tr("File da tenere a portata"), Interruttore(c.schede.ripiano), Config(|c, _| c.schede.ripiano = !c.schede.ripiano)),
            Riga::new("clipboard-text", tr("Appunti"), tr("Ultime cose copiate, solo in memoria"), Interruttore(c.appunti), Config(|c, _| c.appunti = !c.appunti)),
            ];
            if f.t3 || f.quote {
                v.push(Riga::new("robot", tr("Agenti IA"), tr("Quanto resta di sessione e settimana"), Interruttore(c.schede.agenti), Config(|c, _| c.schede.agenti = !c.schede.agenti)));
            }
            vec![
                g(tr("Schede da mostrare"), v),
                g("", vec![Riga::new("sliders-horizontal", tr("Seconda barra del Centro"), tr("Sotto al volume: microfono o luminosità"),
                    Scelta(vec![tr("Microfono"), tr("Luminosità")], c.luminosita as usize), Config(|c, i| c.luminosita = i == 1)),
                    Riga::new("text-aa", tr("Copia testo dallo schermo"), tr("Accanto a Cattura. Lo legge Windows, sul tuo PC"), Interruttore(c.testo), Config(|c, _| c.testo = !c.testo)),
                    Riga::new("microphone-stage", tr("Testi delle canzoni"), tr("A tempo con la musica. Cerca titolo e artista su lrclib.net"), Interruttore(c.parole), Config(|c, _| c.parole = !c.parole))]),
            ]
        }
        4 => {
            let v = &c.avvisa;
            let mut vive = vec![
                Riga::new("sparkle", tr("Attività dal vivo"), tr("Piccoli avvisi quando succede qualcosa"), Interruttore(c.avvisi), Config(|c, _| c.avvisi = !c.avvisi)),
                Riga::new("music-note", tr("Brani"), tr("Quando cambia la canzone"), Interruttore(v.brani), Config(|c, _| c.avvisa.brani = !c.avvisa.brani)),
                Riga::new("headphones", tr("Cuffie, controller e chiavette"), tr("Quando li colleghi o li stacchi"), Interruttore(v.dispositivi), Config(|c, _| c.avvisa.dispositivi = !c.avvisa.dispositivi)),
                Riga::new("tray-arrow-down", tr("Download"), tr("Quando un file è pronto"), Interruttore(v.scaricati), Config(|c, _| c.avvisa.scaricati = !c.avvisa.scaricati)),
                Riga::new("microphone", tr("Microfono e Bloc Maiusc"), tr("Quando li accendi o li spegni"), Interruttore(v.tasti), Config(|c, _| c.avvisa.tasti = !c.avvisa.tasti)),
                Riga::new("video-camera", tr("Privacy"), tr("Quando un'app usa microfono o webcam"), Interruttore(v.privacy), Config(|c, _| c.avvisa.privacy = !c.avvisa.privacy)),
                Riga::new("image", tr("Screenshot"), tr("Anteprima da salvare con un clic"), Interruttore(v.schermate), Config(|c, _| c.avvisa.schermate = !c.avvisa.schermate)),
                Riga::new("hand-waving", tr("Saluto"), tr("Quando sblocchi il PC"), Interruttore(v.saluto), Config(|c, _| c.avvisa.saluto = !c.avvisa.saluto)),
            ];
            for x in vive.iter_mut().skip(1) {
                x.attiva = c.avvisi;
            }
            let mut v = vec![
                g("", vec![
                    Riga::new("bell-ringing", tr("Banner delle notifiche"), tr("Le notifiche di Windows scendono dal notch"), Interruttore(c.banner), Config(|c, _| c.banner = !c.banner)),
                    Riga::new("hourglass-medium", tr("Durata"), tr("Quanto restano sullo schermo"),
                        Scelta(vec![tr("Breve"), tr("Normale"), tr("Lunga")], c.durata as usize), Config(|c, i| c.durata = [Durata::Breve, Durata::Normale, Durata::Lunga][i])),
                ]),
                g("", vive),
            ];
            if f.batteria {
                v.push(g("", vec![Riga::new("battery-high", tr("Batteria"), tr("Caricatore collegato o staccato, batteria quasi scarica"), Interruttore(c.avvisa.batteria), Config(|c, _| c.avvisa.batteria = !c.avvisa.batteria))]));
            }
            // A chi non usa agenti queste righe non dicono niente
            let mut ia = Vec::new();
            if f.t3 {
                ia.push(Riga::new("chat-circle-dots", "T3 Code", tr("Conversazioni al lavoro o che aspettano te"), Interruttore(c.t3), Config(|c, _| c.t3 = !c.t3)));
            }
            if f.t3 || f.quote {
                ia.push(Riga::new("robot", tr("Quota quasi finita"), tr("Quando un agente IA arriva al 90%"), Interruttore(c.avvisa.agenti), Config(|c, _| c.avvisa.agenti = !c.avvisa.agenti)));
            }
            if f.t3 || !f.terminale.is_empty() {
                let qualcuno = c.t3 && f.t3 || f.terminale.iter().any(|t| t.1 == Stato::Acceso);
                ia.push(Riga::new("sparkle", tr("Luce quando aspetta te"), tr("Il bordo resta acceso finché un agente non ha la tua risposta"), Interruttore(c.avvisa.attesa), Config(|c, _| c.avvisa.attesa = !c.avvisa.attesa)).se(qualcuno));
                ia.push(Riga::new("eye", tr("Mostra cosa chiedono"), tr("Il comando, il file o la domanda, sotto a chi aspetta"), Interruttore(c.chiedono), Config(|c, _| c.chiedono = !c.chiedono)).se(qualcuno));
                let collegato = |n: &str| f.terminale.iter().any(|t| STRUMENTI[t.0 as usize].nome == n && t.1 == Stato::Acceso);
                let (claude, codex, copilot) = (collegato("Claude Code"), collegato("Codex"), collegato("Copilot CLI"));
                let spiega = if claude {
                    tr("Consenti, nega o scegli: per Claude Code, anche dentro T3 Code")
                } else if codex || copilot {
                    tr("Consenti o nega senza tornare al terminale")
                } else {
                    tr("Prima collega un agente qui sotto")
                };
                let qui = claude || codex || copilot;
                ia.push(Riga::new("check-circle", tr("Rispondi dal notch"), spiega, Interruttore(c.rispondi && qui), Config(|c, _| c.rispondi = !c.rispondi)).se(c.chiedono && qui));
                if codex {
                    ia.push(Riga::new("logo:openai", tr("Rispondi anche a Codex"), tr("Se guardi altro hai 25 secondi per farlo da qui. Riapprovalo con /hooks"),
                        Interruttore(c.rispondi && c.rispondi_codex), Config(|c, _| c.rispondi_codex = !c.rispondi_codex)).se(c.chiedono && c.rispondi));
                }
                if copilot {
                    ia.push(Riga::new("logo:copilot", tr("Rispondi anche a Copilot"), tr("Se guardi altro hai un minuto per farlo da qui. Vale per le sessioni nuove"),
                        Interruttore(c.rispondi && c.rispondi_copilot), Config(|c, _| c.rispondi_copilot = !c.rispondi_copilot)).se(c.chiedono && c.rispondi));
                }
                v.push(g("", ia));
            }
            if !f.terminale.is_empty() || f.antigravity {
                let suo = f.antigravity.then(|| Riga::new("logo:antigravity", "Antigravity CLI", tr("Si capisce dal titolo del terminale: non tocca le sue impostazioni"),
                    Interruttore(c.antigravity), Config(|c, _| c.antigravity = !c.antigravity)));
                v.push(g(tr("Agenti nel terminale"), f.terminale.iter().map(|&(i, stato)| {
                    let s = &STRUMENTI[i as usize];
                    let spiega = match stato {
                        Stato::Illeggibile => tr("Le sue impostazioni non si leggono: non le tocco"),
                        // Avviato da dentro lo zip il programma sparisce: il gancio punterebbe nel vuoto
                        Stato::Spento if crate::attese::provvisorio() => tr("Prima estrai Island dallo zip: da qui il collegamento non durerebbe"),
                        // Codex non esegue un gancio nuovo finché non lo si approva da lui
                        Stato::Acceso if s.nome == "Codex" => tr("Ora approvalo in Codex: scrivi /hooks"),
                        Stato::Acceso => tr("Collegato. Vale per le sessioni nuove"),
                        Stato::Spento => tr("Avvisa il notch quando aspetta il tuo sì"),
                    };
                    Riga::new(crate::loghi::di(s.nome).unwrap_or("terminal-window"), s.nome, spiega, Interruttore(stato == Stato::Acceso), Fai::Collega(i)).se(stato != Stato::Illeggibile)
                }).chain(suo).collect()));
            }
            v
        }
        5 => {
            let gradi = |a: i32| if a <= 0 { tr("spento").to_string() } else { format!("{}°", gradi(a)) };
            vec![
                g("", vec![
                    Riga::new("game-controller", tr("Nascosto a schermo intero"), tr("In giochi e video scende per gli avvisi importanti, o se lo chiami"), Interruttore(c.hide_in_fullscreen), Config(|c, _| c.hide_in_fullscreen = !c.hide_in_fullscreen)),
                    Riga::new("keyboard", tr("Chiamalo con i tasti"),
                        if f.occupate[5] { tr("Già usata da un altro programma: scegline un'altra") } else { tr("Lo apre anche sopra ai giochi") },
                        Scelta(combinazioni(&scorciatoia::SCELTE), c.scorciatoia_intero as usize),
                        Config(|c, i| c.scorciatoia_intero = i as u8)).se(c.hide_in_fullscreen),
                    Riga::new("cursor-click", tr("Chiamalo col mouse"), tr("Nei video: spingi il puntatore in alto al centro"), Interruttore(c.chiama_dal_bordo), Config(|c, _| c.chiama_dal_bordo = !c.chiama_dal_bordo)).se(c.hide_in_fullscreen),
                    Riga::new("flag-checkered", tr("Riepilogo partite"), tr("Durata e temperature massime a fine partita"), Interruttore(c.partite), Config(|c, _| c.partite = !c.partite)),
                ]),
                g("", vec![
                    Riga::new("graphics-card", tr("Allarme scheda video"), if f.gpu { tr("Avvisa quando supera la soglia") } else { tr("Serve una scheda NVIDIA") },
                        Passi(gradi(c.allarme_gpu)), Config(|c, i| c.allarme_gpu = soglia(c.allarme_gpu, i == 1))).se(f.gpu),
                    Riga::new("cpu", tr("Allarme processore"), if f.temp_cpu { tr("Avvisa quando supera la soglia") } else { tr("Serve MSI Afterburner aperto") },
                        Passi(gradi(c.allarme_cpu)), Config(|c, i| c.allarme_cpu = soglia(c.allarme_cpu, i == 1))).se(f.temp_cpu),
                ]),
            ]
        }
        PRESTAZIONI => {
            let (cpu, mb) = f.consumo.map_or((String::from("…"), String::from("…")), |(p, m)| {
                (decimale(format!("{p:.1}%")), format!("{m:.0} MB"))
            });
            vec![
                g("", vec![
                    // Sui PC fissi "automatica" non vorrebbe dire niente
                    if f.batteria {
                        Riga::new("leaf", tr("Modalità"), tr("Automatica: risparmia solo a batteria"),
                            Scelta(vec![tr("Fluida"), tr("Risparmio"), tr("Automatica")], [2, 0, 1][c.prestazioni as usize]),
                            Config(|c, i| c.prestazioni = [Prestazioni::Fluida, Prestazioni::Risparmio, Prestazioni::Auto][i]))
                    } else {
                        Riga::new("leaf", tr("Modalità"), tr("Risparmio: animazioni e vetro si aggiornano meno spesso"),
                            Scelta(vec![tr("Fluida"), tr("Risparmio")], (c.prestazioni == Prestazioni::Risparmio) as usize),
                            Config(|c, i| c.prestazioni = [Prestazioni::Fluida, Prestazioni::Risparmio][i]))
                    },
                    Riga::new("eye", tr("Vetro dal vivo"), tr("Mostra lo schermo che c'è dietro. Spento consuma meno"), Interruttore(c.vetro_vivo), Config(|c, _| c.vetro_vivo = !c.vetro_vivo)),
                    Riga::new("film-strip", tr("Animazioni"), tr("Spente: tutto cambia all'istante"), Interruttore(c.animazioni), Config(|c, _| c.animazioni = !c.animazioni)),
                ]),
                g(tr("Quanto consuma adesso"), vec![
                    Riga::new("cpu", tr("Processore"), "", Passi(cpu), Fai::Niente),
                    Riga::new("memory", tr("Memoria"), "", Passi(mb), Fai::Niente),
                ]),
            ]
        }
        INFORMAZIONI => vec![
            g("", if crate::pacchetto::impacchettato() {
                vec![Riga::new("check-circle", tr("Gli aggiornamenti arrivano dal Microsoft Store"), tr("Si installano da soli"), Niente, Fai::Niente)]
            } else {
                let mut v = versione(&f.novita);
                v.push(Riga::new("bell", tr("Avvisami delle versioni nuove"), tr("Guarda su GitHub una volta al giorno. Installa solo se lo dici tu"), Interruttore(c.aggiornamenti), Config(|c, _| c.aggiornamenti = !c.aggiornamenti)));
                v
            }),
            g("", vec![
                Riga::new("shield-check", tr("I tuoi dati restano qui"), {
                    let github = c.aggiornamenti && !crate::pacchetto::impacchettato();
                    let siti: Vec<_> = [("open-meteo.com", true), ("lrclib.net", c.parole), ("github.com", github)].into_iter().filter(|s| s.1).map(|s| s.0).collect();
                    tf("Va online solo su {}. Nessun account", &[&siti.join(", ")])
                }, Niente, Fai::Niente),
            ]),
            g("", vec![
                Riga::new("folder-open", tr("Cartella dei dati"), tr("Impostazioni e file del ripiano"), Bottone(tr("Apri")), Fai::Cartella),
                Riga::new("certificate", tr("Crediti e licenze"), tr("Dati meteo di Open-Meteo.com (CC BY 4.0), e tutti gli altri"), Bottone(tr("Apri")), Fai::Licenze),
                Riga::new("arrow-counter-clockwise!", tr("Ripristina tutto"), tr("Rimette le impostazioni di partenza"), Bottone(if f.sicuro { tr("Sicuro?") } else { tr("Ripristina") }), Fai::Ripristina),
            ]),
        ],
        _ => vec![g("", vec![lingua(), avvio(), meteo(), livello()])],
    }
}

/// Per confrontare senza badare a maiuscole e accenti.
fn piatto(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c {
        'à' | 'á' => 'a',
        'è' | 'é' => 'e',
        'ì' | 'í' => 'i',
        'ò' | 'ó' => 'o',
        'ù' | 'ú' => 'u',
        c => c,
    }).collect()
}

/// Le righe di tutte le pagine che contengono ogni parola cercata. Sono quelle vere: si usano da lì.
fn cerca(cosa: &str, f: &Fatti) -> Vec<Gruppo> {
    let cosa = piatto(cosa);
    let parole: Vec<&str> = cosa.split_whitespace().collect();
    let mut trovati = Vec::new();
    for (sez, (nome, _)) in sezioni().into_iter().enumerate() {
        let mut gruppi = pagina(sez, f);
        if sez == PRIMO_PIANO {
            // Lì sono riquadri da scegliere, non righe
            let piena = f.cfg.in_vista.len() >= voci::MASSIME;
            gruppi.push(g("", f.possibili.iter().map(|v| {
                let si = f.cfg.in_vista.contains(v);
                Riga::new(v.icona(), v.nome(), if piena && !si { tr("Quattro al massimo: togline una per cambiarla") } else { tr("Nella pillola, accanto all'ora") }, Ctrl::Interruttore(si), Fai::Voce(*v)).se(si || !piena)
            }).collect()));
        }
        for mut gr in gruppi {
            let attorno = piatto(&format!("{nome} {}", gr.titolo));
            gr.righe.retain(|r| {
                let testo = format!("{attorno} {} {}", piatto(&r.titolo), piatto(&r.spiega));
                !matches!(r.fai, Fai::Niente) && parole.iter().all(|p| testo.contains(p))
            });
            if !gr.righe.is_empty() {
                let titolo = if gr.titolo.is_empty() { Cow::Borrowed(nome) } else { Cow::Owned(format!("{nome} · {}", gr.titolo)) };
                // Due gruppi della stessa pagina senza titolo diventano uno
                match trovati.last_mut() {
                    Some(Gruppo { titolo: t, righe }) if *t == titolo => righe.append(&mut gr.righe),
                    _ => trovati.push(g(titolo, gr.righe)),
                }
            }
        }
    }
    trovati
}

/// La dimensione va dall'80 al 150%, di 5 in 5.
const TACCHE: usize = 15;
fn percento(tacca: usize) -> u32 {
    80 + 5 * tacca.min(TACCHE - 1) as u32
}
fn tacca(p: u32) -> usize {
    ((p.clamp(80, 150) - 80 + 2) / 5) as usize
}

/// I nomi da mettere nella scelta, cosa scrivere nelle impostazioni per ognuno, e quale vale adesso.
fn quali_schermi(v: &[Schermo], ora: &str) -> (Vec<&'static str>, Vec<String>, usize) {
    let altri = v.iter().skip(1).zip(["2", "3", "4", "5"]).map(|(s, n)| (if v.len() == 2 { tr("Secondario") } else { n }, s.id.clone()));
    let (nomi, id): (Vec<_>, Vec<_>) = std::iter::once((tr("Principale"), String::new())).chain(altri).chain([(tr("Segue il mouse"), schermi::MOUSE.to_string())]).unzip();
    let scelto = id.iter().position(|i| i == ora).unwrap_or(0);
    (nomi, id, scelto)
}

/// Con uno schermo solo non c'è niente da scegliere.
fn schermo(f: &Fatti) -> Option<Riga> {
    if f.schermi.len() < 2 {
        return None;
    }
    let (nomi, _, scelto) = quali_schermi(&f.schermi, &f.cfg.schermo);
    let quali = if f.schermi.len() == 2 {
        tf("Dove sta il notch. Il secondario è {}", &[&f.schermi[1].nome])
    } else {
        f.schermi.iter().enumerate().skip(1).map(|(i, s)| format!("{}: {}", i + 1, s.nome)).collect::<Vec<_>>().join(" · ")
    };
    Some(Riga::new("monitor", tr("Monitor"), quali, Ctrl::Scelta(nomi, scelto), Fai::Schermo))
}

/// La soglia successiva dell'allarme, di 5 in 5; sotto i 60 gradi si spegne.
fn soglia(ora: i32, su: bool) -> i32 {
    match (ora, su) {
        (0, true) => 60,
        (x, true) => (x + 5).min(100),
        (x, false) if x <= 60 => 0,
        (x, false) => x - 5,
    }
}

// ── La finestra ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Zona {
    Cerca,
    /// La x che svuota la ricerca
    Pulisci,
    Sezione(u8),
    Riga(u8, u8),
    Voce(u8),
    Inizia,
}

/// Cosa si anima: ogni valore insegue il suo arrivo.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Moto {
    Sopra(Zona),
    Acceso(u8, u8),
    Dove(u8, u8),
    Quanto(u8, u8),
    Scelta(u8),
    Larga,
    Barra,
    Sicuro,
}

struct Fin {
    hwnd: HWND,
    data: SharedData,
    cmd: Sender<BackendCommand>,
    fabbrica: ID2D1Factory,
    tondo: ID2D1StrokeStyle,
    car: Caratteri,
    rt: Option<ID2D1RenderTarget>,
    pen: Option<ID2D1SolidColorBrush>,
    /// I loghi già caricati: valgono finché dura `rt`
    loghi: RefCell<HashMap<*const u8, ID2D1Bitmap>>,
    dpi: f32,
    sez: usize,
    cerca: String,
    /// Da 0 a 1 mentre la pagina entra
    entra: f32,
    zone: Vec<(D2D_RECT_F, Zona)>,
    /// Le barre in vista: riga, inizio e lunghezza
    piste: Vec<(u8, f32, f32)>,
    /// Quella che si sta trascinando
    tira: Option<u8>,
    /// Posizione delle righe nella pagina, per portarle in vista con la tastiera
    posti: Vec<(u8, f32, f32)>,
    sopra: Option<Zona>,
    premuta: Option<Zona>,
    fuoco: Option<Zona>,
    moti: HashMap<Moto, f32>,
    scorso: f32,
    scorri: f32,
    massimo: f32,
    sicuro: Option<Instant>,
    fatti: Fatti,
    contati: Option<(u64, Instant)>,
    ultimo: Instant,
    dt: f32,
    muove: bool,
}

thread_local! {
    static FIN: RefCell<Option<Fin>> = const { RefCell::new(None) };
}

fn con<T>(f: impl FnOnce(&mut Fin) -> T) -> Option<T> {
    FIN.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}

impl Fin {
    fn new(data: SharedData, cmd: Sender<BackendCommand>, sez: usize) -> windows::core::Result<Self> {
        let fabbrica: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let mut f = Self {
            hwnd: HWND::default(),
            data,
            cmd,
            tondo: renderer::tratto_tondo(&fabbrica)?,
            fabbrica,
            car: Caratteri::new()?,
            rt: None,
            pen: None,
            loghi: Default::default(),
            dpi: 96.0,
            sez,
            cerca: String::new(),
            entra: 1.0,
            zone: Vec::new(),
            piste: Vec::new(),
            tira: None,
            posti: Vec::new(),
            sopra: None,
            premuta: None,
            fuoco: None,
            moti: HashMap::new(),
            scorso: 0.0,
            scorri: 0.0,
            massimo: 0.0,
            sicuro: None,
            fatti: Fatti::default(),
            contati: None,
            ultimo: Instant::now(),
            dt: 0.0,
            muove: false,
        };
        f.raccogli();
        Ok(f)
    }

    /// Rilegge tutto ciò che la pagina mostra. Dice se è cambiato qualcosa.
    fn raccogli(&mut self) -> bool {
        let mut n = Fatti { consumo: self.fatti.consumo, ..Default::default() };
        if let Ok(g) = self.data.lock() {
            n.cfg = g.config.clone();
            n.gpu = g.gpu.available;
            n.temp_cpu = g.cpu_temp.is_some();
            n.batteria = g.batteria.is_some();
            n.ora = g.clock_hhmm.clone();
            n.voci = voci::in_pillola(&self.car, &g);
            n.possibili = voci::TUTTE.into_iter().filter(|v| v.possibile(&g)).collect();
            n.agenti = g.agenti.clone();
            n.novita = g.novita.clone();
        }
        n.schermi = schermi::tutti();
        n.t3 = crate::t3::programma().is_some();
        n.quote = crate::agenti::locali();
        n.terminale = STRUMENTI.iter().enumerate().filter(|(_, s)| s.presente()).map(|(i, s)| (i as u8, s.stato())).collect();
        n.antigravity = crate::attese::ha_antigravity();
        n.citta = crate::luogo::carica().map(|l| l.nome);
        n.occupate = [0, 1, 2, 3, 4, 5].map(|i| scorciatoia::OCCUPATE[i].load(Ordering::Relaxed));
        self.sicuro = self.sicuro.filter(|q| q.elapsed().as_secs_f32() < 3.5);
        n.sicuro = self.sicuro.is_some();
        let nuovo = n != self.fatti;
        self.fatti = n;
        nuovo
    }

    fn misura_consumo(&mut self) {
        let (mut a, mut b, mut k, mut u) = Default::default();
        let mut m = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        unsafe {
            let p = GetCurrentProcess();
            if GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u).is_err()
                || GetProcessMemoryInfo(p, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb).is_err()
            {
                return;
            }
        }
        let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        let ora = (n(k) + n(u), Instant::now());
        if let Some((prima, quando)) = self.contati {
            let nuclei = std::thread::available_parallelism().map_or(8, |n| n.get()) as f32;
            let p = (ora.0 - prima) as f32 / (quando.elapsed().as_secs_f32() * 1e7).max(1.0) / nuclei * 100.0;
            self.fatti.consumo = Some((p, m.PrivateUsage as f32 / 1_048_576.0));
        }
        self.contati = Some(ora);
    }

    // ── Disegno ──────────────────────────────────────────────────────────────

    fn insegui(&mut self, k: Moto, a: f32) -> f32 {
        let vai = self.fatti.cfg.animazioni;
        let passo = 1.0 - (-self.dt * 16.0).exp();
        let v = self.moti.entry(k).or_insert(a);
        if !vai || (*v - a).abs() < 0.004 {
            *v = a;
        } else {
            *v += (a - *v) * passo;
            self.muove = true;
        }
        *v
    }

    fn pen(&self, c: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        let p = self.pen.as_ref().unwrap();
        unsafe { p.SetColor(&c) };
        p
    }

    fn rt(&self) -> &ID2D1RenderTarget {
        self.rt.as_ref().unwrap()
    }

    fn pieno(&self, q: D2D_RECT_F, raggio: f32, c: D2D1_COLOR_F) {
        unsafe { self.rt().FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: q, radiusX: raggio, radiusY: raggio }, self.pen(c)) };
    }

    fn contorno(&self, q: D2D_RECT_F, raggio: f32, spesso: f32, c: D2D1_COLOR_F) {
        unsafe { self.rt().DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: q, radiusX: raggio, radiusY: raggio }, self.pen(c), spesso, None) };
    }

    fn testo(&self, s: &str, q: D2D_RECT_F, corpo: f32, peso: i32, lato: Lato, a_capo: bool, c: D2D1_COLOR_F) {
        let f = self.car.formato(corpo, peso, lato, a_capo);
        if let Some(l) = self.car.impagina(s, &f, q.right - q.left, q.bottom - q.top, peso > 0) {
            unsafe {
                if a_capo {
                    let _ = l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                }
                self.rt().DrawTextLayout(pt(q.left, q.top), &l, self.pen(c), D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
    }

    fn logo(&self, px: &[u8], x: f32, y: f32, lato: f32, alfa: f32) {
        let n = crate::iconapp::DIM;
        let p = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            let mut pronti = self.loghi.borrow_mut();
            if !pronti.contains_key(&px.as_ptr()) {
                if let Ok(b) = self.rt().CreateBitmap(D2D_SIZE_U { width: n, height: n }, Some(px.as_ptr() as *const _), n * 4, &p) {
                    pronti.insert(px.as_ptr(), b);
                }
            }
            if let Some(b) = pronti.get(&px.as_ptr()) {
                let q = r(x - lato * 0.5, y - lato * 0.5, lato, lato);
                self.rt().DrawBitmap(b, Some(&q), alfa, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }

    fn icona(&self, nome: &str, x: f32, y: f32, corpo: f32, c: D2D1_COLOR_F) {
        use crate::icone::Modo;
        if let Some(px) = crate::loghi::pixel(nome) {
            return self.logo(px, x, y, corpo * 1.1, c.a);
        }
        let Some((velo, tratto, modo)) = crate::icone::glifo(nome) else { return };
        let q = r(x - 40.0, y - 40.0, 80.0, 80.0);
        let mut b = [0u8; 4];
        if modo == Modo::Segno {
            return self.testo(tratto.encode_utf8(&mut b), q, corpo * 0.82, SEGNO, Lato::Centro, false, c);
        }
        if let Some(v) = velo {
            self.testo(v.encode_utf8(&mut b), q, corpo * 1.12, ICONA, Lato::Centro, false, D2D1_COLOR_F { a: c.a * 0.24, ..c });
        }
        self.testo(tratto.encode_utf8(&mut b), q, corpo * 1.12, ICONA, Lato::Centro, false, c);
    }

    /// Il segno del fuoco si vede solo se si usa la tastiera.
    fn anello(&self, z: Zona, q: D2D_RECT_F, raggio: f32) {
        if self.fuoco == Some(z) {
            let q = D2D_RECT_F { left: q.left - 2.5, top: q.top - 2.5, right: q.right + 2.5, bottom: q.bottom + 2.5 };
            self.contorno(q, raggio + 2.5, 1.6, col(ACCENTO, 0.95));
        }
    }

    fn sopra(&mut self, z: Zona) -> f32 {
        let si = self.sopra == Some(z);
        self.insegui(Moto::Sopra(z), si as u8 as f32)
    }

    /// Lo stesso filo con la goccia del pannello.
    fn interruttore(&self, dx: f32, cy: f32, v: f32, luce: f32, a: f32) {
        const CORSA: f32 = 20.0;
        let x0 = dx - 8.0 - CORSA;
        let x = x0 + CORSA * v;
        let k = |c: D2D1_COLOR_F| D2D1_COLOR_F { a: c.a * a, ..c };
        self.pieno(r(x0 - 5.0, cy - 2.0, CORSA + 10.0, 4.0), 2.0, k(bianco(0.16 + 0.08 * luce)));
        self.pieno(r(x0 - 5.0, cy - 2.0, x - x0 + 5.0, 4.0), 2.0, k(col(ACCENTO, 0.55 * v)));
        let st = v * (1.0 - v) * 20.0;
        let goccia = |raggio: f32, c: D2D1_COLOR_F| self.pieno(r(x - raggio - st * 0.5, cy - raggio + st * 0.12, 2.0 * raggio + st, 2.0 * raggio - st * 0.24), raggio, k(c));
        goccia(11.5 + luce, col(ACCENTO, 0.20 * v));
        goccia(8.0, col([200, 206, 222], 0.70 + 0.30 * v));
        goccia(5.8 * (1.0 - v), col([38, 42, 56], 1.0 - v));
        goccia(8.0, col(ACCENTO, 0.75 * v));
    }

    /// Disegna il comando di una riga e dice quanto spazio ha preso.
    fn comando(&mut self, riga: &Riga, i: u8, dx: f32, cy: f32, a: f32, vista: (f32, f32)) -> f32 {
        let s = if self.cerca.is_empty() { self.sez as u8 } else { TROVATE };
        let ok = riga.attiva && cy > vista.0 && cy < vista.1;
        let k = |c: D2D1_COLOR_F| D2D1_COLOR_F { a: c.a * a, ..c };
        match &riga.ctrl {
            Ctrl::Niente => 0.0,
            Ctrl::Interruttore(si) => {
                let v = self.insegui(Moto::Acceso(s, i), *si as u8 as f32);
                let luce = self.sopra(Zona::Riga(i, 0));
                self.interruttore(dx, cy, v, luce, a);
                self.anello(Zona::Riga(i, 0), r(dx - 42.0, cy - 13.0, 44.0, 26.0), 13.0);
                52.0
            }
            Ctrl::Spunta(si) => {
                let v = self.insegui(Moto::Acceso(s, i), *si as u8 as f32);
                let luce = self.sopra(Zona::Riga(i, 0));
                let q = r(dx - 24.0, cy - 11.0, 22.0, 22.0);
                self.contorno(D2D_RECT_F { left: q.left + 0.75, top: q.top + 0.75, right: q.right - 0.75, bottom: q.bottom - 0.75 }, 10.25, 1.5, k(bianco((0.28 + 0.25 * luce) * (1.0 - v))));
                let m = 11.0 * v.clamp(0.0, 1.0);
                self.pieno(r(dx - 13.0 - m, cy - m, 2.0 * m, 2.0 * m), m, k(col(ACCENTO, 0.95 * v)));
                self.icona("check!", dx - 13.0, cy, 14.0, k(inchiostro(0.95 * v)));
                self.anello(Zona::Riga(i, 0), q, 11.0);
                34.0
            }
            Ctrl::Scelta(nomi, scelto) => {
                let larghi: Vec<f32> = nomi.iter().map(|n| self.car.larghezza(n, 12.0, 600) + 24.0).collect();
                let tot: f32 = larghi.iter().sum::<f32>() + 6.0;
                let q = r(dx - tot, cy - 16.0, tot, 32.0);
                self.pieno(q, 10.0, k(bianco(0.07)));
                let inizio = |n: usize| q.left + 3.0 + larghi[..n].iter().sum::<f32>();
                if *scelto < nomi.len() {
                    let x = self.insegui(Moto::Dove(s, i), inizio(*scelto) - q.right) + q.right;
                    let w = self.insegui(Moto::Quanto(s, i), larghi[*scelto]);
                    self.pieno(r(x, q.top + 3.0, w, 26.0), 7.5, k(col(ACCENTO, 0.92)));
                }
                for (n, nome) in nomi.iter().enumerate() {
                    let z = Zona::Riga(i, n as u8);
                    let h = self.sopra(z);
                    let p = r(inizio(n), q.top + 3.0, larghi[n], 26.0);
                    let c = if n == *scelto { inchiostro(0.95) } else { bianco(T2 + 0.35 * h) };
                    self.testo(nome, p, 12.0, 600, Lato::Centro, false, k(c));
                    if ok {
                        self.zone.push((p, z));
                    }
                }
                if matches!(self.fuoco, Some(Zona::Riga(j, _)) if j == i) {
                    self.anello(self.fuoco.unwrap(), q, 10.0);
                }
                tot
            }
            Ctrl::Passi(valore) => {
                if matches!(riga.fai, Fai::Niente) {
                    self.testo(valore, r(dx - 120.0, cy - 15.0, 120.0, 30.0), 15.0, 600, Lato::Dx, false, k(bianco(T1)));
                    return 120.0;
                }
                for (n, (x, segno)) in [(dx - 118.0, "minus!"), (dx - 30.0, "plus!")].into_iter().enumerate() {
                    let z = Zona::Riga(i, n as u8);
                    let h = self.sopra(z);
                    let p = r(x, cy - 15.0, 30.0, 30.0);
                    self.pieno(p, 15.0, k(bianco(0.09 + 0.10 * h)));
                    self.icona(segno, x + 15.0, cy, 14.0, k(bianco(T1)));
                    if ok {
                        self.zone.push((p, z));
                    }
                }
                self.testo(valore, r(dx - 88.0, cy - 15.0, 58.0, 30.0), 13.5, 600, Lato::Centro, false, k(bianco(T1)));
                if matches!(self.fuoco, Some(Zona::Riga(j, _)) if j == i) {
                    self.anello(self.fuoco.unwrap(), r(dx - 118.0, cy - 15.0, 118.0, 30.0), 15.0);
                }
                118.0
            }
            Ctrl::Cursore(valore) => {
                let z = Zona::Riga(i, tacca(*valore) as u8);
                let h = self.insegui(Moto::Sopra(Zona::Riga(i, 0)), (self.tira == Some(i) || matches!(self.sopra, Some(Zona::Riga(j, _)) if j == i)) as u8 as f32);
                let (w, x0) = (168.0, dx - 168.0 - 8.0);
                let v = self.insegui(Moto::Dove(s, i), tacca(*valore) as f32 / (TACCHE - 1) as f32);
                let x = x0 + w * v;
                self.pieno(r(x0 - 3.0, cy - 3.0, w + 6.0, 6.0), 3.0, k(bianco(0.13)));
                self.pieno(r(x0 - 3.0, cy - 3.0, x - x0 + 3.0, 6.0), 3.0, k(col(ACCENTO, 0.92)));
                // Dove sta la misura normale
                self.pieno(r(x0 + w * tacca(100) as f32 / (TACCHE - 1) as f32 - 1.0, cy + 8.0, 2.0, 4.0), 1.0, k(bianco(0.30)));
                let m = 8.0 + 1.5 * h;
                self.pieno(r(x - m, cy - m, 2.0 * m, 2.0 * m), m, k(bianco(0.97)));
                self.testo(&format!("{valore}%"), r(x0 - 66.0, cy - 15.0, 50.0, 30.0), 13.5, 600, Lato::Dx, false, k(bianco(T1)));
                if ok {
                    let q = r(x0 - 12.0, cy - 16.0, w + 24.0, 32.0);
                    self.zone.push((q, z));
                    self.piste.push((i, x0, w));
                }
                if matches!(self.fuoco, Some(Zona::Riga(j, _)) if j == i) {
                    self.anello(self.fuoco.unwrap(), r(x0 - 12.0, cy - 14.0, w + 24.0, 28.0), 14.0);
                }
                w + 74.0
            }
            Ctrl::Bottone(nome) => {
                let z = Zona::Riga(i, 0);
                let h = self.sopra(z);
                let w = (self.car.larghezza(nome, 12.5, 600) + 30.0).max(76.0);
                let q = r(dx - w, cy - 16.0, w, 32.0);
                let grave = if matches!(riga.fai, Fai::Ripristina) { self.insegui(Moto::Sicuro, self.fatti.sicuro as u8 as f32) } else { 0.0 };
                self.pieno(q, 10.0, k(bianco((0.10 + 0.08 * h) * (1.0 - grave))));
                self.pieno(q, 10.0, k(col(ROSSO, 0.90 * grave)));
                // L'unico pulsante che si vuole far notare
                let invita = matches!(riga.fai, Fai::Aggiorna);
                if invita {
                    self.pieno(q, 10.0, k(col(ACCENTO, 0.88 + 0.12 * h)));
                }
                self.testo(nome, q, 12.5, 600, Lato::Centro, false, k(if invita || grave > 0.5 { inchiostro(0.95) } else { bianco(T1) }));
                self.anello(z, q, 10.0);
                if ok {
                    self.zone.push((q, z));
                }
                w
            }
        }
    }

    /// I gruppi di righe, da `y` in giù. Restituisce dove finiscono.
    fn gruppi(&mut self, gr: &[Gruppo], x: f32, dx: f32, mut y: f32, a: f32, vista: (f32, f32)) -> f32 {
        let mut i = 0u8;
        let da_capo = y;
        for g in gr {
            if !g.titolo.is_empty() {
                self.testo(&g.titolo, r(x + 4.0, y, dx - x, 24.0), 12.0, 600, Lato::Sx, false, bianco(T2 * a));
                y += 28.0;
            }
            let q = r(x, y, dx - x, RIGA * g.righe.len() as f32);
            self.pieno(q, 16.0, bianco(0.045 * a));
            self.contorno(D2D_RECT_F { left: q.left + 0.5, top: q.top + 0.5, right: q.right - 0.5, bottom: q.bottom - 0.5 }, 15.5, 1.0, bianco(0.055 * a));
            for (n, riga) in g.righe.iter().enumerate() {
                let cy = y + RIGA * 0.5;
                if n > 0 {
                    self.pieno(r(x + 54.0, y - 0.5, dx - x - 70.0, 1.0), 0.0, bianco(0.06 * a));
                }
                let a = a * if riga.attiva { 1.0 } else { 0.42 };
                self.posti.push((i, y - da_capo, y - da_capo + RIGA));
                // Su un interruttore vale tutta la riga
                if riga.attiva && matches!(riga.ctrl, Ctrl::Interruttore(_) | Ctrl::Spunta(_)) {
                    let (su, giu) = (y.max(vista.0), (y + RIGA).min(vista.1));
                    if giu > su {
                        self.zone.push((D2D_RECT_F { left: x, top: su, right: dx, bottom: giu }, Zona::Riga(i, 0)));
                    }
                }
                self.icona(riga.icona, x + 29.0, cy, 20.0, col(ACCENTO, 0.92 * a));
                let largo = self.comando(riga, i, dx - 18.0, cy, a, vista);
                let testo_w = dx - 34.0 - largo - (x + 56.0);
                if riga.spiega.is_empty() {
                    self.testo(&riga.titolo, r(x + 56.0, cy - 12.0, testo_w, 24.0), 14.0, 600, Lato::Sx, false, bianco(T1 * a));
                } else {
                    self.testo(&riga.titolo, r(x + 56.0, cy - 20.0, testo_w, 20.0), 14.0, 600, Lato::Sx, false, bianco(T1 * a));
                    self.testo(&riga.spiega, r(x + 56.0, cy + 1.0, testo_w, 18.0), 12.0, 450, Lato::Sx, false, bianco(T2 * a));
                }
                y += RIGA;
                i += 1;
            }
            y += 16.0;
        }
        y
    }

    fn disegna(&mut self, w: f32, h: f32) {
        let ora = Instant::now();
        self.dt = (ora - self.ultimo).as_secs_f32().min(0.05);
        self.ultimo = ora;
        self.muove = false;
        self.zone.clear();
        self.piste.clear();
        self.posti.clear();
        if !self.fatti.cfg.animazioni {
            self.entra = 1.0;
        } else if self.entra < 1.0 {
            self.entra = (self.entra + self.dt * 5.0).min(1.0);
            self.muove = true;
        }
        let e = 1.0 - (1.0 - self.entra).powi(3);
        let (dc, sotto) = (self.rt().clone(), 14.0 * (1.0 - e));
        unsafe { dc.Clear(Some(&col(FONDO, 1.0))) };
        let gr = self.pagina_ora();

        if self.sez == BENVENUTO {
            self.benvenuto(&gr, w, e, sotto);
            return;
        }

        // Elenco a sinistra
        self.pieno(D2D_RECT_F { left: 0.0, top: 0.0, right: LATO, bottom: h }, 0.0, bianco(0.025));
        self.pieno(r(LATO - 1.0, 0.0, 1.0, h), 0.0, bianco(0.05));
        let cercando = !self.cerca.is_empty();
        self.casella_cerca();
        let voci = sezioni();
        let y0 = 66.0;
        let a = self.insegui(Moto::Barra, self.sez as f32);
        if !cercando {
            self.pieno(r(12.0, y0 + 42.0 * a, LATO - 24.0, 38.0), 11.0, col(ACCENTO, 0.16));
            self.pieno(r(12.0, y0 + 42.0 * a + 11.0, 3.0, 16.0), 1.5, col(ACCENTO, 1.0));
        }
        for (i, (nome, icona)) in voci.iter().enumerate() {
            let z = Zona::Sezione(i as u8);
            let q = r(12.0, y0 + 42.0 * i as f32, LATO - 24.0, 38.0);
            let su = self.sopra(z);
            let qui = i == self.sez && !cercando;
            if !qui {
                self.pieno(q, 11.0, bianco(0.05 * su));
            }
            let cy = q.top + 19.0;
            self.icona(icona, q.left + 25.0, cy, 18.0, if qui { col(ACCENTO, 1.0) } else { bianco(T2 + 0.3 * su) });
            self.testo(nome, r(q.left + 46.0, q.top, LATO - 80.0, 38.0), 13.5, if qui { 600 } else { 500 }, Lato::Sx, false, bianco(if qui { T1 } else { T2 + 0.25 * su }));
            if i == INFORMAZIONI && self.fatti.novita.uscita.is_some() {
                self.pieno(r(q.right - 22.0, cy - 4.0, 8.0, 8.0), 4.0, col(ACCENTO, 1.0));
            }
            self.anello(z, q, 11.0);
            self.zone.push((q, z));
        }
        self.testo(&format!("Island {}", env!("CARGO_PKG_VERSION")), r(28.0, h - 40.0, LATO - 40.0, 20.0), 11.5, 500, Lato::Sx, false, bianco(T3));

        // Pagina
        let dx = w - 26.0;
        let vista = (TESTATA, h);
        self.scorri = self.scorri.clamp(0.0, self.massimo);
        if self.fatti.cfg.animazioni && (self.scorso - self.scorri).abs() > 0.3 {
            self.scorso += (self.scorri - self.scorso) * (1.0 - (-self.dt * 18.0).exp());
            self.muove = true;
        } else {
            self.scorso = self.scorri;
        }
        unsafe { dc.PushAxisAlignedClip(&D2D_RECT_F { left: LATO, top: TESTATA - 6.0, right: w, bottom: h }, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        let y = TESTATA + sotto - self.scorso;
        let mut fine = y;
        if cercando {
            if gr.is_empty() {
                self.icona("magnifying-glass", (X0 + dx) * 0.5, y + 120.0, 34.0, bianco(T3 * e));
                self.testo(tr("Nessuna impostazione trovata"), r(X0, y + 148.0, dx - X0, 26.0), 14.0, 600, Lato::Centro, false, bianco(T2 * e));
            }
        } else if self.sez == INFORMAZIONI {
            fine = self.intestazione(X0, dx, y, e);
        } else if self.sez == PRIMO_PIANO {
            fine = self.primo_piano(X0, dx, y, e, vista);
        }
        let fine = self.gruppi(&gr, X0, dx, fine, e, vista);
        unsafe { dc.PopAxisAlignedClip() };
        self.massimo = (fine - y + TESTATA + 10.0 - h).max(0.0);
        if self.massimo > 1.0 {
            let corsa = h - TESTATA - 16.0;
            let lungo = corsa * (h - TESTATA) / (h - TESTATA + self.massimo);
            self.pieno(r(w - 9.0, TESTATA + (corsa - lungo) * self.scorso / self.massimo, 4.0, lungo), 2.0, bianco(0.16));
        }
        self.testo(if cercando { tr("Risultati") } else { voci[self.sez].0 }, r(X0 + 2.0, 24.0, 400.0, 34.0), 23.0, 650, Lato::Sx, false, bianco(T1));
    }

    /// In cima all'elenco. Ci si finisce anche solo cominciando a scrivere.
    fn casella_cerca(&mut self) {
        let q = r(12.0, 18.0, LATO - 24.0, 34.0);
        let (qui, cy) = (self.fuoco == Some(Zona::Cerca) || !self.cerca.is_empty(), 35.0);
        let su = self.sopra(Zona::Cerca);
        self.pieno(q, 10.0, bianco(0.06 + 0.03 * su));
        self.contorno(D2D_RECT_F { left: q.left + 0.5, top: q.top + 0.5, right: q.right - 0.5, bottom: q.bottom - 0.5 }, 9.5, 1.0, if qui { col(ACCENTO, 0.75) } else { bianco(0.07) });
        self.icona("magnifying-glass", q.left + 20.0, cy, 16.0, bianco(T2 + 0.2 * su));
        self.zone.push((q, Zona::Cerca));
        let (x, largo) = (q.left + 36.0, q.right - q.left - 64.0);
        if self.cerca.is_empty() {
            self.testo(tr("Cerca"), r(x, q.top, largo, 34.0), 13.0, 500, Lato::Sx, false, bianco(T3));
        }
        let w = self.car.larghezza(&self.cerca, 13.0, 500);
        if !self.cerca.is_empty() {
            // Se non ci sta si vede la fine, dove si scrive
            unsafe { self.rt().PushAxisAlignedClip(&r(x, q.top, largo, 34.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            self.testo(&self.cerca, r(x - (w + 3.0 - largo).max(0.0), q.top, w + 20.0, 34.0), 13.0, 500, Lato::Sx, false, bianco(T1));
            unsafe { self.rt().PopAxisAlignedClip() };
            let v = self.sopra(Zona::Pulisci);
            self.icona("x!", q.right - 17.0, cy, 11.0, bianco(T2 + 0.3 * v));
            self.zone.push((r(q.right - 32.0, q.top, 32.0, 34.0), Zona::Pulisci));
        }
        if self.fuoco == Some(Zona::Cerca) {
            self.pieno(r(x + (w + 1.0).min(largo - 2.0), cy - 8.0, 1.5, 16.0), 0.0, col(ACCENTO, 0.95));
        }
    }

    fn marchio(&self, x: f32, y: f32, k: f32, a: f32) {
        // La pillola, com'è sullo schermo
        let q = r(x, y, 64.0 * k, 26.0 * k);
        self.pieno(q, 13.0 * k, col([44, 50, 68], a));
        self.contorno(q, 13.0 * k, 1.2 * k, col(ACCENTO, 0.85 * a));
        self.pieno(r(x + 9.0 * k, y + 8.0 * k, 10.0 * k, 10.0 * k), 5.0 * k, col(ACCENTO, a));
        for (i, h) in [8.0, 13.0, 6.0].into_iter().enumerate() {
            self.pieno(r(x + (40.0 + 5.5 * i as f32) * k, y + (13.0 - h * 0.5) * k, 3.0 * k, h * k), 1.5 * k, bianco(0.92 * a));
        }
    }

    /// Com'è la pillola adesso e, sotto, cosa le si può far mostrare.
    fn primo_piano(&mut self, x: f32, dx: f32, y: f32, a: f32, vista: (f32, f32)) -> f32 {
        let q = r(x, y, dx - x, 92.0);
        self.pieno(q, 16.0, bianco(0.045 * a));
        let voci = self.fatti.voci.clone();
        let ora = self.fatti.ora.clone();
        // Tante voci: l'anteprima si rimpicciolisce per starci
        let vera = 2.0 * voci::MARGINE + self.car.larghezza(&ora, 15.0, 650) + voci::STACCO + voci.iter().map(|p| voci::larga(&self.car, p, 1.0) + voci::STACCO).sum::<f32>();
        let k = ((dx - x - 24.0) / vera).min(1.2);
        let wo = self.car.larghezza(&ora, 15.0 * k, 650);
        let larghe: Vec<f32> = voci.iter().map(|p| voci::larga(&self.car, p, k)).collect();
        let stacco = voci::STACCO * k;
        let tot = 2.0 * voci::MARGINE * k + wo + larghe.iter().map(|w| w + stacco).sum::<f32>() + if voci.is_empty() { 0.0 } else { stacco };
        let largo = self.insegui(Moto::Larga, tot);
        let cy = y + 46.0;
        let p = r((x + dx - largo) * 0.5, cy - 18.0 * k, largo, 36.0 * k);
        self.pieno(p, 18.0 * k, col([44, 50, 68], a));
        self.contorno(D2D_RECT_F { left: p.left + 0.5, top: p.top + 0.5, right: p.right - 0.5, bottom: p.bottom - 0.5 }, 18.0 * k - 0.5, 1.0, bianco(0.20 * a));
        let mut px = p.left + voci::MARGINE * k;
        self.testo(&ora, r(px, cy - 15.0, wo + 20.0, 30.0), 15.0 * k, 650, Lato::Sx, false, bianco(T1 * a));
        px += wo;
        for (i, (pezzi, w)) in voci.iter().zip(&larghe).enumerate() {
            px += stacco;
            if i == 0 {
                self.pieno(r(px, cy - 9.0, 1.0, 18.0), 0.5, bianco(0.22 * a));
                px += stacco;
            }
            let mut xx = px;
            for (n, z) in pezzi.iter().enumerate() {
                let z = Pezzo { corpo: z.corpo * k, ..z.clone() };
                xx += if n > 0 { z.prima * k } else { 0.0 };
                let w = z.larghezza(&self.car);
                match &z.cosa {
                    voci::Cosa::Icona(nome) => self.icona(nome, xx + w * 0.5, cy, z.corpo, col(z.tinta, z.alfa * a)),
                    voci::Cosa::Anello(q, sett) => {
                        let arco = |(raggio, spesso): (f32, f32), da, a, c| renderer::arco(&self.fabbrica, self.rt(), self.pen(c), &self.tondo, [xx + w * 0.5, cy, raggio, spesso], da, a);
                        for (g, q) in voci::cerchi(w).into_iter().zip([Some(*q), *sett]) {
                            let Some(q) = q else { continue };
                            arco(g, 0.0, 1.0, bianco(0.17 * a));
                            voci::sfumato(q, 1.0, |da, fino, c| arco(g, da, fino, col(c, a)));
                        }
                    }
                    voci::Cosa::Testo(t) => self.testo(t, r(xx, cy - 15.0, w + 20.0, 30.0), z.corpo, 650, Lato::Sx, false, col(z.tinta, z.alfa * a)),
                }
                xx += w;
            }
            px += w;
        }

        let y = y + 104.0;
        let scelte = self.fatti.cfg.in_vista.clone();
        let piena = scelte.len() >= voci::MASSIME;
        self.testo(if piena { tr("Quattro al massimo: togline una per cambiarla") } else { tr("Scegli cosa vedere accanto all'ora, nell'ordine che vuoi") },
            r(x + 4.0, y, dx - x, 24.0), 12.0, 600, Lato::Sx, false, bianco(T2 * a));
        let y = y + 30.0;
        let (alto, vuoto) = (44.0, 8.0);
        let largo = (dx - x - 2.0 * vuoto) / 3.0;
        let possibili = self.fatti.possibili.clone();
        for (i, v) in possibili.iter().enumerate() {
            let z = Zona::Voce(i as u8);
            let q = r(x + (largo + vuoto) * (i % 3) as f32, y + (alto + vuoto) * (i / 3) as f32, largo, alto);
            let posto = scelte.iter().position(|s| s == v);
            let si = self.insegui(Moto::Scelta(*v as u8), posto.is_some() as u8 as f32);
            let su = self.sopra(z);
            let a = a * if piena && posto.is_none() { 0.42 } else { 1.0 };
            self.pieno(q, 13.0, bianco((0.05 + 0.04 * su) * a));
            self.pieno(q, 13.0, col(ACCENTO, 0.17 * si * a));
            self.contorno(D2D_RECT_F { left: q.left + 0.5, top: q.top + 0.5, right: q.right - 0.5, bottom: q.bottom - 0.5 }, 12.5, 1.0, col(ACCENTO, (0.10 + 0.45 * si) * a));
            let cy = q.top + alto * 0.5;
            self.icona(v.icona(), q.left + 22.0, cy, 17.0, col(ACCENTO, (0.60 + 0.35 * si) * a));
            self.testo(v.nome(), r(q.left + 40.0, q.top, largo - 72.0, alto), 12.5, 600, Lato::Sx, false, bianco((T2 + (T1 - T2) * si) * a));
            if let Some(n) = posto {
                let c = q.right - 20.0;
                self.pieno(r(c - 9.5, cy - 9.5, 19.0, 19.0), 9.5, col(ACCENTO, 0.92 * a));
                self.testo(&(n + 1).to_string(), r(c - 10.0, cy - 10.0, 20.0, 20.0), 11.5, 700, Lato::Centro, false, inchiostro(0.95 * a));
            }
            self.anello(z, q, 13.0);
            let (su, giu) = (q.top.max(vista.0), q.bottom.min(vista.1));
            if giu > su && (posto.is_some() || !piena) {
                self.zone.push((D2D_RECT_F { top: su, bottom: giu, ..q }, z));
            }
        }
        y + (alto + vuoto) * possibili.len().div_ceil(3) as f32 + 10.0
    }

    fn intestazione(&self, x: f32, _dx: f32, y: f32, a: f32) -> f32 {
        self.marchio(x + 4.0, y + 9.0, 1.15, a);
        self.testo("Island", r(x + 96.0, y, 300.0, 28.0), 19.0, 650, Lato::Sx, false, bianco(T1 * a));
        self.testo(&tf("Versione {}", &[&env!("CARGO_PKG_VERSION")]), r(x + 96.0, y + 27.0, 300.0, 20.0), 12.5, 450, Lato::Sx, false, bianco(T2 * a));
        y + 66.0
    }

    fn benvenuto(&mut self, gr: &[Gruppo], w: f32, a: f32, sotto: f32) {
        let (x, dx) = (56.0, w - 56.0);
        let y = 34.0 + sotto;
        self.marchio(w * 0.5 - 40.0, y, 1.25, a);
        self.testo(tr("Benvenuto in Island"), r(x, y + 46.0, dx - x, 36.0), 25.0, 650, Lato::Centro, false, bianco(T1 * a));
        self.testo(tr("Tre cose da sapere, poi è tutto tuo."), r(x, y + 82.0, dx - x, 22.0), 13.5, 450, Lato::Centro, false, bianco(T2 * a));
        let (cy, vuoto) = (y + 124.0, 14.0);
        let largo = (dx - x - 2.0 * vuoto) / 3.0;
        for (i, (icona, t, s)) in [
            ("hand-tap", tr("Passaci sopra"), tr("È in alto al centro: il pannello si apre da solo")),
            ("tray-arrow-down", tr("Trascina i file"), tr("Restano lì finché ti servono")),
            ("cursor-click", tr("Tasto destro"), tr("Per impostazioni, nasconderlo o uscire")),
        ].into_iter().enumerate() {
            let q = r(x + (largo + vuoto) * i as f32, cy, largo, 112.0);
            self.pieno(q, 16.0, bianco(0.045 * a));
            self.contorno(q, 16.0, 1.0, bianco(0.055 * a));
            self.icona(icona, q.left + 30.0, cy + 28.0, 22.0, col(ACCENTO, a));
            self.testo(t, r(q.left + 52.0, cy + 16.0, largo - 60.0, 24.0), 14.0, 600, Lato::Sx, false, bianco(T1 * a));
            self.testo(s, r(q.left + 18.0, cy + 54.0, largo - 34.0, 46.0), 12.5, 450, Lato::Sx, true, bianco(T2 * a));
        }
        let fine = self.gruppi(gr, x, dx, cy + 128.0, a, (0.0, 10_000.0));
        let z = Zona::Inizia;
        let h = self.sopra(z);
        let q = r(w * 0.5 - 84.0, fine + 6.0, 168.0, 42.0);
        self.pieno(q, 14.0, col(ACCENTO, (0.88 + 0.12 * h) * a));
        self.testo(tr("Inizia"), q, 14.5, 650, Lato::Centro, false, inchiostro(0.95 * a));
        self.anello(z, q, 14.0);
        self.zone.push((q, z));
    }

    // ── Cosa succede ─────────────────────────────────────────────────────────

    /// Quello che c'è scritto adesso: la pagina scelta o ciò che si è trovato.
    fn pagina_ora(&self) -> Vec<Gruppo> {
        if self.cerca.is_empty() { pagina(self.sez, &self.fatti) } else { cerca(&self.cerca, &self.fatti) }
    }

    fn cerca_cosa(&mut self, nuova: String) {
        // Le righe sono altre: interruttori e segni non devono scivolare da quelle di prima
        self.moti.retain(|k, _| !matches!(k, Moto::Acceso(TROVATE, _) | Moto::Dove(TROVATE, _) | Moto::Quanto(TROVATE, _)));
        if self.cerca.is_empty() != nuova.is_empty() {
            self.entra = 0.0;
        }
        (self.scorso, self.scorri, self.massimo) = (0.0, 0.0, 0.0);
        self.cerca = nuova;
        self.fuoco = Some(Zona::Cerca);
    }

    /// Un carattere scritto. Lo spazio da solo serve a premere quello che è scelto.
    fn scrive(&mut self, c: char) {
        if self.sez == BENVENUTO {
            return;
        }
        let mut t = self.cerca.clone();
        match c {
            '\u{8}' if !t.is_empty() => {
                t.pop();
            }
            ' ' if t.is_empty() || self.fuoco != Some(Zona::Cerca) => return,
            c if !c.is_control() && t.chars().count() < 40 => t.push(c),
            _ => return,
        }
        self.cerca_cosa(t);
    }

    fn vai(&mut self, sez: usize) {
        if !self.cerca.is_empty() {
            self.cerca_cosa(String::new());
            self.fuoco = None;
        }
        if sez != self.sez {
            self.sez = sez;
            (self.scorso, self.scorri, self.massimo, self.entra) = (0.0, 0.0, 0.0, 0.0);
            self.sicuro = None;
            self.contati = None;
            self.raccogli();
        }
    }

    fn riga(&self, i: u8) -> Option<Riga> {
        self.pagina_ora().into_iter().flat_map(|g| g.righe).nth(i as usize)
    }

    /// Un clic, o Invio. Restituisce ciò che va fatto a stato libero.
    fn agisci(&mut self, z: Zona) -> Option<Fai> {
        match z {
            Zona::Cerca => self.fuoco = Some(Zona::Cerca),
            Zona::Pulisci => self.cerca_cosa(String::new()),
            Zona::Sezione(s) => self.vai(s as usize),
            Zona::Inizia => return Some(Fai::Niente),
            Zona::Voce(i) => {
                let v = *self.fatti.possibili.get(i as usize)?;
                crate::cambia_config(&self.data, &self.cmd, |c| voci::cambia(&mut c.in_vista, v));
                self.raccogli();
            }
            Zona::Riga(i, n) => {
                let riga = self.riga(i).filter(|r| r.attiva)?;
                match riga.fai {
                    Fai::Config(f) => {
                        // Questi cambiano anche i ganci scritti per gli agenti
                        let ganci = |c: &AppConfig| (c.chiedono, c.rispondi, c.rispondi_codex, c.rispondi_copilot);
                        let prima = ganci(&self.fatti.cfg);
                        crate::cambia_config(&self.data, &self.cmd, |c| f(c, n as usize));
                        let cfg = self.data.lock().map(|g| g.config.clone()).unwrap_or_default();
                        if ganci(&cfg) != prima {
                            crate::attese::aggiorna_percorsi(&cfg);
                        }
                    }
                    Fai::Voce(v) => crate::cambia_config(&self.data, &self.cmd, |c| voci::cambia(&mut c.in_vista, v)),
                    Fai::Schermo => {
                        let id = quali_schermi(&self.fatti.schermi, "").1.get(n as usize).cloned().unwrap_or_default();
                        crate::cambia_config(&self.data, &self.cmd, |c| c.schermo = id);
                    }
                    Fai::Avvio => {
                        let si = !self.fatti.cfg.autostart;
                        if let Ok(mut g) = self.data.lock() {
                            g.config.autostart = si;
                        }
                        let _ = self.cmd.send(BackendCommand::Avvio(si));
                    }
                    Fai::Collega(n) => {
                        STRUMENTI[n as usize].collega(!self.fatti.terminale.iter().any(|t| *t == (n, Stato::Acceso)), &self.fatti.cfg);
                    }
                    Fai::Agente(n) => {
                        let nuovo = (n as usize).checked_sub(1).and_then(|i| self.fatti.agenti.get(i)).map(|a| a.chiave()).unwrap_or_default();
                        crate::cambia_config(&self.data, &self.cmd, |c| c.agente = nuovo);
                    }
                    Fai::Ripristina if self.sicuro.is_some() => {
                        self.sicuro = None;
                        crate::cambia_config(&self.data, &self.cmd, |c| *c = AppConfig { autostart: c.autostart, ..Default::default() });
                    }
                    Fai::Ripristina => self.sicuro = Some(Instant::now()),
                    Fai::Controlla => aggiorna::controlla_adesso(self.data.clone()),
                    Fai::Aggiorna => aggiorna::installa(self.data.clone()),
                    altro => return Some(altro),
                }
                // Subito qui, senza aspettare l'altra finestra
                if let Ok(g) = self.data.lock() {
                    crate::lingua::imposta(g.config.lingua);
                    crate::lingua::usa_fahrenheit(g.config.fahrenheit);
                }
                self.raccogli();
            }
        }
        None
    }

    /// Dove può fermarsi il fuoco, in ordine.
    fn tappe(&self) -> Vec<Zona> {
        let cercando = !self.cerca.is_empty();
        let mut v = if self.sez == BENVENUTO { vec![] } else if cercando { vec![Zona::Cerca] } else { vec![Zona::Sezione(self.sez as u8)] };
        if self.sez == PRIMO_PIANO && !cercando {
            v.extend((0..self.fatti.possibili.len()).map(|i| Zona::Voce(i as u8)));
        }
        for (i, r) in self.pagina_ora().into_iter().flat_map(|g| g.righe).enumerate() {
            if r.attiva && !matches!(r.fai, Fai::Niente) {
                v.push(Zona::Riga(i as u8, 0));
            }
        }
        if self.sez == BENVENUTO {
            v.push(Zona::Inizia);
        }
        v
    }

    fn tasto(&mut self, k: VIRTUAL_KEY, indietro: bool) -> Option<Fai> {
        let sposta = |se: &mut Self, passo: i32| {
            let v = se.tappe();
            let base = |z: Zona| if let Zona::Riga(i, _) = z { Zona::Riga(i, 0) } else { z };
            let i = se.fuoco.and_then(|f| v.iter().position(|z| *z == base(f)));
            let n = v.len() as i32;
            // Dalla casella vuota si va alla pagina
            se.fuoco = Some(v[i.map_or(if passo > 0 { 0 } else { n - 1 }, |i| (i as i32 + passo).rem_euclid(n)) as usize]);
            if let Some(Zona::Riga(i, _)) = se.fuoco {
                if let Some((_, su, giu)) = se.posti.iter().find(|p| p.0 == i).copied() {
                    let alto = ALTA - TESTATA - 20.0;
                    se.scorri = se.scorri.clamp((giu - alto).max(0.0), su.max((giu - alto).max(0.0)));
                }
            }
        };
        match (k, self.fuoco) {
            (VK_TAB, _) => sposta(self, if indietro { -1 } else { 1 }),
            (VK_DOWN | VK_UP, Some(Zona::Sezione(s))) => {
                let n = (s as i32 + if k == VK_DOWN { 1 } else { -1 }).rem_euclid(SEZIONI as i32);
                self.vai(n as usize);
                self.fuoco = Some(Zona::Sezione(n as u8));
            }
            (VK_DOWN, _) => sposta(self, 1),
            (VK_UP, _) => sposta(self, -1),
            (VK_LEFT | VK_RIGHT, Some(Zona::Riga(i, _))) => {
                let avanti = k == VK_RIGHT;
                let n = match self.riga(i)?.ctrl {
                    Ctrl::Scelta(v, s) => if avanti { (s + 1).min(v.len() - 1) } else { s.saturating_sub(1).min(v.len() - 1) },
                    Ctrl::Passi(_) => avanti as usize,
                    Ctrl::Cursore(v) => if avanti { tacca(v) + 1 } else { tacca(v).saturating_sub(1) },
                    Ctrl::Interruttore(si) if si != avanti => 0,
                    _ => return None,
                };
                return self.agisci(Zona::Riga(i, n as u8));
            }
            (VK_RETURN | VK_SPACE, Some(z)) => {
                // Su una scelta passa alla prossima
                if let Zona::Riga(i, _) = z {
                    match self.riga(i)?.ctrl {
                        Ctrl::Scelta(v, s) => return self.agisci(Zona::Riga(i, ((s + 1) % v.len()) as u8)),
                        Ctrl::Passi(_) => return self.agisci(Zona::Riga(i, 1)),
                        _ => {}
                    }
                }
                return self.agisci(z);
            }
            _ => {}
        }
        None
    }

    /// Mentre si trascina una barra: la porta sotto al mouse.
    fn trascina(&mut self, x: f32) {
        let Some((i, x0, w)) = self.tira.and_then(|i| self.piste.iter().find(|p| p.0 == i).copied()) else { return };
        let n = ((x - x0) / w * (TACCHE - 1) as f32).round().clamp(0.0, (TACCHE - 1) as f32) as usize;
        if self.riga(i).is_some_and(|r| matches!(r.ctrl, Ctrl::Cursore(v) if tacca(v) != n)) {
            self.agisci(Zona::Riga(i, n as u8));
            self.ultimo = Instant::now();
            self.ridisegna();
        }
    }

    fn trova(&self, x: f32, y: f32) -> Option<Zona> {
        self.zone.iter().rev().find(|(q, _)| x >= q.left && x < q.right && y >= q.top && y < q.bottom).map(|z| z.1)
    }

    fn ridisegna(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn dipingi(&mut self) {
        let mut q = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut q);
            let _ = ValidateRect(self.hwnd, None);
        }
        let (w, h) = ((q.right - q.left).max(1) as u32, (q.bottom - q.top).max(1) as u32);
        if self.rt.is_none() {
            let p = D2D1_RENDER_TARGET_PROPERTIES { dpiX: self.dpi, dpiY: self.dpi, ..Default::default() };
            let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: self.hwnd, pixelSize: D2D_SIZE_U { width: w, height: h }, ..Default::default() };
            let Some(rt) = (unsafe { self.fabbrica.CreateHwndRenderTarget(&p, &hp) }).ok().and_then(|r| r.cast().ok()) else { return };
            self.collega(rt);
        }
        let s = self.dpi / 96.0;
        unsafe { self.rt().BeginDraw() };
        self.disegna(w as f32 / s, h as f32 / s);
        if let Err(e) = unsafe { self.rt().EndDraw(None, None) } {
            if e.code() == D2DERR_RECREATE_TARGET {
                (self.rt, self.pen) = (None, None);
                self.muove = true;
            }
        }
        if self.muove {
            self.ridisegna();
        }
    }

    fn collega(&mut self, rt: ID2D1RenderTarget) {
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.pen = rt.CreateSolidColorBrush(&bianco(1.0), None).ok();
        }
        self.loghi.borrow_mut().clear();
        self.rt = Some(rt);
    }
}

// ── Windows ──────────────────────────────────────────────────────────────────

/// Mostra le impostazioni, o porta davanti la finestra se c'è già.
pub fn apri(data: SharedData, cmd: Sender<BackendCommand>, pagina: usize) {
    let h = HWND(FINESTRA.load(Ordering::Relaxed) as *mut _);
    if !h.0.is_null() {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            if pagina == INFORMAZIONI {
                let _ = PostMessageW(h, WM_PAGINA, WPARAM(pagina), LPARAM(0));
            }
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    if APERTA.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        let _com = crate::Com::nuovo(COINIT_APARTMENTTHREADED);
        // Se si rompe qualcosa la finestra si potrà comunque riaprire
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            if let Ok(f) = Fin::new(data, cmd, pagina) {
                let _ = esegui(f);
            }
        }));
        FIN.with(|c| c.take());
        FINESTRA.store(0, Ordering::Relaxed);
        APERTA.store(false, Ordering::Relaxed);
    });
}

/// Il programma sta per uscire.
pub fn chiudi() {
    let h = FINESTRA.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn esegui(f: Fin) -> windows::core::Result<()> {
    let inst = GetModuleHandleW(None)?;
    let classe = w!("IslandNotchSettings");
    // Quella grande del programma: Windows la rimpicciolisce per la barra del titolo
    let icona = LoadIconW(inst, PCWSTR(1 as *const u16)).unwrap_or_default();
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: inst.into(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hIcon: icona,
        hbrBackground: HBRUSH::default(),
        lpszClassName: classe,
        ..Default::default()
    });
    // Al centro dello schermo del notch, mai più alta dello spazio che c'è
    let dpi = crate::schermi::dpi_attuale();
    let s = dpi as f32 / 96.0;
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(crate::schermi::attuale(), &mut mi);
    let a = mi.rcWork;
    let stile = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let mut q = RECT { left: 0, top: 0, right: (LARGA * s) as i32, bottom: (ALTA * s) as i32 };
    let _ = AdjustWindowRectExForDpi(&mut q, stile, false, WINDOW_EX_STYLE(0), dpi);
    let (w, h) = ((q.right - q.left).min(a.right - a.left), (q.bottom - q.top).min(a.bottom - a.top));
    let benvenuto = f.sez == BENVENUTO;
    let titolo = if benvenuto { "Island".into() } else { format!("Island · {}", tr("Impostazioni")) };
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0), classe, &HSTRING::from(titolo), stile,
        (a.left + a.right - w) / 2, (a.top + a.bottom - h) / 2, w, h, None, None, inst, None,
    )?;
    let scura: i32 = 1;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &scura as *const _ as *const _, 4);
    let tinta = COLORREF(FONDO[0] as u32 | (FONDO[1] as u32) << 8 | (FONDO[2] as u32) << 16);
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &tinta as *const _ as *const _, 4);
    let vera = GetDpiForWindow(hwnd).max(96);
    FIN.with(|c| *c.borrow_mut() = Some(Fin { hwnd, dpi: vera as f32, ..f }));
    FINESTRA.store(hwnd.0 as isize, Ordering::Relaxed);
    SetTimer(hwnd, OGNI_SECONDO, 1000, None);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = UpdateWindow(hwnd);
    let _ = SetForegroundWindow(hwnd);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Ok(())
}

/// Le cose che aprono altre finestre si fanno a stato libero.
unsafe fn esterno(hwnd: HWND, f: Option<Fai>) {
    match f {
        Some(Fai::Citta) => crate::luogo::chiedi(),
        Some(Fai::Cartella) => {
            if let Some(d) = cartella() {
                crate::monitors::shell_open(&d.to_string_lossy());
            }
        }
        Some(Fai::Licenze) => {
            if let Some(p) = scrivi_licenze() {
                crate::monitors::shell_open(&p.to_string_lossy());
            }
        }
        Some(Fai::Novita) => {
            let v = con(|f| f.fatti.novita.uscita.as_ref().map(|u| u.versione.clone())).flatten();
            crate::monitors::shell_open(&aggiorna::pagina(v.as_deref().unwrap_or(env!("CARGO_PKG_VERSION"))));
        }
        // "Inizia"
        Some(Fai::Niente) => {
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

fn cartella() -> Option<std::path::PathBuf> {
    crate::pacchetto::dati()
}

fn scrivi_licenze() -> Option<std::path::PathBuf> {
    let p = cartella()?.join("licenses.txt");
    let s = [
        include_str!("../risorse/Crediti-LICENZA.txt"),
        include_str!("../risorse/Inter-LICENZA.txt"),
        include_str!("../risorse/Phosphor-LICENZA.txt"),
        include_str!("../risorse/Loghi-LICENZA.txt"),
        include_str!("../risorse/Librerie-LICENZA.txt"),
    ]
    .join("\n\n----------\n\n");
    std::fs::write(&p, s).ok()?;
    Some(p)
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let punto = || {
        let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
        ((lp.0 & 0xFFFF) as i16 as f32 / s, ((lp.0 >> 16) & 0xFFFF) as i16 as f32 / s)
    };
    match m {
        WM_PAINT => {
            if con(|f| f.dipingi()).is_none() {
                let _ = ValidateRect(h, None);
            }
            LRESULT(0)
        }
        // Scuro da subito: a schermo spento Direct2D non disegna, e la finestra resterebbe bianca
        WM_ERASEBKGND => {
            let mut q = RECT::default();
            let _ = GetClientRect(h, &mut q);
            let p = CreateSolidBrush(COLORREF(FONDO[0] as u32 | (FONDO[1] as u32) << 8 | (FONDO[2] as u32) << 16));
            FillRect(HDC(wp.0 as *mut _), &q, p);
            let _ = DeleteObject(p);
            LRESULT(1)
        }
        WM_SIZE => {
            con(|f| {
                (f.rt, f.pen) = (None, None);
                f.ridisegna();
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let q = *(lp.0 as *const RECT);
            con(|f| f.dpi = (wp.0 & 0xFFFF) as f32);
            let _ = SetWindowPos(h, None, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE);
            con(|f| {
                (f.rt, f.pen) = (None, None);
                f.ridisegna();
            });
            LRESULT(0)
        }
        WM_TIMER => {
            con(|f| {
                let mut cambiato = f.raccogli();
                if f.sez == PRESTAZIONI {
                    f.misura_consumo();
                    cambiato = true;
                }
                if cambiato {
                    f.ridisegna();
                }
            });
            LRESULT(0)
        }
        WM_PAGINA => {
            con(|f| {
                f.vai(wp.0.min(INFORMAZIONI));
                f.ultimo = Instant::now();
                f.ridisegna();
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            let (x, y) = punto();
            con(|f| {
                f.trascina(x);
                let z = f.trova(x, y);
                if z != f.sopra {
                    f.sopra = z;
                    f.ultimo = Instant::now();
                    f.ridisegna();
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            con(|f| {
                f.sopra = None;
                f.ridisegna();
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = punto();
            con(|f| {
                f.premuta = f.trova(x, y);
                f.fuoco = None;
                f.tira = f.premuta.and_then(|z| if let Zona::Riga(i, _) = z { f.piste.iter().find(|p| p.0 == i).map(|p| p.0) } else { None });
                f.trascina(x);
            });
            SetCapture(h);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = punto();
            let fai = con(|f| {
                let z = f.trova(x, y);
                let p = f.premuta.take();
                let tirava = f.tira.take().is_some();
                let r = if !tirava && z.is_some() && z == p { f.agisci(z.unwrap()) } else { None };
                f.ultimo = Instant::now();
                f.ridisegna();
                r
            });
            esterno(h, fai.flatten());
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let d = (wp.0 >> 16) as i16 as f32 / 120.0;
            con(|f| {
                f.scorri = (f.scorri - d * 72.0).clamp(0.0, f.massimo);
                f.ultimo = Instant::now();
                f.ridisegna();
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wp.0 == VK_ESCAPE.0 as usize {
                // Prima svuota la ricerca, poi chiude
                let cercava = con(|f| {
                    let si = !f.cerca.is_empty();
                    if si {
                        f.cerca_cosa(String::new());
                        f.ultimo = Instant::now();
                        f.ridisegna();
                    }
                    si
                });
                if cercava != Some(true) {
                    let _ = DestroyWindow(h);
                }
                return LRESULT(0);
            }
            let indietro = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let fai = con(|f| {
                let r = f.tasto(VIRTUAL_KEY(wp.0 as u16), indietro);
                f.ultimo = Instant::now();
                f.ridisegna();
                r
            });
            esterno(h, fai.flatten());
            LRESULT(0)
        }
        WM_CHAR => {
            // Ctrl+F arriva come carattere 6
            if let Some(c) = char::from_u32(wp.0 as u32) {
                con(|f| {
                    if c == '\u{6}' && f.sez != BENVENUTO {
                        f.fuoco = Some(Zona::Cerca);
                    } else {
                        f.scrive(c);
                    }
                    f.ultimo = Instant::now();
                    f.ridisegna();
                });
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Per il banco di prova: una pagina disegnata senza aprire finestre. Restituisce i pixel BGRA.
#[cfg(feature = "banco")]
pub fn foto(data: SharedData, sez: usize, scala: f32) -> (Vec<u8>, u32, u32) {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let (w, h) = ((LARGA * scala) as u32, (ALTA * scala) as u32);
    let (cmd, _r) = std::sync::mpsc::channel();
    unsafe {
        let _com = crate::Com::nuovo(COINIT_APARTMENTTHREADED);
        let mut f = Fin::new(data, cmd, GENERALE).unwrap();
        (f.sez, f.dpi) = (sez, 96.0 * scala);
        if let Ok(t) = std::env::var("CERCA") {
            f.cerca_cosa(t);
            f.entra = 1.0;
        }
        f.fatti.citta = Some("Milano".into());
        f.fatti.terminale = (0..4).map(|i| (i, if i < 2 { Stato::Acceso } else { Stato::Spento })).collect();
        f.fatti.consumo = Some((0.3, 61.0));
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let b = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).unwrap();
        let p = D2D1_RENDER_TARGET_PROPERTIES { dpiX: f.dpi, dpiY: f.dpi, ..Default::default() };
        f.collega(f.fabbrica.CreateWicBitmapRenderTarget(&b, &p).unwrap());
        // Due volte: la prima misura quanto è lunga la pagina
        for _ in 0..2 {
            f.rt().BeginDraw();
            f.disegna(LARGA, ALTA);
            f.rt().EndDraw(None, None).unwrap();
            // FONDO=1 fotografa la fine della pagina
            if std::env::var_os("FONDO").is_some() {
                (f.scorri, f.scorso) = (f.massimo, f.massimo);
            }
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        b.CopyPixels(std::ptr::null(), w * 4, &mut px).unwrap();
        (px, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fin() -> Fin {
        let (tx, _rx) = std::sync::mpsc::channel();
        Fin::new(Default::default(), tx, GENERALE).unwrap()
    }

    /// Ogni interruttore cambia davvero la propria voce, e due clic la riportano com'era.
    #[test]
    fn ogni_riga_fa_qualcosa() {
        let base = AppConfig { t3: true, ..Default::default() };
        let agente = crate::agenti::Agente { nome: "Claude".into(), gruppo: String::new(), istanza: String::new(), letto: 0, limiti: vec![] };
        let f = Fatti { cfg: base.clone(), agenti: vec![agente], gpu: true, temp_cpu: true, t3: true, batteria: true, terminale: (0..STRUMENTI.len() as u8).map(|i| (i, Stato::Acceso)).collect(), antigravity: true, ..Default::default() };
        let mut viste = 0;
        for sez in 0..SEZIONI {
            for riga in pagina(sez, &f).into_iter().flat_map(|g| g.righe) {
                assert!(crate::icone::glifo(riga.icona).is_some() || crate::loghi::pixel(riga.icona).is_some(), "{}", riga.icona);
                let Fai::Config(cambia) = riga.fai else { continue };
                viste += 1;
                let mut c = base.clone();
                match riga.ctrl {
                    Ctrl::Interruttore(_) => {
                        cambia(&mut c, 0);
                        assert_ne!(c, base, "{} non fa niente", riga.titolo);
                        cambia(&mut c, 0);
                        assert_eq!(c, base, "{} non torna indietro", riga.titolo);
                    }
                    Ctrl::Scelta(nomi, scelta) => {
                        for i in 0..nomi.len() {
                            cambia(&mut c, i);
                            assert_eq!(c == base, i == scelta, "{}: {}", riga.titolo, nomi[i]);
                        }
                    }
                    Ctrl::Cursore(v) => {
                        cambia(&mut c, tacca(v));
                        assert_eq!(c, base);
                        cambia(&mut c, 0);
                        assert_ne!(c, base);
                    }
                    Ctrl::Passi(_) => {
                        cambia(&mut c, 1);
                        assert_ne!(c, base);
                    }
                    _ => panic!("comando inatteso"),
                }
            }
        }
        assert!(viste >= 30, "{viste}");
    }

    #[test]
    fn le_dimensioni_si_trascinano() {
        assert_eq!([percento(0), percento(4), percento(14), percento(99)], [80, 100, 150, 150]);
        assert!((0..TACCHE).all(|i| tacca(percento(i)) == i));
        // Arriva da una versione con altre misure: la tacca più vicina
        assert_eq!([tacca(115), tacca(118), tacca(10)], [7, 8, 0]);
        let mut f = fin();
        f.vai(1);
        f.piste = vec![(2, 100.0, 140.0), (3, 100.0, 140.0)];
        f.tira = Some(3);
        f.trascina(500.0);
        f.tira = Some(2);
        f.trascina(142.0);
        let c = f.data.lock().unwrap().config.clone();
        assert_eq!((c.scala_pillola, c.scala), (100, 150));
        f.trascina(100.0);
        assert_eq!(f.data.lock().unwrap().config.scala_pillola, 80);
    }

    #[test]
    fn lo_schermo_si_sceglie_solo_se_ce_n_e_piu_di_uno() {
        let veri = schermi::tutti();
        let mut f = Fatti { schermi: veri[..1].to_vec(), ..Default::default() };
        assert!(schermo(&f).is_none());
        f.schermi.push(veri[0].clone());
        f.schermi[1].id = "b".into();
        let (nomi, id, scelto) = quali_schermi(&f.schermi, "b");
        assert_eq!((nomi.len(), id[1].as_str(), id[2].as_str(), scelto), (3, "b", schermi::MOUSE, 1));
        assert_eq!(quali_schermi(&f.schermi, "staccato").2, 0);
        assert!(schermo(&f).is_some_and(|r| matches!(r.ctrl, Ctrl::Scelta(_, 0))));
    }

    #[test]
    fn le_soglie_vanno_di_cinque_in_cinque() {
        assert_eq!([soglia(60, false), soglia(0, false), soglia(0, true), soglia(85, true), soglia(100, true)], [0, 0, 60, 90, 100]);
    }

    #[test]
    fn si_usa_anche_con_la_tastiera() {
        let _g = crate::lingua::prova(Lingua::English);
        let mut f = fin();
        f.tasto(VK_TAB, false);
        assert_eq!(f.fuoco, Some(Zona::Sezione(0)));
        f.tasto(VK_DOWN, false);
        assert_eq!(f.sez, 1);
        f.tasto(VK_TAB, false);
        // Forma: dalla pillola al notch, e oltre l'ultima non si va
        f.tasto(VK_RIGHT, false);
        f.tasto(VK_RIGHT, false);
        assert_eq!(f.data.lock().unwrap().config.style, NotchStyle::BezelNotch);
        f.tasto(VK_LEFT, false);
        assert_eq!(f.data.lock().unwrap().config.style, NotchStyle::FloatingPill);
        f.tasto(VK_TAB, true);
        f.tasto(VK_TAB, true);
        assert_eq!(f.fuoco, Some(Zona::Riga(4, 0)), "all'indietro si riparte dal fondo");
        f.tasto(VK_SPACE, false);
        assert!(f.data.lock().unwrap().config.capturable);
    }

    #[test]
    fn si_cerca_scrivendo() {
        let _g = crate::lingua::prova(Lingua::Italiano);
        let mut f = fin();
        // Ogni scelta rimette la lingua delle impostazioni: in automatico sarebbe quella del PC
        f.data.lock().unwrap().config.lingua = Lingua::Italiano;
        let titoli = |f: &Fin| f.pagina_ora().into_iter().flat_map(|g| g.righe).map(|r| r.titolo.into_owned()).collect::<Vec<_>>();
        "LUMINOSITA".chars().for_each(|c| f.scrive(c));
        assert_eq!((titoli(&f), f.fuoco), (vec!["Seconda barra del Centro".to_string()], Some(Zona::Cerca)), "senza accento e in maiuscolo");
        // La riga trovata è quella vera
        f.agisci(Zona::Riga(0, 1));
        assert!(f.data.lock().unwrap().config.luminosita);
        // Lo spazio scrive nella casella; su una riga la preme
        f.cerca_cosa(String::new());
        "copia testo".chars().for_each(|c| f.scrive(c));
        assert_eq!(f.cerca, "copia testo");
        let i = titoli(&f).iter().position(|t| t == "Copia testo dallo schermo").unwrap() as u8;
        f.fuoco = Some(Zona::Riga(i, 0));
        f.scrive(' ');
        assert_eq!(f.cerca, "copia testo");
        f.tasto(VK_SPACE, false);
        assert!(!f.data.lock().unwrap().config.testo);
        // Le voci della pillola si trovano anche se nella loro pagina non sono righe
        f.cerca_cosa("rete pillola".into());
        assert_eq!(titoli(&f).len(), 1);
        f.agisci(Zona::Riga(0, 0));
        assert!(f.data.lock().unwrap().config.in_vista.contains(&Voce::Rete));
        f.cerca_cosa("zzz".into());
        assert!(titoli(&f).is_empty() && f.tappe() == [Zona::Cerca]);
        f.tasto(VK_TAB, false);
        "\u{8}\u{8}\u{8}\u{8}".chars().for_each(|c| f.scrive(c));
        assert!(f.cerca.is_empty());
        // Scegliere una pagina chiude la ricerca
        f.scrive('a');
        f.agisci(Zona::Sezione(0));
        assert!(f.cerca.is_empty() && f.sez == 0);
        f.vai(BENVENUTO);
        f.scrive('a');
        assert!(f.cerca.is_empty(), "nel benvenuto non c'è la casella");
    }

    #[test]
    fn essenziale_e_completo_non_buttano_le_scelte() {
        let mut c = AppConfig { scala: 120, allarme_gpu: 70, ..Default::default() };
        assert_eq!(c.livello(), 1);
        c.cambia_livello(0);
        assert!(c.livello() == 0 && c.schede.media && !c.schede.timer && !c.appunti);
        assert_eq!((c.scala, c.allarme_gpu, c.in_vista.len()), (120, 70, 3), "il resto non si tocca");
        c.schede.timer = true;
        c.avvisa.batteria = true;
        assert_eq!(c.livello(), 2);
        let mie = c.clone();
        c.cambia_livello(1);
        assert!(c.livello() == 1 && c.appunti && c.avvisa.batteria);
        c.cambia_livello(2);
        assert_eq!((c.schede, c.bolla, c.avvisa, c.appunti), (mie.schede, mie.bolla, mie.avvisa, mie.appunti));
        c.cambia_livello(2);
        assert_eq!(c.livello(), 2);
    }

    #[test]
    fn si_sceglie_cosa_tenere_in_primo_piano() {
        let mut f = fin();
        f.vai(PRIMO_PIANO);
        let i = f.fatti.possibili.iter().position(|v| *v == Voce::Rete).unwrap() as u8;
        assert!(!f.fatti.possibili.contains(&Voce::Batteria), "senza batteria non si propone");
        f.agisci(Zona::Voce(i));
        assert_eq!(f.data.lock().unwrap().config.in_vista, [Voce::Gpu, Voce::Cpu, Voce::Meteo, Voce::Rete]);
        f.agisci(Zona::Voce(i));
        assert_eq!(f.data.lock().unwrap().config.in_vista.len(), 3);
        assert!(f.tappe().contains(&Zona::Voce(i)));
    }

    #[test]
    fn si_sceglie_quale_agente() {
        let mut f = fin();
        let a = |g: &str| crate::agenti::Agente { nome: "Antigravity".into(), gruppo: g.into(), istanza: String::new(), letto: 0, limiti: vec![] };
        {
            let mut d = f.data.lock().unwrap();
            d.agenti = vec![a("Claude + GPT"), a("Gemini")];
            d.config.in_vista = vec![Voce::Agente];
        }
        f.vai(PRIMO_PIANO);
        f.raccogli();
        let accese = |f: &Fin| pagina(PRIMO_PIANO, &f.fatti).into_iter().flat_map(|g| g.righe).map(|r| matches!(r.ctrl, Ctrl::Spunta(true))).take(3).collect::<Vec<_>>();
        assert_eq!(accese(&f), [true, false, false]);
        f.agisci(Zona::Riga(2, 0));
        assert_eq!(f.data.lock().unwrap().config.agente, "Antigravity · Gemini");
        assert_eq!(accese(&f), [false, false, true]);
        f.agisci(Zona::Riga(0, 0));
        assert_eq!(accese(&f), [true, false, false]);
    }

    #[test]
    fn il_ripristino_chiede_conferma() {
        let mut f = fin();
        f.data.lock().unwrap().config.scala = 130;
        f.vai(INFORMAZIONI);
        let i = pagina(INFORMAZIONI, &f.fatti).into_iter().flat_map(|g| g.righe).position(|r| matches!(r.fai, Fai::Ripristina)).unwrap() as u8;
        f.agisci(Zona::Riga(i, 0));
        assert_eq!(f.data.lock().unwrap().config.scala, 130);
        f.agisci(Zona::Riga(i, 0));
        assert_eq!(f.data.lock().unwrap().config.scala, 100);
    }
}
