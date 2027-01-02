use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::lingua::Lingua;
use crate::voci::{Voce, MASSIME};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ActiveTab {
    #[default]
    ControlCenter, // "Centro"
    Casa,          // la prima: le voci scelte per la pillola, in grande
    Media,         // "Media"
    Monitor,       // "Sistema"
    Timer,         // "Timer"
    File,          // "Ripiano"
    Appunti,
    Agenti, // quanto resta agli agenti IA
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum NotchStyle {
    #[default]
    BezelNotch, // Attached at y=0 with concave top-bezel ears
    FloatingPill, // Floating Dynamic Island capsule at y=+7 DIPs
}

/// Glass material preset. `Crystal` = clear bright refractive liquid glass (default);
/// `Smoked` = translucent smoked obsidian glass matching the dark Smooth taskbar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum GlassTheme {
    #[default]
    Crystal,
    Smoked,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub style: NotchStyle,
    pub glass_theme: GlassTheme,
    pub pinned: bool,
    pub autostart: bool,
    pub hide_in_fullscreen: bool,
    /// Nascosto dietro a un video lo si chiama portando il mouse in alto al centro. Nei giochi no: lì il bordo serve al gioco
    pub chiama_dal_bordo: bool,
    /// Vale solo a schermo intero, dove col mouse spesso non ci si arriva. 0 = nessuna, poi l'indice in `scorciatoia::SCELTE`
    pub scorciatoia_intero: u8,
    /// When true the notch window is NOT excluded from screen capture (screenshots/OBS can see it);
    /// the live desktop backdrop then also sees the notch itself (slight self-reflection).
    pub capturable: bool,
    /// Attività dal vivo: brano nuovo, cuffie, controller, chiavette, download, microfono...
    pub avvisi: bool,
    /// Conversazioni di T3 Code
    pub t3: bool,
    pub appunti: bool,
    /// Riepilogo quando si chiude un gioco
    pub partite: bool,
    /// Gradi oltre i quali avvisare; 0 = spento
    pub allarme_gpu: i32,
    pub allarme_cpu: i32,
    pub lingua: Lingua,
    pub ore12: bool,
    pub fahrenheit: bool,
    /// Si apre solo con un clic invece che passandoci sopra
    pub apri_con_clic: bool,
    /// 0 = nessuna, poi l'indice in `scorciatoia::SCELTE`
    pub scorciatoia: u8,
    /// Dimensione del pannello, in percentuale
    pub scala: u32,
    /// Quella della pillola; 0 = come il pannello, per chi arriva da una versione in cui era una sola
    #[serde(default)]
    pub scala_pillola: u32,
    /// Vedi `schermi`
    pub schermo: String,
    /// Cosa mostra la pillola accanto all'ora, in quest'ordine
    pub in_vista: Vec<Voce>,
    /// Quale agente IA in primo piano; vuoto = quello più usato
    pub agente: String,
    /// Le quote si contano come in T3 Code: quanto resta. Se no, quanto si è usato
    pub quota_rimasta: bool,
    /// Mentre suona qualcosa la pillola mostra il brano
    pub musica_davanti: bool,
    /// Testi delle canzoni, cercati online
    pub parole: bool,
    pub bolla: Bolla,
    /// Nel Centro la barra della luminosità al posto di quella del microfono
    pub luminosita: bool,
    /// Schede in vista, nell'ordine del pannello dopo il Centro
    pub schede: Schede,
    /// Banner delle notifiche di Windows
    pub banner: bool,
    pub durata: Durata,
    pub avvisa: Avvisa,
    pub prestazioni: Prestazioni,
    /// Il vetro mostra lo schermo che c'è dietro
    pub vetro_vivo: bool,
    /// Avvisa quando Antigravity aspetta nel terminale
    pub antigravity: bool,
    pub animazioni: bool,
    /// Cerca una versione nuova una volta al giorno
    pub aggiornamenti: bool,
    /// L'ultima versione già annunciata
    pub annunciata: String,
    /// Sotto a chi aspetta si legge cosa chiede
    pub chiedono: bool,
    /// E gli si può rispondere da lì
    pub rispondi: bool,
    /// Anche a Codex, che intanto non mostra la sua finestra: per questo va acceso apposta
    pub rispondi_codex: bool,
    /// Anche a Copilot CLI, che intanto non mostra la sua richiesta: pure questo va acceso apposta
    pub rispondi_copilot: bool,
    /// Copiare il testo da una zona dello schermo
    pub testo: bool,
    /// 0 = nessuna, poi l'indice in `scorciatoia::PER_IL_TESTO`
    pub scorciatoia_testo: u8,
    /// 0 = nessuna, poi l'indice in `scorciatoia::PER_LE_NOTIFICHE`
    pub scorciatoia_notifiche: u8,
    /// 0 = nessuna, poi l'indice in `scorciatoia::PER_IL_MICROFONO`
    pub scorciatoia_microfono: u8,
    /// 0 = nessuna, poi l'indice in `scorciatoia::PER_CHI_ASPETTA`
    pub scorciatoia_aspetta: u8,
    /// Cosa si vedeva prima di passare a Essenziale o Completo, per poterci tornare
    pub mie: Option<Insieme>,
}

/// Quello che si vede, tutto insieme: schede, avvisi e bolla. Aspetto, lingua, agenti e soglie non c'entrano.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Insieme {
    pub schede: Schede,
    pub bolla: Bolla,
    pub avvisi: bool,
    pub avvisa: Avvisa,
    pub appunti: bool,
    pub partite: bool,
    pub testo: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Schede {
    /// Le voci della pillola in grande; se c'è, il pannello si apre sempre da qui
    pub casa: bool,
    pub media: bool,
    pub sistema: bool,
    pub timer: bool,
    pub ripiano: bool,
    /// C'è solo se T3 Code è installato
    pub agenti: bool,
}

impl Default for Schede {
    fn default() -> Self {
        Self { casa: true, media: true, sistema: true, timer: true, ripiano: true, agenti: true }
    }
}

/// Cosa può comparire nelle bolle accanto alla pillola.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Bolla {
    pub timer: bool,
    pub notifiche: bool,
    pub t3: bool,
    /// Gli agenti che hanno finito, finché non se ne apre la chat
    pub finiti: bool,
    pub ripiano: bool,
    /// I download, finché crescono
    pub scarichi: bool,
}

impl Default for Bolla {
    fn default() -> Self {
        Self { timer: true, notifiche: true, t3: true, finiti: true, ripiano: true, scarichi: true }
    }
}

/// Quali attività dal vivo mostrare.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Avvisa {
    pub brani: bool,
    pub dispositivi: bool,
    pub scaricati: bool,
    pub tasti: bool,
    pub privacy: bool,
    pub schermate: bool,
    pub saluto: bool,
    pub agenti: bool,
    /// Il bordo si illumina finché un agente aspetta una risposta
    pub attesa: bool,
    /// Solo portatili
    pub batteria: bool,
}

impl Default for Avvisa {
    fn default() -> Self {
        Self { brani: true, dispositivi: true, scaricati: true, tasti: true, privacy: true, schermate: true, saluto: true, agenti: true, attesa: true, batteria: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Durata {
    Breve,
    #[default]
    Normale,
    Lunga,
}

impl Durata {
    pub fn fattore(self) -> f32 {
        match self {
            Durata::Breve => 0.65,
            Durata::Normale => 1.0,
            Durata::Lunga => 1.8,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Prestazioni {
    /// Solo portatili: risparmia quando è a batteria
    Auto,
    #[default]
    Fluida,
    Risparmio,
}

impl AppConfig {
    /// La scheda si può aprire? Il Centro c'è sempre.
    pub fn mostra(&self, s: ActiveTab) -> bool {
        match s {
            ActiveTab::Casa => self.schede.casa,
            ActiveTab::Media => self.schede.media,
            ActiveTab::Monitor => self.schede.sistema,
            ActiveTab::Timer => self.schede.timer,
            ActiveTab::File => self.schede.ripiano,
            ActiveTab::Appunti => self.appunti,
            ActiveTab::Agenti => self.schede.agenti,
            ActiveTab::ControlCenter => true,
        }
    }

    fn insieme(&self) -> Insieme {
        Insieme { schede: self.schede, bolla: self.bolla, avvisi: self.avvisi, avvisa: self.avvisa, appunti: self.appunti, partite: self.partite, testo: self.testo }
    }

    fn metti(&mut self, i: Insieme) {
        (self.schede, self.bolla, self.avvisi, self.avvisa) = (i.schede, i.bolla, i.avvisi, i.avvisa);
        (self.appunti, self.partite, self.testo) = (i.appunti, i.partite, i.testo);
    }

    /// 0 = essenziale, 1 = completo. La batteria e la luce di chi aspetta restano come sono: hanno a che fare col PC e con gli agenti.
    fn pronto(&self, livello: usize) -> Insieme {
        let suoi = Avvisa { batteria: self.avvisa.batteria, attesa: self.avvisa.attesa, ..Default::default() };
        let tutto = Insieme { schede: Schede::default(), bolla: Bolla::default(), avvisi: true, avvisa: suoi, appunti: true, partite: true, testo: true };
        if livello == 1 {
            return tutto;
        }
        Insieme {
            schede: Schede { casa: true, media: true, sistema: false, timer: false, ripiano: false, agenti: false },
            bolla: Bolla { ripiano: false, ..tutto.bolla },
            avvisa: Avvisa { brani: false, scaricati: false, tasti: false, schermate: false, saluto: false, ..suoi },
            appunti: false,
            partite: false,
            testo: false,
            ..tutto
        }
    }

    /// 0 = essenziale, 1 = completo, 2 = scelto voce per voce.
    pub fn livello(&self) -> usize {
        (0..2).find(|l| self.pronto(*l) == self.insieme()).unwrap_or(2)
    }

    /// Le scelte fatte a mano non si buttano: si ritrovano scegliendo 2.
    pub fn cambia_livello(&mut self, a: usize) {
        let ora = self.livello();
        if a == ora {
            return;
        }
        if ora == 2 {
            self.mie = Some(self.insieme());
        }
        if let Some(i) = if a < 2 { Some(self.pronto(a)) } else { self.mie } {
            self.metti(i);
        }
    }

    /// Valori scritti a mano nel file: si riportano dentro i limiti.
    pub fn sistema_valori(&mut self) {
        self.scala = self.scala.clamp(80, 150);
        self.scala_pillola = if self.scala_pillola == 0 { self.scala } else { self.scala_pillola.clamp(80, 150) };
        let mut viste = Vec::new();
        self.in_vista.retain(|v| !viste.contains(v) && { viste.push(*v); true });
        self.in_vista.truncate(MASSIME);
        for a in [&mut self.allarme_gpu, &mut self.allarme_cpu] {
            *a = if *a <= 0 { 0 } else { (*a).clamp(60, 100) };
        }
        if self.scorciatoia as usize >= crate::scorciatoia::SCELTE.len() {
            self.scorciatoia = 0;
        }
        if self.scorciatoia_intero as usize >= crate::scorciatoia::SCELTE.len() {
            self.scorciatoia_intero = 0;
        }
        if self.scorciatoia_testo as usize >= crate::scorciatoia::PER_IL_TESTO.len() {
            self.scorciatoia_testo = 0;
        }
        if self.scorciatoia_notifiche as usize >= crate::scorciatoia::PER_LE_NOTIFICHE.len() {
            self.scorciatoia_notifiche = 0;
        }
        for s in [&mut self.scorciatoia_microfono, &mut self.scorciatoia_aspetta] {
            if *s as usize >= crate::scorciatoia::PER_CHI_ASPETTA.len() {
                *s = 0;
            }
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            style: NotchStyle::FloatingPill,
            glass_theme: GlassTheme::Smoked,
            pinned: false,
            autostart: false,
            hide_in_fullscreen: true,
            chiama_dal_bordo: true,
            scorciatoia_intero: 1,
            capturable: false,
            avvisi: true,
            t3: true,
            appunti: true,
            partite: true,
            allarme_gpu: 85,
            allarme_cpu: 90,
            lingua: Lingua::Auto,
            ore12: false,
            fahrenheit: false,
            apri_con_clic: false,
            scorciatoia: 0,
            scala: 100,
            scala_pillola: 100,
            schermo: String::new(),
            in_vista: crate::voci::di_partenza(),
            agente: String::new(),
            quota_rimasta: true,
            musica_davanti: true,
            parole: false,
            bolla: Bolla::default(),
            luminosita: false,
            schede: Schede::default(),
            banner: true,
            durata: Durata::Normale,
            avvisa: Avvisa::default(),
            prestazioni: Prestazioni::Fluida,
            vetro_vivo: true,
            antigravity: true,
            animazioni: true,
            aggiornamenti: true,
            annunciata: String::new(),
            chiedono: true,
            rispondi: true,
            rispondi_codex: false,
            rispondi_copilot: false,
            testo: true,
            scorciatoia_testo: 0,
            scorciatoia_notifiche: 0,
            scorciatoia_microfono: 0,
            scorciatoia_aspetta: 0,
            mie: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuStats {
    pub available: bool,
    pub name: String, // e.g. "RTX 5070"
    pub temp_c: i32,
    pub util_pct: i32,
    pub power_w: i32,
    pub fan_pct: i32,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
}

#[derive(Clone, Debug)]
pub struct AlbumArt {
    pub id: u64,                   // Monotonic revision ID (renderer caches ID2D1Bitmap by id)
    pub width: u32,
    pub height: u32,
    pub bgra_premul: Arc<Vec<u8>>, // Premultiplied BGRA32 (width * height * 4)
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub has_session: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    /// Lo stesso, come lo chiama Windows: serve a trovarne la finestra
    pub app: String,
    pub position_secs: f32,
    pub duration_secs: f32,
    pub can_seek: bool,
    pub album_art: Option<AlbumArt>,
    pub accent_rgb: [u8; 3], // Dominant vibrant RGB from cover art; default [56, 189, 248]
}

impl Default for MediaInfo {
    fn default() -> Self {
        Self {
            has_session: false,
            playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            source_app: String::new(),
            app: String::new(),
            position_secs: 0.0,
            duration_secs: 0.0,
            can_seek: false,
            album_art: None,
            accent_rgb: [56, 189, 248],
        }
    }
}

/// Live blurred desktop region behind the notch canvas (DXGI Desktop Duplication, notch window excluded
/// from capture). Opaque premultiplied BGRA (alpha = 255) at reduced resolution: draw it stretched to
/// `phys_w x phys_h` physical pixels at (`origin_x`, `origin_y`) with LINEAR interpolation.
#[derive(Clone, Debug)]
pub struct BackdropFrame {
    pub id: u64,               // Monotonic revision (renderer caches the ID2D1Bitmap by id)
    pub origin_x: i32,         // Physical screen px of the region top-left (virtual-screen coordinates)
    pub origin_y: i32,
    pub phys_w: u32,           // Region size in physical pixels (what the bitmap must be stretched to)
    pub phys_h: u32,
    pub width: u32,            // Blurred bitmap size in texels (phys / 4, already blurred + saturated)
    pub height: u32,
    pub bgra_premul: Arc<Vec<u8>>,
    pub sharp_w: u32,          // Crisp /2 unblurred desktop for Versailles liquid.h edge lens refraction
    pub sharp_h: u32,
    pub sharp_bgra: Arc<Vec<u8>>,
    pub avg_luma: f32,         // 0.0 (dark) ..= 1.0 (bright) average luminance, for adaptive text contrast
}

#[derive(Clone, Debug, Default)]
pub struct BackdropState {
    pub available: bool,             // true when a live frame has been produced recently
    pub frame: Option<BackdropFrame>,
    /// Incremented by the backdrop worker when Windows DWM corrupts `WDA_EXCLUDEFROMCAPTURE`
    /// into a solid-black capture mask (e.g. after a fullscreen game), requesting an affinity reset.
    pub affinity_reset_seq: u64,
}

#[derive(Clone, Debug)]
pub struct NotificationItem {
    pub id: u64,                 // Stable id (wpndatabase Notification.Id)
    pub app_id: String,          // Raw AppUserModelId / PrimaryId (use ActivateNotificationApp to open)
    pub app_name: String,        // Clean app name, e.g. "Discord", "WhatsApp", "Sistema"
    pub app_accent_rgb: [u8; 3], // Brand accent colour for the app
    pub title: String,
    pub body: String,
    pub time_hhmm: String,       // Arrival time "HH:MM"
    pub arrival_unix: i64,
    pub read: bool,
    /// Cosa vuole ricevere il programma quando ci si clicca sopra
    pub attiva: String,
    /// `attiva` è un indirizzo da aprire
    pub protocollo: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NotificationState {
    pub available: bool,          // true once the notification database is readable
    pub latest_seq: u64,          // Increments for every NEW notification (trigger popup when it changes)
    pub unread_count: u32,
    pub items: Vec<NotificationItem>, // Newest first, up to 15
}

#[derive(Clone, Debug)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String, // Cleaned short name, e.g. "PRO X 2 LIGHTSPEED", "Odyssey G5", "DualSense Edge"
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String, // Cleaned app name, e.g. "Spotify", "Discord", "Brave"
    pub volume: f32,  // 0.0 ..= 1.0
    pub muted: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MicState {
    pub available: bool,
    pub name: String,
    pub volume: f32, // 0.0 ..= 1.0
    pub muted: bool,
    pub peak: f32, // 0.0 ..= 1.0
}

#[derive(Clone, Debug, Default)]
pub struct BrightnessState {
    pub available: bool,
    pub level: f32, // 0.0 ..= 1.0 (normalized from monitor min..max)
    pub hud_seq: u64,
}

#[derive(Clone, Debug)]
pub struct AudioState {
    pub volume: f32,     // 0.0 ..= 1.0
    pub muted: bool,
    pub peak: f32,       // 0.0 ..= 1.0 live output peak
    pub bands: [f32; 5], // 5 reactive EQ bar levels (0.0 ..= 1.0)
    pub hud_seq: u64,    // Increment on volume/mute change to trigger transient Volume HUD
    pub devices: Vec<AudioDeviceInfo>,
    pub active_device_name: String,
    pub sessions: Vec<AppAudioSession>,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            volume: 0.5,
            muted: false,
            peak: 0.0,
            bands: [0.0; 5],
            hud_seq: 0,
            devices: Vec::new(),
            active_device_name: String::new(),
            sessions: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeatherInfo {
    pub available: bool,
    pub city: String,
    pub temp_c: i32,
    pub feels_like_c: i32,
    pub min_c: i32,
    pub max_c: i32,
    pub humidity: i32,
    pub wind_kmh: i32,
    pub wmo_code: i32,
    pub is_day: bool,
    pub desc: String,
    /// Le prossime ore: ora, tempo, giorno o notte, gradi
    pub ore: Arc<[(u8, i32, bool, i32)]>,
    /// I prossimi giorni: della settimana (0 = domenica), tempo, minima e massima
    pub giorni: Arc<[(u8, i32, i32, i32)]>,
}

pub const SENZA_CITTA: &str = "Nessuna città";

impl Default for WeatherInfo {
    fn default() -> Self {
        Self {
            available: false,
            city: String::new(),
            temp_c: 0,
            feels_like_c: 0,
            min_c: 0,
            max_c: 0,
            humidity: 0,
            wind_kmh: 0,
            wmo_code: 0,
            is_day: true,
            desc: "Caricamento...".to_string(),
            ore: Arc::new([]),
            giorni: Arc::new([]),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiskInfo {
    pub mount: String, // "C:", "D:"
    pub free_gb: f32,
    pub total_gb: f32,
}

#[derive(Clone, Debug)]
pub struct TimerState {
    pub running: bool,
    pub remaining_secs: u32,
    pub total_secs: u32, // Default 1500 (25m)
    pub finished_seq: u64,
    /// A cosa serve, se lo si è scritto: "pizza"
    pub etichetta: String,
}

impl Default for TimerState {
    fn default() -> Self {
        Self {
            running: false,
            remaining_secs: 1500,
            total_secs: 1500,
            finished_seq: 0,
            etichetta: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppData {
    pub config: AppConfig,
    pub gpu: GpuStats,
    pub cpu_pct: i32,
    /// Da MSI Afterburner, se è acceso
    pub cpu_temp: Option<i32>,
    pub cpu_history: Vec<f32>, // Up to 32 samples (0..100)
    pub gpu_history: Vec<f32>, // Up to 32 samples (0..100)
    pub watt_history: Vec<f32>,
    pub net_down_mbps: f32,
    pub net_up_mbps: f32,
    pub net_history: Vec<f32>, // Up to 32 samples (Mbps)
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: i32,
    pub disks: Vec<DiskInfo>,
    pub media: MediaInfo,
    pub audio: AudioState,
    pub mic: MicState,
    pub brightness: BrightnessState,
    pub backdrop: BackdropState,
    pub notifications: NotificationState,
    pub weather: WeatherInfo,
    pub timer: TimerState,
    pub clock_hhmm: String,
    pub date_short: String,
    pub action_toast: String,
    pub toast_seq: u64,
    pub eventi: Vec<crate::eventi::Evento>,
    pub eventi_seq: u64,
    /// Chi usa adesso microfono e webcam
    pub in_uso: [Option<String>; 2],
    pub ripiano: Vec<crate::ripiano::Voce>,
    /// I download che stanno crescendo
    pub scarichi: Vec<crate::eventi::Scarico>,
    pub t3: Vec<crate::t3::Lavoro>,
    /// Quelle finite che in T3 Code non sono ancora state aperte
    pub finite: Vec<crate::t3::Finita>,
    /// Cosa chiede chi aspetta: dai biglietti dei ganci, a cui si può rispondere, e dall'archivio di T3 Code
    pub richieste: Vec<crate::t3::Chiesta>,
    pub chieste_t3: Vec<crate::t3::Chiesta>,
    /// Gli agenti che si stanno usando in T3 Code
    pub usati: Vec<crate::agenti::Uso>,
    pub agenti: Vec<crate::agenti::Agente>,
    pub parole: Option<Arc<crate::parole::Parole>>,
    pub novita: crate::aggiorna::Novita,
    pub batteria: Option<crate::batteria::Batteria>,
    pub appunti: Vec<crate::appunti::Ritaglio>,
    pub processi: Vec<crate::processi::Processo>,
    pub primo_processo: Option<crate::processi::Processo>,
    /// Luce notturna; None = non si riesce a leggere
    pub notturna: Option<bool>,
    /// Niente banner finché è attivo
    pub silenzio: bool,
    /// Lo schermo non si spegne e il PC non va in sospensione
    pub sveglio: bool,
}

impl Default for AppData {
    fn default() -> Self {
        Self {
            config: AppConfig::default(),
            gpu: GpuStats::default(),
            cpu_pct: 0,
            cpu_temp: None,
            cpu_history: Vec::with_capacity(32),
            gpu_history: Vec::with_capacity(32),
            watt_history: Vec::with_capacity(32),
            net_down_mbps: 0.0,
            net_up_mbps: 0.0,
            net_history: Vec::with_capacity(32),
            ram_used_gb: 0.0,
            ram_total_gb: 32.0,
            ram_pct: 0,
            disks: Vec::new(),
            media: MediaInfo::default(),
            audio: AudioState::default(),
            mic: MicState::default(),
            brightness: BrightnessState::default(),
            backdrop: BackdropState::default(),
            notifications: NotificationState::default(),
            weather: WeatherInfo::default(),
            timer: TimerState::default(),
            clock_hhmm: "--:--".to_string(),
            date_short: String::new(),
            action_toast: String::new(),
            toast_seq: 0,
            eventi: Vec::new(),
            eventi_seq: 0,
            in_uso: [None, None],
            ripiano: Vec::new(),
            scarichi: Vec::new(),
            finite: Vec::new(),
            richieste: Vec::new(),
            chieste_t3: Vec::new(),
            t3: Vec::new(),
            usati: Vec::new(),
            agenti: Vec::new(),
            parole: None,
            novita: Default::default(),
            batteria: None,
            appunti: Vec::new(),
            processi: Vec::new(),
            primo_processo: None,
            notturna: None,
            silenzio: false,
            sveglio: false,
        }
    }
}

pub type SharedData = Arc<Mutex<AppData>>;

#[derive(Clone, Debug)]
pub enum BackendCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaSeekRatio(f32), // 0.0 ..= 1.0
    SetVolume(f32),      // 0.0 ..= 1.0
    AdjustVolume(f32),   // signed delta e.g. +0.04 / -0.04
    ToggleMute,
    SetBrightness(f32),        // 0.0 ..= 1.0
    AdjustBrightness(f32),     // signed delta
    SelectAudioDevice(String), // endpoint ID
    CycleAudioDevice,
    ToggleMicMute,
    SetMicVolume(f32),       // 0.0 ..= 1.0
    SetAppVolume(u32, f32),  // (pid, 0.0..=1.0)
    ToggleAppMute(u32),      // pid
    Notturna,
    Sveglio(bool),
    ChiudiProcesso(std::sync::Arc<str>, crate::processi::Fase),
    /// Le impostazioni sono già cambiate: vanno solo scritte
    SalvaConfig,
    TimerStartPause,
    TimerReset,
    /// Scrive l'avvio con Windows così com'è nelle impostazioni
    Avvio(bool),
    TimerSetPreset(u32), // seconds (300, 900, 1500)
    TimerAddMinute,
    /// Parte subito: secondi e a cosa serve
    TimerAvvia(u32, String),
    QuickSnippingTool,
    QuickTaskManager,
    SetPinned(bool),
    /// Mostra nella cartella (o apre un'unità)
    Apri(String),
    /// Porta davanti la finestra di un programma
    Finestra(crate::finestre::Chi),
    /// Apre con il programma predefinito
    ApriFile(String),
    // Live glass backdrop (physical px, virtual-screen coordinates of the notch canvas)
    SetBackdropRegion { x: i32, y: i32, w: u32, h: u32 },
    SetBackdropActive(bool),
    RefreshBackdrop,
    // Notifications
    DismissNotification(u64),
    ClearAllNotifications,
    MarkNotificationsRead,
    ActivateNotificationApp(u64),
    OpenActionCenter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayMenuEvent {
    ToggleVisible,
    TogglePin,
    Impostazioni,
    Aggiorna,
    Restart,
    Exit,
}

