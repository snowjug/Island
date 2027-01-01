#![windows_subsystem = "windows"]

mod agenti;
mod aggiorna;
mod animation;
mod appunti;
mod attese;
#[allow(non_snake_case)]
mod avvisi;
#[cfg(feature = "banco")]
mod banco;
mod batteria;
mod caratteri;
mod casa;
mod eventi;
mod finestra;
mod finestre;
mod gioco;
mod gpu;
mod icone;
mod iconapp;
mod lingua;
mod loghi;
mod luogo;
mod monitors;
mod notturna;
mod pannelli;
mod parole;
mod pile;
mod processi;
mod renderer;
mod richiesta;
mod ripiano;
mod schermi;
mod scorciatoia;
mod state;
mod t3;
mod testo;
mod theme;
mod voci;

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{POINT, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateRoundRectRgn, EndPaint, GetMonitorInfoW, SetWindowRgn, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, ResetEvent, SetEvent, SetThreadPriority, WaitForSingleObject,
    INFINITE, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_RETURN, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, GetWindowLongW, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE, IsZoomed, GWL_STYLE, WS_CAPTION, CreateWindowExW, DefWindowProcW, FindWindowW, GetCursorPos, WM_HOTKEY, DestroyWindow, DispatchMessageW, GetClassNameW,
    GetForegroundWindow, GetMessagePos, GetMessageW, GetWindowRect, PostMessageW, SetForegroundWindow, WM_CHAR, WM_KEYDOWN, WM_KILLFOCUS,
    SetLayeredWindowAttributes, LWA_ALPHA, WS_EX_TRANSPARENT, LoadCursorW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SetTimer, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};

use animation::{HitId, MotionState, TransientHudKind};
use lingua::tr;
use renderer::Renderer;
use state::{ActiveTab, AppConfig, BackendCommand, Prestazioni, SharedData, TrayMenuEvent};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_TRAY: u32 = WM_APP + 1;

const WM_FOTOGRAMMA: u32 = WM_APP + 2;
const WM_SVEGLIA: u32 = WM_APP + 3;
/// Sono cambiate le impostazioni
const WM_APPLICA: u32 = WM_APP + 4;
/// Mostra le impostazioni, anche da un secondo avvio del programma. Con 1 la pagina degli aggiornamenti
const WM_FINESTRA: u32 = WM_APP + 5;
const WM_ESCI: u32 = WM_APP + 6;
/// Si scrive nel timer: 0 = prende la tastiera, 1 = la restituisce a chi l'aveva
const WM_SCRIVI: u32 = WM_APP + 7;
/// Il mouse è arrivato sul notch con Start aperto sopra a un gioco: vedi `tieni_il_posto`
const WM_TIENI: u32 = WM_APP + 8;
const WM_ALIMENTAZIONE: u32 = 0x0218; // WM_POWERBROADCAST

const TIMER_TICK: usize = 2;

/// Per quanto il mouse deve stare fermo sulla pillola prima che si apra: chi ci passa sopra per andare altrove non si ferma.
const HOVER_DWELL_MS: u128 = 220;
/// E se accanto c'è qualcosa da cliccare, una bolla o una riga, a cui magari stava andando.
const DWELL_VICINO_MS: u128 = 650;
/// Fermo vuol dire entro questa distanza.
const FERMO: f32 = 7.0;
/// Di quanto sale la finestra per sparire sopra il bordo quando si gioca.
const SALITA: f32 = 64.0;
const LEAVE_GRACE_MS: u128 = 190;

static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// Finestra che riceve mouse e messaggi (invisibile) e finestra che mostra il vetro (attraversata dai clic).
static COMANDI: AtomicIsize = AtomicIsize::new(0);
static VISTA: AtomicIsize = AtomicIsize::new(0);
static IN_CODA: AtomicBool = AtomicBool::new(false);
static CORSA: AtomicIsize = AtomicIsize::new(0);
/// Consumare meno conta più della fluidità: scelto dall'utente, o portatile a batteria
pub static RISPARMIA: AtomicBool = AtomicBool::new(false);
/// C'è un gioco (o altro) a schermo intero davanti
pub static IN_GIOCO: AtomicBool = AtomicBool::new(false);

fn vista() -> HWND {
    HWND(VISTA.load(Ordering::Relaxed) as *mut _)
}

/// COM acceso finché vive, per i thread che nascono e muoiono.
pub struct Com(bool);

impl Com {
    pub fn nuovo(quale: COINIT) -> Self {
        Self(unsafe { CoInitializeEx(None, quale) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

/// Dai thread di lavoro: è cambiato qualcosa da mostrare subito.
pub fn sveglia() {
    let h = COMANDI.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_SVEGLIA, WPARAM(0), LPARAM(0));
        }
    }
}

/// La finestra del notch risponde ai messaggi, quindi è partito tutto.
pub fn risponde() -> bool {
    let h = COMANDI.load(Ordering::Relaxed);
    h != 0 && unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_NULL};
        SendMessageTimeoutW(HWND(h as *mut _), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None).0 != 0
    }
}

/// Chiude il programma. Da qualsiasi thread.
pub fn esci() {
    let h = COMANDI.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_ESCI, WPARAM(0), LPARAM(0));
        }
    }
}

/// Cambia le impostazioni, le scrive su disco e le rende vere. Da qualsiasi thread.
pub fn cambia_config(data: &SharedData, cmd_tx: &Sender<BackendCommand>, f: impl FnOnce(&mut AppConfig)) {
    if let Ok(mut g) = data.lock() {
        f(&mut g.config);
        if !g.config.appunti {
            g.appunti.clear();
        }
    }
    let _ = cmd_tx.send(BackendCommand::SalvaConfig);
    let h = COMANDI.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_APPLICA, WPARAM(0), LPARAM(0));
        }
    }
}

/// Un istante passato. Appena acceso il PC l'orologio parte da zero e la sottrazione da sola si romperebbe.
pub fn fa(quanto: std::time::Duration) -> Instant {
    let ora = Instant::now();
    ora.checked_sub(quanto).unwrap_or(ora)
}

fn cursore() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

fn a_batteria() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.ACLineStatus == 0 }
}

fn decidi_risparmio(p: Prestazioni) {
    let si = match p {
        Prestazioni::Auto => a_batteria(),
        Prestazioni::Fluida => false,
        Prestazioni::Risparmio => true,
    };
    RISPARMIA.store(si, Ordering::Relaxed);
}

thread_local! {
    /// Le impostazioni già in vigore: serve a rifare solo ciò che è cambiato
    static IN_VIGORE: RefCell<Option<AppConfig>> = const { RefCell::new(None) };
}

/// Rende vere le impostazioni appena cambiate. Lo stato resta libero: certe chiamate di Windows rientrano nella finestra.
unsafe fn applica(hwnd: HWND) {
    let Some((data, cfg, nascosto)) = UI.with(|c| {
        let g = c.try_borrow().ok()?;
        let ui = g.as_ref()?;
        let cfg = ui.data.lock().ok()?.config.clone();
        Some((ui.data.clone(), cfg, ui.user_hidden || ui.fullscreen_hidden))
    }) else {
        return;
    };
    let prima = IN_VIGORE.with(|c| c.borrow_mut().replace(cfg.clone()));
    let cambia = |f: fn(&AppConfig) -> i64| prima.as_ref().map(f) != Some(f(&cfg));
    lingua::imposta(cfg.lingua);
    lingua::usa_fahrenheit(cfg.fahrenheit);
    animation::animazioni(cfg.animazioni);
    monitors::ORE12.store(cfg.ore12, Ordering::Relaxed);
    if let Ok(mut g) = data.lock() {
        (g.clock_hhmm, g.date_short) = monitors::read_clock();
    }
    decidi_risparmio(cfg.prestazioni);
    if cambia(|c| c.scorciatoia as i64) {
        scorciatoia::registra(hwnd, scorciatoia::PANNELLO, cfg.scorciatoia);
    }
    if cambia(|c| c.scorciatoia_notifiche as i64) {
        scorciatoia::registra(hwnd, scorciatoia::NOTIFICHE, cfg.scorciatoia_notifiche);
    }
    if cambia(|c| if c.testo { c.scorciatoia_testo as i64 } else { 0 }) {
        scorciatoia::registra(hwnd, scorciatoia::TESTO, if cfg.testo { cfg.scorciatoia_testo } else { 0 });
    }
    if cambia(|c| c.scorciatoia_microfono as i64) {
        scorciatoia::registra(hwnd, scorciatoia::MICROFONO, cfg.scorciatoia_microfono);
    }
    if cambia(|c| if c.t3 { c.scorciatoia_aspetta as i64 } else { 0 }) {
        scorciatoia::registra(hwnd, scorciatoia::ASPETTA, if cfg.t3 { cfg.scorciatoia_aspetta } else { 0 });
    }
    if cambia(|c| c.lingua as i64) {
        monitors::tray_remove(hwnd);
        monitors::tray_add(hwnd, WM_TRAY);
    }
    if prima.is_some() {
        let altrove = prima.as_ref().is_some_and(|p| p.schermo != cfg.schermo);
        if altrove || cambia(|c| (c.scala as i64) << 32 | c.scala_pillola as i64) {
            apply_recenter_and_resize();
        }
        if cambia(|c| c.scala as i64) {
            // Il pannello da chiuso non si vede: si apre un momento per far vedere quanto è grande
            UI.with(|c| {
                if let Some(ui) = c.borrow_mut().as_mut() {
                    ui.anteprima = Some(Instant::now());
                }
            });
        }
        if cambia(|c| c.capturable as i64) && !nascosto {
            run_deferred_window_op(hwnd, DeferredWindowOp::SetCaptureExclusion(!cfg.capturable));
        }
    }
    UI.with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            if let Some(ui) = g.as_mut() {
                ui.clic = cfg.apri_con_clic;
                ui.vetro_vivo = cfg.vetro_vivo;
                ui.sync_backdrop_active();
                ui.ensure_anim_timer();
            }
        }
    });
}

/// Dalla scorciatoia: apre il pannello o lo chiude, ovunque sia il mouse. Con `notifiche` ci va dritto.
unsafe fn apri_o_chiudi(hwnd: HWND, notifiche: bool) {
    let op = UI.with(|c| {
        let mut g = c.try_borrow_mut().ok()?;
        let ui = g.as_mut()?;
        if ui.in_gioco {
            let (d, exclude) = ui.data.lock().map(|g| (g.clone(), !g.config.capturable)).ok()?;
            // Un agente sta chiedendo proprio adesso: gli si risponde, il resto dopo
            let chiede = !notifiche && ui.motion.hud_remaining > 0.0 && ui.motion.righe_aperte();
            let prendi = schermi::mouse_prigioniero();
            ui.user_hidden = false;
            ui.vieni();
            if let Some(c) = &mut ui.chiamato {
                c.preso = prendi;
            }
            if chiede {
                ui.motion.mostra_attese(&d, None);
            } else {
                ui.motion.dismiss_hud();
                ui.expanded_hover = true;
                if notifiche {
                    ui.apri_notifiche();
                }
            }
            // Si disegna prima di mostrarla: altrimenti lampeggia l'ultima immagine di prima
            ui.tick_and_present();
            return Some((DeferredWindowOp::Show(true, exclude), prendi));
        }
        let fissato = ui.chiamato.is_none() && ui.data.lock().map(|g| g.config.pinned).unwrap_or(false);
        (ui.hover_dwell_since, ui.leave_grace_since) = (None, None);
        if ui.is_expanded(fissato) && !ui.user_hidden && (!notifiche || ui.notif_panel_open) {
            ui.expanded_hover = false;
            ui.basta();
            if notifiche && fissato {
                ui.notif_panel_open = false;
            } else if fissato {
                ui.cambia_config(|c| c.pinned = false);
            }
        } else {
            ui.expanded_hover = true;
            if notifiche {
                ui.apri_notifiche();
            }
        }
        ui.ensure_anim_timer();
        ui.user_hidden.then(|| (ui.handle_tray_event(TrayMenuEvent::ToggleVisible), false))
    });
    if let Some((op, prendi)) = op {
        run_deferred_window_op(hwnd, op);
        // Il gioco si tiene il mouse: glielo si toglie, e chiudendo torna suo
        if prendi {
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }
}

fn apri_impostazioni(pagina: usize) {
    let d = UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|ui| (ui.data.clone(), ui.cmd_tx.clone()))));
    if let Some((data, cmd)) = d {
        finestra::apri(data, cmd, pagina);
    }
}

/// Un messaggio per ogni aggiornamento del monitor, solo mentre `CORSA` è attivo. Mai più di uno in coda.
fn avvia_metronomo(hwnd: HWND) {
    let h = hwnd.0 as isize;
    unsafe {
        let ev = CreateEventW(None, true, false, None).expect("evento");
        CORSA.store(ev.0 as isize, Ordering::Relaxed);
    }
    std::thread::spawn(move || unsafe {
        let ev = HANDLE(CORSA.load(Ordering::Relaxed) as *mut _);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        loop {
            WaitForSingleObject(ev, INFINITE);
            if DCompositionWaitForCompositorClock(None, 100) != 0 {
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            if !IN_CODA.swap(true, Ordering::AcqRel) {
                let _ = PostMessageW(HWND(h as *mut _), WM_FOTOGRAMMA, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn metronomo(attivo: bool) {
    let ev = HANDLE(CORSA.load(Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = if attivo { SetEvent(ev) } else { ResetEvent(ev) };
    }
}

pub enum Trascina {
    Entra,
    Muove,
    Esce,
    Lascia,
}

/// Dal ripiano: dei file di un altro programma passano sopra il notch. Il punto è in pixel dello schermo.
pub fn trascina(cosa: Trascina, x: i32, y: i32) {
    UI.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return };
        let Some(ui) = guard.as_mut() else { return };
        let (mx, my) = ui.renderer.punto(x - ui.win_x, y - ui.win_y);
        match cosa {
            Trascina::Entra => {
                if ui.tab != ActiveTab::File {
                    ui.tab_prima = Some(ui.tab);
                }
                ui.tab = ActiveTab::File;
                ui.notif_panel_open = false;
                ui.motion.trascina = true;
                ui.motion.set_cursor(mx, my, true);
                ui.expanded_hover = true;
                ui.leave_grace_since = None;
                ui.hover_dwell_since = None;
            }
            Trascina::Muove => ui.motion.set_cursor(mx, my, true),
            Trascina::Esce => {
                ui.motion.trascina = false;
                ui.motion.set_cursor(0.0, 0.0, false);
                if let Some(t) = ui.tab_prima.take() {
                    ui.tab = t;
                }
                ui.leave_grace_since = Some(Instant::now());
            }
            Trascina::Lascia => {
                ui.motion.trascina = false;
                ui.tab_prima = None;
                ui.motion.onda_da(mx, my, 1.0);
                // Il tempo di vedere i file arrivare; se il mouse resta sopra, rimane aperto
                ui.leave_grace_since = Some(Instant::now() + std::time::Duration::from_millis(1500));
            }
        }
        ui.ensure_anim_timer();
    });
}

/// Posizione del cursore nelle coordinate del disegno, qualunque sia la finestra che riceve il messaggio.
fn mouse_dip(ui: &UiState) -> (f32, f32) {
    let p = unsafe { GetMessagePos() };
    let (x, y) = ((p & 0xFFFF) as i16 as i32, (p >> 16) as i16 as i32);
    ui.renderer.punto(x - ui.win_x, y - ui.win_y)
}

/// Una notifica premuta: da dove, e quanto corre il mouse.
struct Tirata {
    id: u64,
    da: f32,
    mossa: bool,
    ultimo: f32,
    quando: Instant,
    al_secondo: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragMode {
    None,
    Notifica,
    Anello,
    CcVolume,
    MediaVolume,
    Brightness,
    MicVolume,
    AppVolume(usize, u32),
    Scrubber,
}

struct UiState {
    hwnd: HWND,
    win_x: i32,
    win_y: i32,
    renderer: Renderer,
    motion: MotionState,
    data: SharedData,
    cmd_tx: Sender<BackendCommand>,
    tab: ActiveTab,
    notif_panel_open: bool,
    mixer_open: bool,
    /// Si sta cambiando la dimensione del pannello: resta aperto un momento
    anteprima: Option<Instant>,
    /// Da quante occhiate il mouse sta su un altro schermo
    altrove: u8,
    /// I minuti scelti finora girando l'anello del timer
    minuti_prima: Option<u32>,
    /// Dove ha portato l'ultima volta la scorciatoia degli agenti
    ultimo_agente: Option<Arc<str>>,
    last_mouse_dip: (f32, f32),
    last_present: Instant,
    cursor_inside: bool,
    hover_dwell_since: Option<Instant>,
    /// Dove si è fermato il mouse, da quando si conta
    fermo: (f32, f32),
    /// Dopo un clic su una bolla o su un avviso il mouse si trova sulla pillola, ma non è lì per aprire il pannello: finché non se ne va, resta chiuso
    dalla_bolla: Option<(POINT, Instant)>,
    leave_grace_since: Option<Instant>,
    expanded_hover: bool,
    user_hidden: bool,
    /// C'è un gioco davanti: la finestra si mostra solo mentre passa un avviso
    in_gioco: bool,
    /// Lo si è fatto scendere sopra a un gioco o a un video: intanto vale come se non ci fosse, poi torna su
    chiamato: Option<Chiamato>,
    /// L'ultima finestra a schermo intero vista davanti, finché resta lì sotto: col tasto Windows si apre Start e il gioco è ancora dietro
    sotto: Option<HWND>,
    /// Da quanti giri il mouse spinge contro il bordo. `u8::MAX`: appena mandato via, deve prima andarsene
    spinge: u8,
    fullscreen_hidden: bool,
    anim_timer_on: bool,
    /// Aggiornamenti del monitor da saltare fra un disegno e l'altro
    lento: u8,
    saltati: u8,
    area: RECT,
    firma: String,
    /// Ultimo arrivo già segnato come letto
    segnate: u64,
    hovered_hit: Option<HitId>,
    drag_mode: DragMode,
    /// La notifica che si sta tirando
    tirata: Option<Tirata>,
    /// File premuto sul ripiano: se il mouse si muove parte il trascinamento, altrimenti è un clic
    presa: Option<(HitId, f32, f32)>,
    /// Scheda da ripristinare se il trascinamento se ne va senza lasciare niente
    tab_prima: Option<ActiveTab>,
    vol_override: Option<f32>,
    bright_override: Option<f32>,
    mic_override: Option<f32>,
    app_vol_override: Option<(u32, f32)>,
    scrub_override: Option<f32>,
    last_affinity_reset_seq: u64,
    affinity_reset_attempts: u8,
    /// Il pannello si apre solo con un clic
    clic: bool,
    vetro_vivo: bool,
}

struct Chiamato {
    /// La finestra a schermo intero sotto
    sopra: HWND,
    /// La tastiera (e quindi il mouse) è stata tolta al gioco: appena la si perde si chiude
    preso: bool,
    /// Da quanti giri non lo usa nessuno
    fermo: u8,
    /// Mandato via apposta: non si aspetta
    basta: bool,
}

thread_local! {
    static UI: RefCell<Option<UiState>> = const { RefCell::new(None) };
}

/// Quello che si sta usando è sullo schermo del notch? Un video a tutto schermo su un altro non gli dà fastidio.
fn sul_nostro_schermo() -> bool {
    unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) == MonitorFromWindow(vista(), MONITOR_DEFAULTTOPRIMARY) }
}

fn is_foreground_fullscreen(self_hwnd: HWND) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    fg != self_hwnd && copre_lo_schermo(fg)
}

fn classe(h: HWND) -> String {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut c) };
    String::from_utf16_lossy(&c[..n.max(0) as usize])
}

/// Start, la barra e simili: si aprono sopra a quello che si sta usando e poi ci si torna. Un programma vero no.
fn di_passaggio(h: HWND) -> bool {
    unsafe {
        h.0.is_null()
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
            || matches!(classe(h).as_str(), "Windows.UI.Core.CoreWindow" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow")
    }
}

fn copre_lo_schermo(fg: HWND) -> bool {
    unsafe {
        if fg.0.is_null() {
            return false;
        }
        if matches!(classe(fg).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow") {
            return false;
        }
        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err() {
            return false;
        }
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }
        let mr = mi.rcMonitor;
        // Senza la barra di Windows anche una finestra ingrandita copre tutto, ma il titolo ce l'ha ancora
        if mi.rcWork == mr && IsZoomed(fg).as_bool() && GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        wr.left <= mr.left && wr.top <= mr.top && wr.right >= mr.right && wr.bottom >= mr.bottom
    }
}

enum DeferredWindowOp {
    None,
    Show(bool, bool), // (visible, exclude_from_capture)
    SetCaptureExclusion(bool),
    Destroy,
    RestartAndDestroy,
}

/// Safely hide/show a layered notch window with `WDA_EXCLUDEFROMCAPTURE`.
/// Clears display affinity BEFORE `SW_HIDE` and re-applies it AFTER `SW_SHOWNOACTIVATE`
/// to prevent the Windows 11 DWM bug where a hidden+reshown window falls back to solid-black
/// `WDA_MONITOR` capture masking (turning the live glass backdrop opaque dark).
unsafe fn set_window_visible_safe(hwnd: HWND, visible: bool, exclude_from_capture: bool, clic: bool) {
    let v = vista();
    if !visible {
        monitors::set_capture_exclusion(v, false);
        let _ = ShowWindow(v, SW_HIDE);
        let _ = ShowWindow(hwnd, SW_HIDE);
    } else {
        let _ = ShowWindow(v, SW_SHOWNOACTIVATE);
        if clic {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        monitors::set_capture_exclusion(v, false);
        if exclude_from_capture {
            monitors::set_capture_exclusion(v, true);
        }
    }
}

/// Resets DWM capture exclusion affinity on a visible window (optionally cycling visibility
/// if DWM still stubbornly masks the window rect solid black after a fullscreen game).
unsafe fn reset_dwm_capture_affinity(exclude_from_capture: bool, cycle_visibility: bool) {
    let v = vista();
    monitors::set_capture_exclusion(v, false);
    if cycle_visibility {
        let _ = ShowWindow(v, SW_HIDE);
        let _ = DwmFlush();
        let _ = ShowWindow(v, SW_SHOWNOACTIVATE);
    }
    if exclude_from_capture {
        monitors::set_capture_exclusion(v, true);
    }
}

/// I programmi si contano solo mentre si guarda la scheda Sistema.
fn guarda_sistema(ui: &UiState, aperto: bool) -> bool {
    aperto && ui.tab == ActiveTab::Monitor && !ui.notif_panel_open && !ui.user_hidden && !ui.fullscreen_hidden
}

enum Tasto {
    Esc,
    Invio,
    Cancella { parola: bool },
    Lettera(char),
}

/// Quello dopo l'ultimo in cui si è andati, in tondo.
fn prossimo(v: &[Arc<str>], ultimo: Option<&str>) -> Option<Arc<str>> {
    let i = v.iter().position(|t| Some(&**t) == ultimo).map_or(0, |i| i + 1);
    v.get(i).or(v.first()).cloned()
}

impl UiState {
    /// Cambia un'impostazione e la scrive su disco.
    fn cambia_config(&mut self, f: impl FnOnce(&mut AppConfig)) {
        cambia_config(&self.data, &self.cmd_tx, f);
    }

    /// Un giro del selettore dei minuti. Mentre il conto corre non si tocca.
    fn gira_durata(&mut self, passi: i32) {
        let t = self.data.lock().map(|g| g.timer.clone()).unwrap_or_default();
        if t.running || passi == 0 {
            return;
        }
        let i = (animation::posto_durata(t.total_secs) as i32 + passi).clamp(0, animation::DURATE as i32 - 1);
        self.imposta_durata(animation::minuti(i as usize) * 60);
    }

    fn imposta_durata(&mut self, secs: u32) {
        // Subito qui: con la rotella arrivano più passi prima che il timer risponda
        if let Ok(mut g) = self.data.lock() {
            (g.timer.total_secs, g.timer.remaining_secs) = (secs, secs);
        }
        let _ = self.cmd_tx.send(BackendCommand::TimerSetPreset(secs));
    }

    /// Porta a una conversazione: quella di T3 Code, o la scheda del terminale.
    fn vai_da(&self, thread: &str) {
        if let Ok(mut g) = self.data.lock() {
            t3::vista(&mut g, thread);
        }
        if let Some(l) = t3::collegamento(thread) {
            let _ = self.cmd_tx.send(BackendCommand::Apri(l));
        }
    }

    /// Dalla scorciatoia: chi aspetta, se no chi ha finito e non si è ancora guardato. Premendo ancora si passa al prossimo.
    fn vai_da_chi_aspetta(&mut self) {
        let v: Vec<Arc<str>> = self.data.lock().map(|g| {
            let v: Vec<_> = t3::in_attesa(&g).map(|l| l.thread.clone()).collect();
            if v.is_empty() { t3::da_vedere(&g).map(|f| f.lavoro.thread.clone()).collect() } else { v }
        }).unwrap_or_default();
        let Some(t) = prossimo(&v, self.ultimo_agente.as_deref()) else { return self.dico(tr("Nessun agente ti aspetta")) };
        self.motion.dismiss_hud();
        self.vai_da(&t);
        self.ultimo_agente = Some(t);
    }

    fn spegni_microfono(&mut self) {
        let (c_e, muto, avvisa) = self.data.lock().map(|g| (g.mic.available, g.mic.muted, g.config.avvisi && g.config.avvisa.tasti)).unwrap_or_default();
        if !c_e {
            return self.dico(tr("Nessun microfono"));
        }
        let _ = self.cmd_tx.send(BackendCommand::ToggleMicMute);
        // Di solito lo dice già l'avviso del microfono; se è spento, qui serve lo stesso
        if !avvisa {
            self.dico(if muto { tr("Microfono acceso") } else { tr("Microfono spento") });
        }
    }

    fn dico(&mut self, cosa: &str) {
        if let Ok(mut g) = self.data.lock() {
            g.action_toast = cosa.to_string();
            g.toast_seq = g.toast_seq.wrapping_add(1);
        }
        self.ensure_anim_timer();
    }

    /// Si smette di scrivere nel timer e la tastiera torna a chi l'aveva.
    fn smetti_di_scrivere(&mut self) {
        if self.motion.scrive.take().is_none() {
            return;
        }
        if !self.cursor_inside && self.expanded_hover {
            self.leave_grace_since = Some(Instant::now() + std::time::Duration::from_millis(900));
        }
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_SCRIVI, WPARAM(1), LPARAM(0));
        }
        self.ensure_anim_timer();
    }

    /// Un tasto mentre si scrive nel timer. Falso = non si stava scrivendo.
    fn tasto(&mut self, t: Tasto) -> bool {
        let Some(s) = &mut self.motion.scrive else { return false };
        match t {
            Tasto::Esc => self.smetti_di_scrivere(),
            Tasto::Invio => match monitors::timer::leggi(&s.testo, monitors::secondi_del_giorno()) {
                Some(c) => {
                    let _ = self.cmd_tx.send(BackendCommand::TimerAvvia(c.secs, c.etichetta));
                    self.smetti_di_scrivere();
                }
                None if s.testo.trim().is_empty() => self.smetti_di_scrivere(),
                None => (s.no, self.motion.scossa) = (true, 0.0),
            },
            Tasto::Cancella { parola } => {
                s.no = false;
                if parola {
                    let resta = s.testo.trim_end().rfind(' ').map_or(0, |i| i + 1);
                    s.testo.truncate(resta);
                } else {
                    s.testo.pop();
                }
            }
            Tasto::Lettera(c) => {
                s.no = false;
                if s.testo.chars().count() < 60 {
                    s.testo.push(c);
                }
            }
        }
        self.ensure_anim_timer();
        true
    }

    /// Porta alla finestra di chi sta suonando.
    fn vai_al_lettore(&self) {
        let me = self.data.lock().map(|g| (g.media.app.clone(), g.media.title.clone())).unwrap_or_default();
        if !me.0.is_empty() {
            let _ = self.cmd_tx.send(BackendCommand::Finestra(finestre::Chi::Lettore { app: me.0, titolo: me.1 }));
        }
    }

    /// Si chiude, poi si riquadra il testo da copiare. Anche se è fissato: torna aperto alla fine.
    fn copia_testo(&mut self) {
        let fissato = self.data.lock().map(|g| g.config.pinned).unwrap_or(false);
        let attesa = if self.is_expanded(fissato) { 320 } else { 0 };
        self.expanded_hover = false;
        testo::scegli(self.data.clone(), attesa);
        self.ensure_anim_timer();
    }

    /// Clic su un avviso.
    fn vai_dove(&mut self, dove: eventi::Dove, hwnd: HWND) {
        use eventi::Dove;
        let scheda = match dove {
            Dove::Niente => return,
            Dove::Lettore => return self.vai_al_lettore(),
            Dove::Finestra(chi) => {
                let _ = self.cmd_tx.send(BackendCommand::Finestra(chi));
                return;
            }
            Dove::Apri(cosa) => {
                let _ = self.cmd_tx.send(BackendCommand::Apri(cosa));
                return;
            }
            Dove::Impostazioni(pagina) => {
                monitors::shell_open(pagina);
                return;
            }
            Dove::Novita => {
                monitors::shell_open(&aggiorna::pagina(env!("CARGO_PKG_VERSION")));
                return;
            }
            Dove::Aggiornamenti => unsafe {
                let _ = PostMessageW(hwnd, WM_FINESTRA, WPARAM(1), LPARAM(0));
                return;
            },
            Dove::Uscite => {
                self.mixer_open = true;
                ActiveTab::ControlCenter
            }
            Dove::Programmi => {
                (self.motion.dentro, self.motion.previsioni) = (true, false);
                ActiveTab::Monitor
            }
            Dove::Scheda(t) => t,
        };
        let c_e = self.data.lock().map(|g| g.config.mostra(scheda)).unwrap_or(true);
        self.tab = if c_e { scheda } else { ActiveTab::ControlCenter };
        self.notif_panel_open = false;
        self.expanded_hover = true;
    }

    /// Il clic ha già portato dove doveva: finché il mouse resta lì, il pannello non si apre.
    fn premuto(&mut self) {
        self.dalla_bolla = Some((cursore(), Instant::now()));
        self.hover_dwell_since = None;
    }

    /// Il mouse è sulla pillola e può aprire il pannello, se si ferma.
    fn puo_aprire(&self) -> bool {
        self.cursor_inside && !self.expanded_hover && !self.clic && self.dalla_bolla.is_none()
            && !self.hovered_hit.is_some_and(|h| HitId::BOLLE.contains(&h))
            && !self.motion.avviso_cliccabile() && self.motion.appena_finito().is_none()
    }

    /// Quanto deve star fermo: di più se stava andando verso una bolla o le righe di chi aspetta.
    fn quanto_fermo(&self) -> u128 {
        let (x, bordo) = (self.last_mouse_dip.0 - theme::CANVAS_W * 0.5, self.motion.w.target * 0.5 - 56.0);
        let [sinistra, destra] = self.motion.ingombro_bolle(1.0);
        let vicino = (destra > 0.0 && x > bordo) || (sinistra > 0.0 && -x > bordo) || self.motion.piano > 0.0;
        if vicino { DWELL_VICINO_MS } else { HOVER_DWELL_MS }
    }

    /// Clic su una bolla: porta dritti alla cosa se è una sola, altrimenti apre l'elenco.
    fn clic_bolla(&mut self, quale: usize) {
        use animation::Satellite;
        let Some(cosa) = self.motion.bolle.get(quale).map(|b| b.cosa.clone()) else { return };
        let d = self.data.lock().map(|g| g.clone()).unwrap_or_default();
        let nuove: Vec<u64> = t3::da_leggere(&d).map(|n| n.id).collect();
        self.premuto();
        match cosa {
            // Se gli si può rispondere da qui si apre la richiesta, altrimenti la sua chat
            Satellite::T3(t) => {
                if t3::in_attesa(&d).any(|l| l.thread == t && t3::chiede(&d, l).is_some_and(|r| r.ascolta.is_some())) {
                    return self.motion.mostra_attese(&d, Some(&t));
                }
                return self.vai_da(&t);
            }
            Satellite::Notifiche if nuove.len() > 1 => {
                // Tutte della stessa app: la sua pila si apre già
                let mut app: Vec<&str> = t3::da_leggere(&d).map(|n| n.app_id.as_str()).collect();
                app.dedup();
                self.motion.pile.aperta = (app.len() == 1).then(|| app[0].to_string());
                self.apri_notifiche();
            }
            Satellite::Notifiche if nuove.len() == 1 => {
                let _ = self.cmd_tx.send(BackendCommand::ActivateNotificationApp(nuove[0]));
                return;
            }
            Satellite::Timer | Satellite::File => {
                self.notif_panel_open = false;
                self.tab = if cosa == Satellite::Timer { ActiveTab::Timer } else { ActiveTab::File };
            }
            _ => self.apri_notifiche(),
        }
        self.dalla_bolla = None;
        self.expanded_hover = true;
    }

    /// Il mouse si è mosso, è uscito o rientrato. Appena premuta la bolla sparisce e la finestra si muove sotto al cursore: a Windows
    /// sembra che esca e rientri, ma se è ancora lì non è cambiato niente.
    fn scorda_bolla(&mut self) {
        if self.dalla_bolla.is_some_and(|b| b.1.elapsed().as_millis() > 1200) {
            let (p, ora) = (self.dalla_bolla.unwrap().0, cursore());
            self.dalla_bolla = self.dalla_bolla.filter(|_| (p.x - ora.x).abs() + (p.y - ora.y).abs() < 6);
        }
    }

    /// Era nascosto dietro a qualcosa a schermo intero e lo si vuole usare. Poi la finestra va mostrata.
    fn vieni(&mut self) {
        self.chiamato = Some(Chiamato { sopra: unsafe { GetForegroundWindow() }, preso: false, fermo: 0, basta: false });
        (self.in_gioco, self.fullscreen_hidden, self.spinge) = (false, false, 0);
        self.motion.scendi();
        self.motion.reset_clock();
        self.ensure_anim_timer();
    }

    /// Col tasto Windows il gioco lascia il mouse e il notch si vede. Ma al primo clic Start si chiude, il gioco torna davanti e se lo
    /// riprende: appena ci si va sopra il posto lo prende il notch, e lo ridà quando si è finito.
    fn da_tenere(&self) -> bool {
        let p = cursore();
        let sopra = p.x >= self.area.left && p.x < self.area.right && p.y >= self.area.top && p.y < self.area.bottom;
        sopra && self.sotto.is_some() && self.chiamato.is_none() && !self.in_gioco && !self.user_hidden && di_passaggio(unsafe { GetForegroundWindow() })
    }

    /// Lo si sta ancora usando? Conta i giri in cui non lo tocca nessuno.
    fn finito_di_usare(&mut self) -> bool {
        let usato = self.cursor_inside || self.is_expanded(false) || self.motion.hud_remaining > 0.0;
        let Some(c) = &mut self.chiamato else { return false };
        c.fermo = if usato { 0 } else { c.fermo + 1 };
        c.basta || c.fermo >= 4
    }

    /// Torna nascosto. Restituisce a chi ridare la tastiera, se l'aveva il notch.
    fn torna_su(&mut self) -> Option<HWND> {
        let c = self.chiamato.take()?;
        (self.in_gioco, self.spinge) = (true, u8::MAX);
        (self.hover_dwell_since, self.leave_grace_since) = (None, None);
        (self.cursor_inside, self.expanded_hover, self.hovered_hit) = (false, false, None);
        self.motion.set_cursor(0.0, 0.0, false);
        self.motion.risali();
        self.ensure_anim_timer();
        (unsafe { GetForegroundWindow() } == self.hwnd).then_some(c.sopra)
    }

    /// Chiuso apposta mentre era sopra a qualcosa: sparisce subito, senza aspettare che il mouse se ne vada.
    fn basta(&mut self) {
        if let Some(c) = &mut self.chiamato {
            c.basta = true;
            self.expanded_hover = false;
            self.ensure_anim_timer();
        }
    }

    fn apri_notifiche(&mut self) {
        self.notif_panel_open = true;
        self.motion.notif_scroll.snap(0.0);
        let _ = self.cmd_tx.send(BackendCommand::MarkNotificationsRead);
    }

    fn is_expanded(&self, pinned: bool) -> bool {
        !self.in_gioco && !testo::in_corso() && (pinned && self.chiamato.is_none() || self.motion.trascina || self.motion.scrive.is_some() || self.expanded_hover || self.anteprima.is_some() || self.drag_mode != DragMode::None)
    }

    /// I file che corrispondono al punto premuto sul ripiano.
    fn presi(&self, id: HitId) -> Vec<ripiano::Voce> {
        let voci = self.data.lock().map(|g| g.ripiano.clone()).unwrap_or_default();
        if id == HitId::RipTutti {
            return voci;
        }
        let posto = HitId::RIPIANO.iter().position(|h| *h == id);
        let cercato = posto.and_then(|s| self.renderer.ripiano_in_vista[s]);
        voci.into_iter().filter(|v| Some(v.id) == cercato).collect()
    }

    /// Fa partire i fotogrammi, uno per aggiornamento del monitor. Da fermo non gira nulla.
    fn ensure_anim_timer(&mut self) {
        if !self.anim_timer_on {
            self.motion.reset_clock();
            self.anim_timer_on = true;
            self.saltati = 0;
            metronomo(true);
        }
    }

    fn stop_anim_timer_if_idle(&mut self, should_run: bool) {
        if !should_run && self.anim_timer_on {
            metronomo(false);
            self.anim_timer_on = false;
        }
    }

    /// Battito del monitor. Quando si muove poco se ne salta qualcuno: vedi `da_saltare`.
    fn battito(&mut self) {
        if self.saltati < self.lento {
            self.saltati += 1;
            return;
        }
        self.saltati = 0;
        #[cfg(feature = "banco")]
        let t0 = Instant::now();
        self.tick_and_present();
        #[cfg(feature = "banco")]
        banco::vivo_fotogramma(t0, self.anim_timer_on, self.lento > 0);
    }

    /// Sposta la finestra dei clic sulle forme di arrivo.
    fn aggiorna_area(&mut self) {
        let s = self.renderer.scale;
        let (sinistra, destra, fondo) = self.renderer.area_pixel();
        let q = RECT { left: self.win_x + sinistra, top: self.win_y, right: self.win_x + destra, bottom: self.win_y + fondo };
        if q != self.area {
            self.area = q;
            let (w, h) = (q.right - q.left, q.bottom - q.top);
            unsafe {
                let raggio = (h).min((60.0 * s) as i32);
                let _ = SetWindowRgn(self.hwnd, CreateRoundRectRgn(0, -raggio, w + 1, h + 1, raggio, raggio), false);
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, q.left, q.top, w, h, SWP_NOACTIVATE);
            }
        }
    }

    fn send_backdrop_region(&self) {
        let (pw, ph) = self.renderer.phys_size();
        let _ = self.cmd_tx.send(BackendCommand::SetBackdropRegion {
            x: self.win_x,
            y: self.win_y,
            w: pw.max(1) as u32,
            h: ph.max(1) as u32,
        });
    }

    fn sync_backdrop_active(&self) {
        // In gioco niente cattura dello schermo: il vetro diventa scuro e non pesa sui fotogrammi
        let in_partita = self.in_gioco || self.chiamato.is_some() && gioco::E_UN_GIOCO.load(Ordering::Relaxed);
        let active = self.vetro_vivo && !self.user_hidden && !in_partita;
        let _ = self.cmd_tx.send(BackendCommand::SetBackdropActive(active));
    }

    fn tick_and_present(&mut self) {
        let now = Instant::now();
        self.scorda_bolla();
        if self.motion.scrive.is_some() && (self.tab != ActiveTab::Timer || self.notif_panel_open || self.user_hidden || self.in_gioco) {
            self.smetti_di_scrivere();
        }
        if self.dalla_bolla.is_some() {
            // Sceso sulle righe: da qui in poi vale come sempre. Appena premuto non sono ancora sotto alla pillola
            if self.motion.piano > 0.0 && self.motion.avviso_cliccabile() {
                self.dalla_bolla = None;
            }
            self.hover_dwell_since = None;
        }
        if let Some(dwell) = self.hover_dwell_since {
            if !self.puo_aprire() {
                self.hover_dwell_since = None;
            } else if now.duration_since(dwell).as_millis() >= self.quanto_fermo() {
                self.hover_dwell_since = None;
                self.expanded_hover = true;
            }
        }
        if self.drag_mode == DragMode::None {
            if let Some(grace) = self.leave_grace_since {
                if now.duration_since(grace).as_millis() >= LEAVE_GRACE_MS {
                    self.leave_grace_since = None;
                    self.expanded_hover = false;
                    self.hovered_hit = None;
                }
            }
        } else {
            self.leave_grace_since = None;
        }

        let snapshot = self.data.lock().map(|g| g.clone()).unwrap_or_default();
        let expanded = self.is_expanded(snapshot.config.pinned);
        if !expanded && self.motion.expand_t.pos < 0.02 {
            // La prossima volta si riparte dalle schede, non da dove si era finiti
            self.notif_panel_open = false;
            if snapshot.config.schede.casa {
                self.tab = ActiveTab::Casa;
            }
            if !snapshot.config.mostra(self.tab) {
                self.tab = ActiveTab::ControlCenter;
            }
        }
        // Arrivate con l'elenco aperto: sono già sotto gli occhi
        let seq = snapshot.notifications.latest_seq;
        if expanded && self.notif_panel_open && snapshot.notifications.unread_count > 0 && self.segnate != seq {
            self.segnate = seq;
            let _ = self.cmd_tx.send(BackendCommand::MarkNotificationsRead);
        }
        let posto = self.hovered_hit.and_then(|h| HitId::NOTIFICA.iter().chain(&HitId::NOTIFICA_VIA).position(|x| *x == h));
        self.motion.sopra = posto.and_then(|p| self.renderer.visible_notif_ids[p % animation::SLOT]);

        let dragging_vol = matches!(self.drag_mode, DragMode::CcVolume | DragMode::MediaVolume);
        let dragging_bright = self.drag_mode == DragMode::Brightness;
        let dragging_mic = self.drag_mode == DragMode::MicVolume;

        self.motion.sync_targets(
            expanded,
            self.tab,
            self.notif_panel_open,
            self.mixer_open,
            dragging_vol,
            dragging_bright,
            dragging_mic,
            &snapshot,
            self.scrub_override,
            self.vol_override,
            self.bright_override,
            self.mic_override,
        );
        self.motion
            .step(self.hovered_hit, self.cursor_inside, &snapshot);

        if !self.user_hidden && !self.fullscreen_hidden {
            self.renderer.render_and_present(
                self.win_x,
                self.win_y - (self.motion.su.pos.max(0.0) * SALITA * self.renderer.scale) as i32,
                self.tab,
                self.notif_panel_open,
                self.mixer_open,
                self.app_vol_override,
                &self.motion,
                &snapshot,
            );
            self.last_present = now;
            self.aggiorna_area();
        }

        let pending_timers = self.hover_dwell_since.is_some()
            || self.leave_grace_since.is_some()
            || self.drag_mode != DragMode::None;
        let keep_running = !self.user_hidden
            && !self.fullscreen_hidden
            && (pending_timers || self.motion.is_animating(&snapshot));
        self.lento = if pending_timers || self.cursor_inside { 0 } else { self.motion.da_saltare(&snapshot).max(self.in_gioco as u8) };
        if RISPARMIA.load(Ordering::Relaxed) {
            self.lento = self.lento.max(animation::passo_risparmio());
        }
        processi::guarda(guarda_sistema(self, expanded));
        self.stop_anim_timer_if_idle(keep_running);
    }

    fn update_slider_drag(&mut self, x_dip: f32, commit: bool) {
        match self.drag_mode {
            DragMode::CcVolume => {
                if let Some(r) = self.renderer.cc_vol_slider_rect {
                    self.tendi(0, x_dip, r, 24.0, commit);
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    self.vol_override = if commit { None } else { Some(ratio) };
                    let _ = self.cmd_tx.send(BackendCommand::SetVolume(ratio));
                }
            }
            DragMode::MediaVolume => {
                if let Some(r) = self.renderer.vol_slider_rect {
                    self.tendi(0, x_dip, r, 0.0, commit);
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    self.vol_override = if commit { None } else { Some(ratio) };
                    let _ = self.cmd_tx.send(BackendCommand::SetVolume(ratio));
                }
            }
            DragMode::Brightness => {
                if let Some(r) = self.renderer.cc_bright_slider_rect {
                    self.tendi(1, x_dip, r, 24.0, commit);
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    self.bright_override = if commit { None } else { Some(ratio) };
                    let _ = self.cmd_tx.send(BackendCommand::SetBrightness(ratio));
                }
            }
            DragMode::MicVolume => {
                if let Some(r) = self.renderer.cc_mic_slider_rect {
                    self.tendi(2, x_dip, r, 24.0, commit);
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    self.mic_override = if commit { None } else { Some(ratio) };
                    let _ = self.cmd_tx.send(BackendCommand::SetMicVolume(ratio));
                }
            }
            DragMode::AppVolume(slot, pid) => {
                if let Some(Some((_, r))) = self.renderer.cc_app_slider_rects.get(slot) {
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    self.app_vol_override = if commit { None } else { Some((pid, ratio)) };
                    let _ = self.cmd_tx.send(BackendCommand::SetAppVolume(pid, ratio));
                }
            }
            DragMode::Scrubber => {
                if let Some(r) = self.renderer.scrubber_rect {
                    let ratio = ((x_dip - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                    if commit {
                        self.scrub_override = None;
                        let _ = self.cmd_tx.send(BackendCommand::MediaSeekRatio(ratio));
                    } else {
                        self.scrub_override = Some(ratio);
                    }
                }
            }
            DragMode::Notifica => {
                let Some(t) = &mut self.tirata else { return };
                let dx = x_dip - t.da;
                t.mossa |= dx.abs() > 6.0;
                if !commit {
                    let dt = t.quando.elapsed().as_secs_f32();
                    if dt > 0.012 {
                        t.al_secondo += ((x_dip - t.ultimo) / dt - t.al_secondo) * 0.5;
                        (t.ultimo, t.quando) = (x_dip, Instant::now());
                    }
                    if t.mossa {
                        self.motion.pile.tira(t.id, dx);
                    }
                    return;
                }
                let t = self.tirata.take().unwrap();
                // Ferma da un po' prima di lasciarla: il colpo non conta più
                let v = if t.quando.elapsed().as_millis() > 90 { 0.0 } else { t.al_secondo };
                if !t.mossa {
                    self.premi_notifica(t.id);
                } else if !t3::e_riga(t.id) && pile::si_toglie(dx, v) {
                    self.motion.pile.lascia(t.id, Some(dx));
                    self.togli_notifica(t.id);
                } else {
                    self.motion.pile.lascia(t.id, None);
                }
            }
            DragMode::Anello => {
                let Some((cx, cy)) = self.renderer.anello.filter(|_| !commit) else { return };
                let (x, y) = self.last_mouse_dip;
                let m = animation::giro(self.minuti_prima, (x - cx).atan2(cy - y));
                if self.minuti_prima != Some(m) {
                    self.minuti_prima = Some(m);
                    self.imposta_durata(m * 60);
                }
            }
            DragMode::None => {}
        }
    }

    /// Clic su una notifica: apre la sua pila, oppure porta a chi l'ha mandata.
    fn premi_notifica(&mut self, id: u64) {
        match self.motion.pile.pila(id) {
            Some(app) => (self.motion.pile.aperta, self.motion.pile.in_cima) = (Some(app), true),
            None => {
                let _ = self.cmd_tx.send(BackendCommand::ActivateNotificationApp(id));
            }
        }
    }

    /// Su una pila chiusa vale per tutte.
    fn togli_notifica(&mut self, id: u64) {
        for i in self.motion.pile.pila(id).map_or(vec![id], |a| self.motion.pile.di_app(&a)) {
            let _ = self.cmd_tx.send(BackendCommand::DismissNotification(i));
        }
    }

    /// Una barra tirata oltre la fine cede un po'. `margine`: quanto sporge la barra dalla parte che si trascina.
    fn tendi(&mut self, quale: usize, x: f32, r: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, margine: f32, commit: bool) {
        let oltre = (x - r.right - margine).max(0.0) - (r.left - margine - x).max(0.0);
        let t = &mut self.motion.tiro[quale];
        if commit {
            t.regola(0.42, 0.5);
            t.set_target(0.0);
        } else {
            t.regola(0.16, 1.0);
            t.set_target(oltre.signum() * pile::tende(oltre.abs(), 9.0));
        }
    }

    fn handle_tray_event(&mut self, ev: TrayMenuEvent) -> DeferredWindowOp {
        match ev {
            TrayMenuEvent::ToggleVisible => {
                self.user_hidden = !self.user_hidden;
                let exclude = self
                    .data
                    .lock()
                    .map(|g| !g.config.capturable)
                    .unwrap_or(true);
                if self.user_hidden {
                    self.sync_backdrop_active();
                    self.stop_anim_timer_if_idle(false);
                }
                DeferredWindowOp::Show(!self.user_hidden, exclude)
            }
            TrayMenuEvent::TogglePin => {
                let cur_pin = self
                    .data
                    .lock()
                    .map(|g| g.config.pinned)
                    .unwrap_or(false);
                let next_pin = !cur_pin;
                if let Ok(mut g) = self.data.lock() {
                    g.config.pinned = next_pin;
                }
                let _ = self.cmd_tx.send(BackendCommand::SetPinned(next_pin));
                self.ensure_anim_timer();
                self.tick_and_present();
                DeferredWindowOp::None
            }
            // Lo stato è occupato: la finestra si apre al prossimo messaggio
            TrayMenuEvent::Impostazioni => {
                unsafe {
                    let _ = PostMessageW(self.hwnd, WM_FINESTRA, WPARAM(0), LPARAM(0));
                }
                DeferredWindowOp::None
            }
            TrayMenuEvent::Aggiorna => {
                unsafe {
                    let _ = PostMessageW(self.hwnd, WM_FINESTRA, WPARAM(1), LPARAM(0));
                }
                DeferredWindowOp::None
            }
            TrayMenuEvent::Restart => DeferredWindowOp::RestartAndDestroy,
            TrayMenuEvent::Exit => DeferredWindowOp::Destroy,
        }
    }

    fn prepare_recenter_and_resize(&mut self) -> (i32, i32, i32, i32) {
        let (pillola, pannello, schermo) = self.data.lock().map(|g| (g.config.scala_pillola, g.config.scala, g.config.schermo.clone())).unwrap_or((100, 100, String::new()));
        let (dove, dpi) = schermi::prendi(&schermo);
        self.renderer.misura(dpi, pillola, pannello);
        let (pw, ph) = self.renderer.phys_size();
        (self.win_x, self.win_y) = (in_mezzo(dove, pw), dove.top);
        self.send_backdrop_region();
        (self.win_x, self.win_y, pw, ph)
    }
}

unsafe fn run_deferred_window_op(hwnd: HWND, op: DeferredWindowOp) {
    match op {
        DeferredWindowOp::None => {}
        DeferredWindowOp::Show(visible, exclude) => {
            set_window_visible_safe(hwnd, visible, exclude, true);
            if visible {
                UI.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ui) = guard.as_mut() {
                            ui.sync_backdrop_active();
                            let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                        }
                    }
                });
            }
        }
        DeferredWindowOp::SetCaptureExclusion(exclude) => {
            monitors::set_capture_exclusion(vista(), false);
            if exclude {
                monitors::set_capture_exclusion(vista(), true);
            }
            UI.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ui) = guard.as_ref() {
                        let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                    }
                }
            });
        }
        DeferredWindowOp::RestartAndDestroy => {
            monitors::restart_self();
            let _ = DestroyWindow(hwnd);
        }
        DeferredWindowOp::Destroy => {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn in_mezzo(schermo: RECT, larga: i32) -> i32 {
    (schermo.left + schermo.right - larga) / 2
}

/// Rimette il notch al suo posto: è cambiato lo schermo, la risoluzione o la dimensione scelta.
unsafe fn apply_recenter_and_resize() {
    let info = UI.with(|cell| {
        cell.try_borrow_mut().ok().and_then(|mut g| {
            g.as_mut().map(|ui| {
                let r = ui.prepare_recenter_and_resize();
                let visible = !ui.user_hidden && !ui.fullscreen_hidden;
                let exclude = ui
                    .data
                    .lock()
                    .map(|d| !d.config.capturable)
                    .unwrap_or(true);
                (r, visible, exclude)
            })
        })
    });
    if let Some(((win_x, win_y, pw, ph), visible, exclude)) = info {
        let _ = SetWindowPos(vista(), HWND_TOPMOST, win_x, win_y, pw, ph, SWP_NOACTIVATE);
        aggiorna_periodo();
        if visible {
            reset_dwm_capture_affinity(exclude, false);
        }
        UI.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(ui) = guard.as_mut() {
                    let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                    ui.ensure_anim_timer();
                    ui.tick_and_present();
                }
            }
        });
    }
}

unsafe fn show_tray_menu_and_handle(hwnd: HWND) {
    // Snapshot state and release UI borrow BEFORE TrackPopupMenu pumps modal messages!
    let snapshot = UI.with(|cell| {
        cell.try_borrow().ok().and_then(|guard| {
            guard.as_ref().map(|ui| {
                let (cfg, nuova) = ui.data.lock().map(|g| (g.config.clone(), g.novita.uscita.as_ref().map(|u| u.versione.clone()))).unwrap_or_default();
                (ui.user_hidden, cfg, nuova)
            })
        })
    });
    if let Some((user_hidden, cfg, nuova)) = snapshot {
        if let Some(ev) = monitors::tray_context_menu(hwnd, user_hidden, &cfg, nuova.as_deref()) {
            let op = UI.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut g| g.as_mut().map(|ui| ui.handle_tray_event(ev)))
                    .unwrap_or(DeferredWindowOp::None)
            });
            run_deferred_window_op(hwnd, op);
        }
    }
}

unsafe extern "system" fn proc_vista(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// Periodo di aggiornamento del monitor, per avanzare le molle a passi regolari.
fn aggiorna_periodo() {
    animation::imposta_periodo(1.0 / schermi::hertz().clamp(30, 500) as f32);
}

/// Riassunto di ciò che si vede da fermi: se non cambia, non si ridisegna.
fn firma(d: &state::AppData, aperto: bool) -> String {
    let base = format!(
        "{}|{}|{}|{}|{:?}|{:?}|{}|{}|{:?}|{:?}",
        d.clock_hhmm, voci::scritto(&voci::fila(d)), d.notifications.unread_count, d.media.playing,
        d.config.style, d.config.glass_theme, d.config.pinned, d.timer.running, d.in_uso, parole::adesso(d),
    );
    let t3: String = d.t3.iter().map(|l| format!("{}{}{}{}", l.thread, l.aspetta, l.titolo, l.chi)).collect();
    let finite: String = d.finite.iter().map(|f| format!("{}{}", f.lavoro.thread, f.fine)).collect();
    let base = format!("{base}|{t3}|{finite}|{:?}|{}|{}", d.notturna, d.silenzio, d.sveglio);
    if !aperto {
        return base;
    }
    // Con l'elenco aperto scorre anche il tempo delle conversazioni
    let ora = if d.t3.is_empty() && d.finite.is_empty() { 0 } else { t3::adesso() };
    format!(
        "{base}|{ora}|{}|{}|{:?}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|{}|{}|{:.2}|{}|{:.2}|{}",
        d.gpu.temp_c, d.weather.temp_c, d.cpu_temp, d.cpu_pct, d.gpu.util_pct, d.ram_used_gb, d.net_down_mbps, d.net_up_mbps, d.media.title, d.media.artist,
        d.media.position_secs as i32, d.timer.remaining_secs, d.audio.volume, d.audio.muted, d.brightness.level,
        d.audio.sessions.iter().map(|s| format!("{}{:.2}{}", s.pid, s.volume, s.muted)).collect::<String>(),
    )
}

/// Vedi `UiState::da_tenere`.
unsafe fn tieni_il_posto(hwnd: HWND) {
    let mut sopra = None;
    con_ui(|ui| sopra = ui.sotto.filter(|_| ui.da_tenere()));
    let Some(sopra) = sopra else { return };
    let _ = SetForegroundWindow(hwnd);
    if GetForegroundWindow() != hwnd {
        // Windows lo concede solo a chi ha appena ricevuto o mandato un tasto: questo non vuol dire niente per nessuno
        monitors::tasto_a_vuoto();
        let _ = SetForegroundWindow(hwnd);
    }
    if GetForegroundWindow() == hwnd {
        let _ = SetFocus(hwnd);
        con_ui(|ui| ui.chiamato = Some(Chiamato { sopra, preso: true, fermo: 0, basta: false }));
    }
}

fn con_ui(f: impl FnOnce(&mut UiState)) {
    UI.with(|c| {
        if let Some(ui) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
            f(ui);
        }
    });
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wnd_proc_inner(hwnd, msg, wparam, lparam)
    })) {
        Ok(res) => res,
        Err(_) => LRESULT(0),
    }
}

unsafe fn wnd_proc_inner(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tb_created = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
    if tb_created != 0 && msg == tb_created {
        monitors::tray_add(hwnd, WM_TRAY);
        return LRESULT(0);
    }

    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        ui.tick_and_present();
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);

            // Un file premuto e poi mosso: si porta fuori. Lo stato va lasciato libero, il trascinamento può durare.
            let fuori = UI.with(|cell| {
                let mut guard = cell.try_borrow_mut().ok()?;
                let ui = guard.as_mut()?;
                let (id, px, py) = ui.presa?;
                let (mx, my) = mouse_dip(ui);
                if (mx - px).hypot(my - py) < 5.0 {
                    return None;
                }
                ui.presa = None;
                ui.cursor_inside = false;
                ui.hovered_hit = None;
                ui.motion.set_cursor(0.0, 0.0, false);
                // Il pannello si toglie di mezzo mentre si cerca dove lasciare il file
                ui.leave_grace_since = Some(Instant::now());
                ui.ensure_anim_timer();
                Some((ui.data.clone(), ui.presi(id)))
            });
            if let Some((data, voci)) = fuori {
                let _ = ReleaseCapture();
                ripiano::porta_fuori(hwnd, &data, &voci);
                return LRESULT(0);
            }

            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        let (mx, my) = mouse_dip(ui);
                        ui.last_mouse_dip = (mx, my);
                        // Un avviso sceso sopra a un video: toccandolo si usa come sempre
                        if ui.in_gioco && !ui.fullscreen_hidden {
                            ui.vieni();
                        }

                        if ui.drag_mode != DragMode::None {
                            ui.motion.set_cursor(mx, my, true);
                            ui.update_slider_drag(mx, false);
                            ui.ensure_anim_timer();
                            return;
                        }

                        // La finestra dei clic ha già la forma giusta: se arriva un movimento, siamo dentro
                        let inside = true;
                        ui.motion.set_cursor(mx, my, inside);

                        if inside {
                            ui.leave_grace_since = None;
                            if !ui.cursor_inside {
                                ui.cursor_inside = true;
                                ui.scorda_bolla();
                                if ui.da_tenere() {
                                    let _ = PostMessageW(hwnd, WM_TIENI, WPARAM(0), LPARAM(0));
                                }
                            }
                        } else if ui.cursor_inside {
                            ui.cursor_inside = false;
                            ui.hover_dwell_since = None;
                            if ui.expanded_hover && ui.leave_grace_since.is_none() {
                                ui.leave_grace_since = Some(Instant::now());
                            }
                        }

                        let new_hit = if inside {
                            ui.renderer
                                .hit_zones
                                .iter()
                                .rev()
                                .find(|z| z.contains(mx, my))
                                .map(|z| z.id)
                        } else {
                            None
                        };
                        ui.hovered_hit = new_hit;
                        // Finché si muove sta andando da qualche parte: si conta da quando si ferma.
                        // Sulle bolle e sugli avvisi il pannello non si apre: restano lì per il clic
                        if !ui.puo_aprire() {
                            ui.hover_dwell_since = None;
                        } else if ui.hover_dwell_since.is_none() || (mx - ui.fermo.0).hypot(my - ui.fermo.1) > FERMO {
                            (ui.hover_dwell_since, ui.fermo) = (Some(Instant::now()), (mx, my));
                        }
                        ui.ensure_anim_timer();
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        ui.cursor_inside = false;
                        ui.scorda_bolla();
                        ui.hover_dwell_since = None;
                        if ui.drag_mode == DragMode::None {
                            ui.motion.set_cursor(0.0, 0.0, false);
                            ui.hovered_hit = None;
                            if ui.expanded_hover && ui.leave_grace_since.is_none() {
                                ui.leave_grace_since = Some(Instant::now());
                            }
                            ui.ensure_anim_timer();
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let mut need_capture = false;
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        let (mx, my) = mouse_dip(ui);
                        ui.last_mouse_dip = (mx, my);
                        ui.leave_grace_since = None;
                        ui.hover_dwell_since = None;

                        let hit = ui
                            .renderer
                            .hit_zones
                            .iter()
                            .rev()
                            .find(|z| z.contains(mx, my))
                            .map(|z| z.id);

                        // L'avviso è rientrato proprio mentre si cliccava: il clic era per lui
                        let hit = match ui.motion.appena_finito().filter(|_| hit.is_none() && !ui.expanded_hover) {
                            Some(TransientHudKind::Notification) => Some(HitId::NotifPopupOpen),
                            Some(TransientHudKind::Evento) if ui.motion.evento.as_ref().is_some_and(|e| e.tipo != eventi::Tipo::T3Aspetta && e.dove() != eventi::Dove::Niente) => Some(HitId::Avviso),
                            _ => hit,
                        };

                        // Handle live Notification Popup Banner click/dismiss while collapsed!
                        if let Some(id) = hit {
                            if id == HitId::NotifPopupDismiss {
                                ui.motion.trigger_press(id, mx, my);
                                if let Some(ref n) = ui.motion.popup_notif {
                                    let _ = ui.cmd_tx.send(BackendCommand::DismissNotification(n.id));
                                }
                                ui.motion.dismiss_hud();
                                ui.premuto();
                                ui.ensure_anim_timer();
                                ui.tick_and_present();
                                return;
                            }
                            if id == HitId::NotifPopupOpen {
                                ui.motion.trigger_press(id, mx, my);
                                ui.motion.dismiss_hud();
                                ui.premuto();
                                if let Some(n) = &ui.motion.popup_notif {
                                    let _ = ui.cmd_tx.send(BackendCommand::ActivateNotificationApp(n.id));
                                }
                                ui.ensure_anim_timer();
                                ui.tick_and_present();
                                return;
                            }
                        }

                        if hit == Some(HitId::Avviso) {
                            ui.motion.trigger_press(HitId::Avviso, mx, my);
                            ui.motion.dismiss_hud();
                            ui.premuto();
                            if let Some(e) = ui.motion.evento.clone() {
                                ui.vai_dove(e.dove(), hwnd);
                            }
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }

                        let scelta = HitId::SCELTA.iter().position(|h| Some(*h) == hit);
                        if scelta.is_some() || matches!(hit, Some(HitId::RispSi | HitId::RispNo)) {
                            let detto = scelta.map_or(if hit == Some(HitId::RispSi) { richiesta::SI } else { richiesta::NO }.to_string(), |i| i.to_string());
                            if let Some((thread, a)) = ui.motion.a_chi_rispondere() {
                                ui.motion.trigger_press(hit.unwrap(), mx, my);
                                attese::rispondi(&thread, &a, &detto, &ui.data);
                            }
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }
                        // Leggere tutto è come premere la riga
                        let hit = if hit == Some(HitId::RispVai) { Some(HitId::Attesa0) } else { hit };
                        if let Some(i) = HitId::ATTESA.iter().position(|h| Some(*h) == hit) {
                            ui.motion.trigger_press(HitId::ATTESA[i], mx, my);
                            if let Some(a) = ui.motion.attese.get(i) {
                                ui.vai_da(&a.lavoro.thread);
                            }
                            ui.motion.dismiss_hud();
                            ui.premuto();
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }
                        if hit == Some(HitId::AttesaAltri) {
                            ui.motion.dismiss_hud();
                            ui.apri_notifiche();
                            ui.expanded_hover = true;
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }

                        if let Some(i) = HitId::BOLLE.iter().position(|h| Some(*h) == hit) {
                            ui.motion.trigger_press(HitId::BOLLE[i], mx, my);
                            ui.clic_bolla(i);
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }

                        let pinned = ui.data.lock().map(|g| g.config.pinned).unwrap_or(false);
                        if !ui.is_expanded(pinned) && ui.motion.expand_t.pos < 0.45 {
                            ui.expanded_hover = true;
                            ui.motion.w.impulse(75.0);
                            ui.motion.trigger_press(HitId::TabControl, mx, my);
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                            return;
                        }

                        if let Some(id) = hit {
                            ui.motion.trigger_press(id, mx, my);
                            if id != HitId::TimerScrivi {
                                ui.smetti_di_scrivere();
                            }
                            match id {
                                HitId::TabCasa => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Casa;
                                }
                                HitId::Casa0 | HitId::Casa1 | HitId::Casa2 | HitId::Casa3 => {
                                    let porta = ui.data.lock().ok().and_then(|g| {
                                        let i = casa::casella(id)?;
                                        Some((casa::porta(&g, i)?, casa::e_meteo(&g, i)))
                                    });
                                    if let Some((t, meteo)) = porta {
                                        ui.tab = t;
                                        if meteo {
                                            (ui.motion.dentro, ui.motion.previsioni) = (true, true);
                                        }
                                    }
                                }
                                HitId::Ag0 | HitId::Ag1 | HitId::Ag2 | HitId::Ag3 | HitId::Ag4 | HitId::Ag5 => {
                                    let i = HitId::AGENTE.iter().position(|h| *h == id).unwrap_or(0);
                                    let quale = ui.data.lock().ok().and_then(|g| g.agenti.get(i).map(|a| a.chiave()));
                                    if let Some(k) = quale {
                                        ui.cambia_config(|c| voci::tieni_agente(c, k));
                                    }
                                }
                                HitId::CasaBrano => ui.tab = ActiveTab::Media,
                                HitId::TabControl => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::ControlCenter;
                                }
                                HitId::TabMedia => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Media;
                                }
                                HitId::TabMonitor => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Monitor;
                                }
                                HitId::TabTimer => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Timer;
                                }
                                HitId::TabFile => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::File;
                                    ripiano::controlla(&ui.data);
                                }
                                HitId::Rip0 | HitId::Rip1 | HitId::Rip2 | HitId::Rip3 | HitId::Rip4 | HitId::RipTutti => {
                                    ui.presa = Some((id, mx, my));
                                    need_capture = true;
                                }
                                HitId::RipVia0 | HitId::RipVia1 | HitId::RipVia2 | HitId::RipVia3 | HitId::RipVia4 => {
                                    let posto = HitId::RIPIANO_VIA.iter().position(|h| *h == id);
                                    if let Some(v) = posto.and_then(|s| ui.renderer.ripiano_in_vista[s]) {
                                        ripiano::togli(&ui.data, v);
                                    }
                                }
                                HitId::Citta => luogo::chiedi(),
                                HitId::TabAppunti => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Appunti;
                                }
                                HitId::TabAgenti => {
                                    ui.notif_panel_open = false;
                                    ui.tab = ActiveTab::Agenti;
                                }
                                HitId::Rit0 | HitId::Rit1 | HitId::Rit2 | HitId::Rit3 => {
                                    let posto = HitId::RITAGLIO.iter().position(|h| *h == id);
                                    if let Some(v) = posto.and_then(|s| ui.renderer.ritagli_in_vista[s]) {
                                        appunti::rimetti(v);
                                        ui.motion.copiato = Some((v, 0.0));
                                    }
                                }
                                HitId::RitVia0 | HitId::RitVia1 | HitId::RitVia2 | HitId::RitVia3 => {
                                    let posto = HitId::RITAGLIO_VIA.iter().position(|h| *h == id);
                                    if let Some(v) = posto.and_then(|s| ui.renderer.ritagli_in_vista[s]) {
                                        appunti::togli(&ui.data, v);
                                    }
                                }
                                HitId::RitSvuota => appunti::svuota(&ui.data),
                                HitId::Ingranaggio | HitId::ImpTutte => {
                                    ui.expanded_hover = false;
                                    let _ = PostMessageW(hwnd, WM_FINESTRA, WPARAM(0), LPARAM(0));
                                }
                                HitId::Silenzio => {
                                    if let Ok(mut g) = ui.data.lock() {
                                        g.silenzio = !g.silenzio;
                                    }
                                }
                                HitId::Sveglio => {
                                    let si = ui.data.lock().map(|mut g| {
                                        g.sveglio = !g.sveglio;
                                        g.sveglio
                                    }).unwrap_or(false);
                                    let _ = ui.cmd_tx.send(BackendCommand::Sveglio(si));
                                }
                                HitId::ProcApri | HitId::MeteoApri => {
                                    ui.tab = ActiveTab::Monitor;
                                    (ui.motion.dentro, ui.motion.previsioni) = (true, id == HitId::MeteoApri);
                                }
                                HitId::ProcNome0 | HitId::ProcNome1 | HitId::ProcNome2 | HitId::ProcNome3 => {
                                    let posto = HitId::PROC_NOME.iter().position(|h| *h == id).unwrap_or(0);
                                    if let Some((nome, _)) = ui.renderer.processi_in_vista[posto].clone() {
                                        let _ = ui.cmd_tx.send(BackendCommand::Finestra(finestre::Chi::Programma(nome)));
                                        ui.expanded_hover = false;
                                    }
                                }
                                HitId::CcApp0 | HitId::CcApp1 | HitId::CcApp2 => {
                                    let posto = HitId::APP.iter().position(|h| *h == id).unwrap_or(0);
                                    let app = ui.data.lock().ok().and_then(|g| g.audio.sessions.get(posto).map(|s| (s.pid, s.name.clone())));
                                    if let Some((pid, nome)) = app {
                                        let _ = ui.cmd_tx.send(BackendCommand::Finestra(finestre::Chi::Pid(pid, nome)));
                                        ui.expanded_hover = false;
                                    }
                                }
                                HitId::MediaApri => {
                                    ui.vai_al_lettore();
                                    ui.expanded_hover = false;
                                }
                                HitId::ProcEsci => ui.motion.dentro = false,
                                HitId::ProcCpu | HitId::ProcRam => {
                                    processi::PER_RAM.store(id == HitId::ProcRam, Ordering::Relaxed);
                                    if let Ok(mut g) = ui.data.lock() {
                                        g.processi.clear();
                                    }
                                    processi::guarda(false);
                                }
                                HitId::ProcVia0 | HitId::ProcVia1 | HitId::ProcVia2 | HitId::ProcVia3 => {
                                    let posto = HitId::PROC_VIA.iter().position(|h| *h == id).unwrap_or(0);
                                    let p = ui.renderer.processi_in_vista[posto].clone();
                                    if let Some((nome, fase)) = p {
                                        let _ = ui.cmd_tx.send(BackendCommand::ChiudiProcesso(nome.clone(), fase));
                                        if let Ok(mut g) = ui.data.lock() {
                                            g.processi.iter_mut().filter(|p| p.nome == nome).for_each(|p| p.fase = processi::Fase::Chiede);
                                        }
                                    }
                                }
                                HitId::MinutiPiu => ui.gira_durata(1),
                                HitId::MinutiMeno => ui.gira_durata(-1),
                                HitId::RipSvuota => ripiano::svuota(&ui.data),
                                HitId::NotifBellToggle if ui.notif_panel_open => ui.notif_panel_open = false,
                                HitId::NotifBellToggle => ui.apri_notifiche(),
                                HitId::PinToggle => {
                                    let next_pin = ui
                                        .data
                                        .lock()
                                        .map(|g| !g.config.pinned)
                                        .unwrap_or(true);
                                    if let Ok(mut g) = ui.data.lock() {
                                        g.config.pinned = next_pin;
                                    }
                                    let _ = ui.cmd_tx.send(BackendCommand::SetPinned(next_pin));
                                }
                                // Notification Center actions
                                HitId::PilaChiudi => ui.motion.pile.aperta = None,
                                HitId::PilaVia => {
                                    for i in ui.motion.pile.aperta.clone().map(|a| ui.motion.pile.di_app(&a)).unwrap_or_default() {
                                        let _ = ui.cmd_tx.send(BackendCommand::DismissNotification(i));
                                    }
                                }
                                HitId::NotifClearAll => {
                                    ui.motion.notif_scroll.set_target(0.0);
                                    let _ = ui.cmd_tx.send(BackendCommand::ClearAllNotifications);
                                }
                                HitId::NotifWinCenter => {
                                    ui.expanded_hover = false;
                                    let _ = ui.cmd_tx.send(BackendCommand::OpenActionCenter);
                                }
                                _ if HitId::NOTIFICA.contains(&id) => {
                                    let s = HitId::NOTIFICA.iter().position(|h| *h == id).unwrap_or(0);
                                    // Se si muove la si tira via, se no al rilascio è un clic
                                    if let Some(id) = ui.renderer.visible_notif_ids[s] {
                                        ui.tirata = Some(Tirata { id, da: mx, mossa: false, ultimo: mx, quando: Instant::now(), al_secondo: 0.0 });
                                        ui.drag_mode = DragMode::Notifica;
                                        need_capture = true;
                                    }
                                }
                                _ if HitId::NOTIFICA_VIA.contains(&id) => {
                                    let s = HitId::NOTIFICA_VIA.iter().position(|h| *h == id).unwrap_or(0);
                                    if let Some(nid) = ui.renderer.visible_notif_ids[s] {
                                        ui.togli_notifica(nid);
                                    }
                                }
                                // Control Center interactions
                                HitId::CcVolMute | HitId::VolMuteBtn => {
                                    let _ = ui.cmd_tx.send(BackendCommand::ToggleMute);
                                }
                                HitId::CcVolSlider => {
                                    ui.drag_mode = DragMode::CcVolume;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                HitId::CcMixerToggle => {
                                    ui.mixer_open = !ui.mixer_open;
                                }
                                HitId::CcBrightSlider => {
                                    ui.drag_mode = DragMode::Brightness;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                HitId::CcDeviceCycle => {
                                    let _ = ui.cmd_tx.send(BackendCommand::CycleAudioDevice);
                                }
                                HitId::CcDevice0 | HitId::CcDevice1 | HitId::CcDevice2 => {
                                    let idx = match id {
                                        HitId::CcDevice0 => 0,
                                        HitId::CcDevice1 => 1,
                                        _ => 2,
                                    };
                                    let dev_id = ui.data.lock().ok().and_then(|g| {
                                        g.audio.devices.get(idx).map(|d| d.id.clone())
                                    });
                                    if let Some(did) = dev_id {
                                        let _ =
                                            ui.cmd_tx.send(BackendCommand::SelectAudioDevice(did));
                                    }
                                }
                                HitId::CcMicToggle => {
                                    let _ = ui.cmd_tx.send(BackendCommand::ToggleMicMute);
                                }
                                HitId::CcMicSlider => {
                                    ui.drag_mode = DragMode::MicVolume;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                HitId::CcAppMute0 | HitId::CcAppMute1 | HitId::CcAppMute2 => {
                                    let slot = match id {
                                        HitId::CcAppMute0 => 0,
                                        HitId::CcAppMute1 => 1,
                                        _ => 2,
                                    };
                                    if let Some((pid, _)) = ui.renderer.cc_app_slider_rects[slot] {
                                        let _ = ui.cmd_tx.send(BackendCommand::ToggleAppMute(pid));
                                    }
                                }
                                HitId::CcAppVol0 | HitId::CcAppVol1 | HitId::CcAppVol2 => {
                                    let slot = match id {
                                        HitId::CcAppVol0 => 0,
                                        HitId::CcAppVol1 => 1,
                                        _ => 2,
                                    };
                                    if let Some((pid, _)) = ui.renderer.cc_app_slider_rects[slot] {
                                        ui.drag_mode = DragMode::AppVolume(slot, pid);
                                        need_capture = true;
                                        ui.update_slider_drag(mx, false);
                                    }
                                }
                                // Media tab
                                HitId::MediaPrev => {
                                    let _ = ui.cmd_tx.send(BackendCommand::MediaPrev);
                                }
                                HitId::MediaPlayPause => {
                                    let _ = ui.cmd_tx.send(BackendCommand::MediaPlayPause);
                                }
                                HitId::MediaNext => {
                                    let _ = ui.cmd_tx.send(BackendCommand::MediaNext);
                                }
                                HitId::MediaScrubber => {
                                    ui.drag_mode = DragMode::Scrubber;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                HitId::VolSlider => {
                                    ui.drag_mode = DragMode::MediaVolume;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                // Timer & Glass/Utility toggles
                                HitId::TimerStartPause => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerStartPause);
                                }
                                HitId::TimerReset => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerReset);
                                }
                                HitId::TimerPreset5 => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerSetPreset(300));
                                }
                                HitId::TimerPreset15 => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerSetPreset(900));
                                }
                                HitId::TimerPreset25 => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerSetPreset(1500));
                                }
                                HitId::TimerAnello => {
                                    ui.drag_mode = DragMode::Anello;
                                    ui.minuti_prima = None;
                                    need_capture = true;
                                    ui.update_slider_drag(mx, false);
                                }
                                HitId::TimerScrivi => {
                                    ui.motion.scrive.get_or_insert_with(Default::default);
                                    let _ = PostMessageW(hwnd, WM_SCRIVI, WPARAM(0), LPARAM(0));
                                }
                                HitId::TimerAddMin => {
                                    let _ = ui.cmd_tx.send(BackendCommand::TimerAddMinute);
                                }
                                // Quick Action Tiles
                                HitId::ActSnip => {
                                    ui.expanded_hover = false;
                                    let _ = ui.cmd_tx.send(BackendCommand::QuickSnippingTool);
                                }
                                HitId::ActTesto => ui.copia_testo(),
                                HitId::ActNightLight => {
                                    let _ = ui.cmd_tx.send(BackendCommand::Notturna);
                                }
                                // Dal Centro porta all'elenco dei programmi, da lì a Gestione attività
                                HitId::ActTaskMgr if ui.tab == ActiveTab::ControlCenter => {
                                    ui.tab = ActiveTab::Monitor;
                                    (ui.motion.dentro, ui.motion.previsioni) = (true, false);
                                }
                                HitId::ActTaskMgr => {
                                    let _ = ui.cmd_tx.send(BackendCommand::QuickTaskManager);
                                }
                                HitId::NotifPopupOpen | HitId::NotifPopupDismiss | HitId::Bolla | HitId::Bolla1 | HitId::Bolla2 | HitId::Bolla3 | HitId::Bolla4 | HitId::Bolla5 | HitId::Avviso | HitId::Ultimo => {}
                                HitId::Attesa0 | HitId::Attesa1 | HitId::Attesa2 | HitId::Attesa3 | HitId::AttesaAltri => {}
                                HitId::RispSi | HitId::RispNo | HitId::RispVai | HitId::Scelta0 | HitId::Scelta1 | HitId::Scelta2 | HitId::Scelta3 => {}
                                // Già gestite sopra
                                HitId::NotifCard0 | HitId::NotifCard1 | HitId::NotifCard2 | HitId::NotifCard3 | HitId::NotifCard4 => {}
                                HitId::NotifDismiss0 | HitId::NotifDismiss1 | HitId::NotifDismiss2 | HitId::NotifDismiss3 | HitId::NotifDismiss4 => {}
                            }
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                        }
                    }
                }
            });
            // SetCapture strictly AFTER UI borrow is released!
            if need_capture {
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let mut need_release = false;
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        if let Some((id, _, _)) = ui.presa.take() {
                            need_release = true;
                            if id != HitId::RipTutti {
                                if let Some(v) = ui.presi(id).pop() {
                                    let cmd = if v.eseguibile() { BackendCommand::Apri(v.percorso) } else { BackendCommand::ApriFile(v.percorso) };
                                    let _ = ui.cmd_tx.send(cmd);
                                }
                            }
                        }
                        if ui.drag_mode != DragMode::None {
                            let (mx, my) = mouse_dip(ui);
                            ui.last_mouse_dip = (mx, my);
                            ui.update_slider_drag(mx, true);
                            ui.drag_mode = DragMode::None;
                            ui.vol_override = None;
                            ui.bright_override = None;
                            ui.mic_override = None;
                            ui.app_vol_override = None;
                            ui.scrub_override = None;
                            need_release = true;
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                        }
                    }
                }
            });
            // ReleaseCapture strictly AFTER UI borrow is released!
            if need_release {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        ui.drag_mode = DragMode::None;
                        ui.presa = None;
                        // Interrotto a metà: tutto torna al suo posto
                        if let Some(t) = ui.tirata.take() {
                            ui.motion.pile.lascia(t.id, None);
                        }
                        for t in &mut ui.motion.tiro {
                            t.set_target(0.0);
                        }
                        ui.vol_override = None;
                        ui.bright_override = None;
                        ui.mic_override = None;
                        ui.app_vol_override = None;
                        ui.scrub_override = None;
                        ui.ensure_anim_timer();
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            if delta != 0 {
                let wheel_ticks = delta as f32 / 120.0;
                let step = wheel_ticks * 0.04;
                UI.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ui) = guard.as_mut() {
                            let (mx, my) = ui.last_mouse_dip;
                            let pinned = ui.data.lock().map(|g| g.config.pinned).unwrap_or(false);

                            // Scroll Notification Center feed when open!
                            if ui.is_expanded(pinned) && ui.notif_panel_open {
                                let max_off = ui.motion.pile.scorrimento_massimo();
                                let next_s =
                                    (ui.motion.notif_scroll.target - wheel_ticks * 48.0).clamp(0.0, max_off);
                                ui.motion.notif_scroll.set_target(next_s);
                                ui.ensure_anim_timer();
                                ui.tick_and_present();
                                return;
                            }

                            if ui.is_expanded(pinned) && ui.tab == ActiveTab::File {
                                let n = ui.data.lock().map(|g| g.ripiano.len()).unwrap_or(0);
                                let max = n.saturating_sub(animation::POSTI) as f32;
                                let v = (ui.motion.rip_scroll.target - wheel_ticks).clamp(0.0, max);
                                ui.motion.rip_scroll.set_target(v);
                                ui.ensure_anim_timer();
                                return;
                            }

                            if ui.is_expanded(pinned) && ui.tab == ActiveTab::Appunti {
                                let n = ui.data.lock().map(|g| g.appunti.len()).unwrap_or(0);
                                let max = n.saturating_sub(animation::RITAGLI) as f32;
                                let v = (ui.motion.rit_scroll.target - wheel_ticks).clamp(0.0, max);
                                ui.motion.rit_scroll.set_target(v);
                                ui.ensure_anim_timer();
                                return;
                            }

                            if ui.is_expanded(pinned) && ui.tab == ActiveTab::Timer {
                                let passi = if wheel_ticks.abs() < 1.0 { wheel_ticks.signum() } else { wheel_ticks.round() };
                                ui.gira_durata(passi as i32);
                                ui.ensure_anim_timer();
                                return;
                            }

                            let over_bright = ui.is_expanded(pinned)
                                && ui.tab == ActiveTab::ControlCenter
                                && !ui.mixer_open
                                && ui
                                    .renderer
                                    .cc_bright_card_rect
                                    .map(|r| {
                                        mx >= r.left
                                            && mx <= r.right
                                            && my >= r.top
                                            && my <= r.bottom
                                    })
                                    .unwrap_or(false);

                            if over_bright {
                                let _ = ui.cmd_tx.send(BackendCommand::AdjustBrightness(step));
                            } else {
                                if !ui.expanded_hover {
                                    ui.hover_dwell_since = None;
                                    ui.motion.trigger_hud(TransientHudKind::Volume, 1.85);
                                }
                                let _ = ui.cmd_tx.send(BackendCommand::AdjustVolume(step));
                            }
                            ui.ensure_anim_timer();
                            ui.tick_and_present();
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_tray_menu_and_handle(hwnd);
            LRESULT(0)
        }
        WM_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                show_tray_menu_and_handle(hwnd);
            } else if event == WM_LBUTTONDOWN {
                let mut need_unhide: Option<bool> = None; // Some(exclude_from_capture)
                UI.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ui) = guard.as_mut() {
                            let was_hidden = ui.user_hidden;
                            ui.user_hidden = false;
                            let exclude = ui
                                .data
                                .lock()
                                .map(|g| !g.config.capturable)
                                .unwrap_or(true);
                            if was_hidden {
                                need_unhide = Some(exclude);
                            }
                            let next_pin = ui
                                .data
                                .lock()
                                .map(|g| !g.config.pinned)
                                .unwrap_or(true);
                            if let Ok(mut g) = ui.data.lock() {
                                g.config.pinned = next_pin;
                            }
                            let _ = ui.cmd_tx.send(BackendCommand::SetPinned(next_pin));
                            if !was_hidden {
                                ui.ensure_anim_timer();
                                ui.tick_and_present();
                            }
                        }
                    }
                });
                if let Some(exclude) = need_unhide {
                    set_window_visible_safe(hwnd, true, exclude, true);
                    UI.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(ui) = guard.as_mut() {
                                ui.sync_backdrop_active();
                                let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                                ui.ensure_anim_timer();
                                ui.tick_and_present();
                            }
                        }
                    });
                }
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            apply_recenter_and_resize();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            apply_recenter_and_resize();
            LRESULT(0)
        }
        WM_FOTOGRAMMA => {
            IN_CODA.store(false, Ordering::Release);
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        if ui.anim_timer_on {
                            ui.battito();
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_APPLICA => {
            applica(hwnd);
            LRESULT(0)
        }
        WM_TIENI => {
            tieni_il_posto(hwnd);
            LRESULT(0)
        }
        WM_FINESTRA => {
            apri_impostazioni(if wparam.0 == 1 { finestra::INFORMAZIONI } else { finestra::GENERALE });
            LRESULT(0)
        }
        WM_ESCI => {
            finestra::chiudi();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        // Per provare dal vivo senza mouse: come un clic sul campo del timer
        #[cfg(feature = "banco")]
        m if m == WM_APP + 98 => {
            // F24: solo un tasto vero dà il diritto di prendere la tastiera
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::RegisterHotKey(hwnd, 99, Default::default(), 0x87);
            LRESULT(0)
        }
        #[cfg(feature = "banco")]
        WM_HOTKEY if wparam.0 == 99 => {
            con_ui(|ui| {
                (ui.tab, ui.notif_panel_open, ui.expanded_hover) = (ActiveTab::Timer, false, true);
                ui.motion.scrive.get_or_insert_with(Default::default);
                ui.ensure_anim_timer();
            });
            let _ = PostMessageW(hwnd, WM_SCRIVI, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 == scorciatoia::TESTO => {
            UI.with(|c| {
                if let Some(ui) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    ui.copia_testo();
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY if matches!(wparam.0, scorciatoia::MICROFONO | scorciatoia::ASPETTA) => {
            UI.with(|c| {
                if let Some(ui) = c.try_borrow_mut().ok().as_mut().and_then(|g| g.as_mut()) {
                    if wparam.0 == scorciatoia::MICROFONO { ui.spegni_microfono() } else { ui.vai_da_chi_aspetta() }
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY => {
            apri_o_chiudi(hwnd, wparam.0 == scorciatoia::NOTIFICHE);
            LRESULT(0)
        }
        // La finestra non prende mai la tastiera da sola: solo qui, e poi la restituisce
        WM_SCRIVI => {
            thread_local!(static PRIMA: std::cell::Cell<isize> = const { std::cell::Cell::new(0) });
            let davanti = GetForegroundWindow();
            if wparam.0 == 0 {
                if davanti != hwnd {
                    PRIMA.set(davanti.0 as isize);
                    let _ = SetForegroundWindow(hwnd);
                }
                let _ = SetFocus(hwnd);
                if GetForegroundWindow() != hwnd {
                    con_ui(|ui| ui.smetti_di_scrivere());
                }
            } else {
                // Si consuma: sopra a un gioco la tastiera può essere già sua, e non va ridata a quello di prima
                let prima = PRIMA.take();
                if davanti == hwnd && prima != 0 {
                    let _ = SetForegroundWindow(HWND(prima as *mut _));
                }
            }
            LRESULT(0)
        }
        // Si è cliccato altrove: quello che si stava scrivendo si lascia perdere
        WM_KILLFOCUS => {
            con_ui(|ui| {
                // Si è tornati al gioco, o si è passati ad altro
                if ui.chiamato.as_ref().is_some_and(|c| c.preso) {
                    ui.basta();
                }
                if ui.motion.scrive.take().is_some() {
                    if !ui.cursor_inside && ui.expanded_hover {
                        ui.leave_grace_since = Some(Instant::now());
                    }
                    ui.ensure_anim_timer();
                }
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let giu = |k: i32| GetKeyState(k) < 0;
            let t = match wparam.0 as u16 {
                k if k == VK_ESCAPE.0 => Some(Tasto::Esc),
                k if k == VK_RETURN.0 => Some(Tasto::Invio),
                k if k == VK_BACK.0 => Some(Tasto::Cancella { parola: giu(VK_CONTROL.0 as i32) }),
                _ => None,
            };
            if let Some(t) = t {
                let esc = matches!(t, Tasto::Esc);
                con_ui(|ui| if !ui.tasto(t) && esc { ui.basta() });
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wparam.0 as u32).filter(|c| !c.is_control()) {
                con_ui(|ui| { ui.tasto(Tasto::Lettera(c)); });
            }
            LRESULT(0)
        }
        WM_ALIMENTAZIONE => {
            if let Some(p) = IN_VIGORE.with(|c| c.borrow().as_ref().map(|c| c.prestazioni)) {
                decidi_risparmio(p);
            }
            LRESULT(1)
        }
        WM_SVEGLIA => {
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        if !ui.user_hidden && !ui.fullscreen_hidden {
                            ui.ensure_anim_timer();
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TICK => {
                    #[cfg(feature = "banco")]
                    if let Some(aperto) = banco::vivo_passo() {
                        UI.with(|c| {
                            if let Some(ui) = c.borrow_mut().as_mut() {
                                match aperto {
                                    0..=2 => ui.expanded_hover = aperto > 0,
                                    _ => PostQuitMessage(0),
                                }
                                if aperto == 2 {
                                    ui.tab = ActiveTab::Media;
                                }
                                ui.ensure_anim_timer();
                            }
                        });
                    }
                    let mut show_cmd: Option<(bool, bool)> = None; // (visible, exclude_from_capture)
                    let mut affinity_heal: Option<(bool, bool)> = None; // (exclude, cycle_visibility)
                    let mut need_topmost = false;
                    let mut segui = false;
                    let mut ridai: Option<Option<HWND>> = None;
                    let mut tasti = None;
                    let mut tieni = false;
                    UI.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(ui) = guard.as_mut() {
                                let (hide_fs_cfg, exclude_cfg, bd_avail, bd_reset_seq) = ui
                                    .data
                                    .lock()
                                    .map(|g| {
                                        (
                                            g.config.hide_in_fullscreen,
                                            !g.config.capturable,
                                            g.backdrop.available,
                                            g.backdrop.affinity_reset_seq,
                                        )
                                    })
                                    .unwrap_or((true, true, false, 0));
                                if bd_avail {
                                    ui.affinity_reset_attempts = 0;
                                }
                                if ui.anteprima.is_some_and(|q| q.elapsed().as_secs_f32() > 1.6) {
                                    ui.anteprima = None;
                                    ui.ensure_anim_timer();
                                }
                                // Segue il mouse, ma non se è solo di passaggio né mentre lo si usa
                                let (segue, fissato) = ui.data.lock().map(|g| (g.config.schermo == schermi::MOUSE, g.config.pinned)).unwrap_or_default();
                                let fuori = segue && ui.motion.expand_t.pos < 0.02 && !ui.is_expanded(fissato) && schermi::mouse_altrove();
                                // Contro il bordo in alto, al suo posto: lo si sta cercando, e arriva subito
                                ui.altrove = if !fuori { 0 } else if schermi::lo_cerca() { 3 } else { ui.altrove + 1 };
                                if ui.altrove >= 3 {
                                    (ui.altrove, segui) = (0, true);
                                }
                                let davanti = hide_fs_cfg && is_foreground_fullscreen(hwnd) && sul_nostro_schermo();
                                if davanti {
                                    ui.sotto = Some(GetForegroundWindow());
                                } else if ui.sotto.is_some_and(|h| !hide_fs_cfg || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || !copre_lo_schermo(h)) {
                                    ui.sotto = None;
                                }
                                tieni = ui.da_tenere();
                                // Chiamato: finché lo si usa è come se lì sotto non ci fosse niente
                                let resta = ui.chiamato.as_ref().is_some_and(|c| davanti || hide_fs_cfg && GetForegroundWindow() == hwnd && IsWindow(c.sopra).as_bool());
                                if !resta {
                                    ui.chiamato = None;
                                } else if ui.finito_di_usare() {
                                    ridai = Some(ui.torna_su());
                                }
                                let fs = ridai.is_some() || davanti && ui.chiamato.is_none();
                                let sotto = fs || ui.chiamato.is_some();
                                IN_GIOCO.store(sotto, Ordering::Relaxed);
                                let (tasto, generale, bordo) = ui.data.lock().map(|g| (g.config.scorciatoia_intero, g.config.scorciatoia, g.config.chiama_dal_bordo)).unwrap_or_default();
                                tasti = Some(if sotto && tasto != generale { tasto } else { 0 });
                                let bordo = bordo && fs && ui.in_gioco && !ui.user_hidden && !gioco::E_UN_GIOCO.load(Ordering::Relaxed);
                                ui.spinge = match ui.spinge {
                                    _ if !bordo || !schermi::lo_chiama() => 0,
                                    u8::MAX => u8::MAX,
                                    n => n + 1,
                                };
                                if fs != ui.in_gioco {
                                    ui.in_gioco = fs;
                                    ui.fullscreen_hidden = fs;
                                    ui.motion.cambia_gioco(fs);
                                    if fs {
                                        gioco::E_UN_GIOCO.store(true, Ordering::Relaxed);
                                        (ui.hover_dwell_since, ui.leave_grace_since) = (None, None);
                                        (ui.cursor_inside, ui.expanded_hover, ui.hovered_hit) = (false, false, None);
                                        ui.sync_backdrop_active();
                                        ui.stop_anim_timer_if_idle(false);
                                        if !ui.user_hidden {
                                            show_cmd = Some((false, exclude_cfg));
                                        }
                                    } else {
                                        ui.affinity_reset_attempts = 0;
                                        if !ui.user_hidden {
                                            // Show window & re-apply WDA_EXCLUDEFROMCAPTURE FIRST (below),
                                            // then activate & refresh backdrop + present!
                                            show_cmd = Some((true, exclude_cfg));
                                        } else {
                                            ui.sync_backdrop_active();
                                        }
                                    }
                                } else if (3..u8::MAX).contains(&ui.spinge) {
                                    ui.vieni();
                                    ui.tick_and_present();
                                    show_cmd = Some((true, exclude_cfg));
                                } else if ui.in_gioco && ui.fullscreen_hidden && !ui.user_hidden {
                                    // Nascosti dietro al gioco: si scende solo se è arrivato un avviso
                                    let novita = ui.data.lock().map(|g| ui.motion.novita(&g)).unwrap_or(false);
                                    if novita {
                                        ui.motion.reset_clock();
                                        ui.tick_and_present();
                                        if ui.motion.hud_remaining > 0.0 {
                                            ui.fullscreen_hidden = false;
                                            // Si disegna prima di mostrarla: altrimenti lampeggia l'ultima immagine di prima del gioco
                                            ui.tick_and_present();
                                            show_cmd = Some((true, exclude_cfg));
                                        }
                                    }
                                } else if ui.in_gioco && !ui.user_hidden && ui.motion.hud_remaining > 0.0 && !gioco::E_UN_GIOCO.load(Ordering::Relaxed) && !IsWindowVisible(hwnd).as_bool() {
                                    // Un avviso arrivato mentre risaliva, o prima di sapere che non è un gioco: si deve poter premere
                                    show_cmd = Some((true, exclude_cfg));
                                } else if ui.in_gioco && !ui.user_hidden && ui.motion.rientrata() {
                                    ui.fullscreen_hidden = true;
                                    ui.sync_backdrop_active();
                                    ui.stop_anim_timer_if_idle(false);
                                    show_cmd = Some((false, exclude_cfg));
                                } else if !ui.user_hidden && !ui.fullscreen_hidden {
                                    need_topmost = true;
                                    if bd_reset_seq != ui.last_affinity_reset_seq {
                                        ui.last_affinity_reset_seq = bd_reset_seq;
                                        if exclude_cfg && ui.affinity_reset_attempts < 4 {
                                            ui.affinity_reset_attempts =
                                                ui.affinity_reset_attempts.saturating_add(1);
                                            let cycle_vis = ui.affinity_reset_attempts >= 2;
                                            affinity_heal = Some((exclude_cfg, cycle_vis));
                                        }
                                    }
                                    let need_anim = ui
                                        .data
                                        .lock()
                                        .map(|g| {
                                            ui.motion.is_animating(&g)
                                                || g.audio.hud_seq != ui.motion.last_audio_hud_seq
                                                || g.brightness.hud_seq != ui.motion.last_bright_hud_seq
                                                || g.toast_seq != ui.motion.last_toast_seq
                                                || g.timer.finished_seq != ui.motion.last_timer_done_seq
                                                || g.notifications.latest_seq
                                                    != ui.motion.last_notif_seq
                                                || g.backdrop
                                                    .frame
                                                    .as_ref()
                                                    .map(|f| f.id != ui.motion.last_backdrop_id)
                                                    .unwrap_or(false)
                                        })
                                        .unwrap_or(false);
                                    if need_anim {
                                        ui.ensure_anim_timer();
                                    }
                                    // Da fermo si ridisegna solo se è cambiato qualcosa di visibile
                                    if !ui.anim_timer_on {
                                        let firma = ui.data.lock().map(|g| firma(&g, ui.motion.prev_expanded)).unwrap_or_default();
                                        if firma != ui.firma {
                                            ui.firma = firma;
                                            ui.tick_and_present();
                                            ui.ensure_anim_timer();
                                        }
                                    }
                                }
                            }
                        }
                    });
                    if tieni {
                        tieni_il_posto(hwnd);
                    }
                    if let Some(quale) = tasti {
                        thread_local!(static PRESA: std::cell::Cell<u8> = const { std::cell::Cell::new(0) });
                        if PRESA.replace(quale) != quale {
                            scorciatoia::registra(hwnd, scorciatoia::INTERO, quale);
                        }
                    }
                    if let Some(a_chi) = ridai {
                        // Mentre risale i clic sono già di chi sta sotto
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        if let Some(h) = a_chi {
                            let _ = SetForegroundWindow(h);
                        }
                    }
                    if let Some((visible, exclude)) = show_cmd {
                        let clic = UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|ui| !ui.in_gioco || !gioco::E_UN_GIOCO.load(Ordering::Relaxed))).unwrap_or(true));
                        // In gioco si vede ma i clic passano al gioco. Sopra a un video invece si può premere
                        set_window_visible_safe(hwnd, visible, exclude, clic);
                        if visible {
                            need_topmost = true;
                            UI.with(|cell| {
                                if let Ok(mut guard) = cell.try_borrow_mut() {
                                    if let Some(ui) = guard.as_mut() {
                                        ui.sync_backdrop_active();
                                        let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                                        ui.ensure_anim_timer();
                                        ui.tick_and_present();
                                    }
                                }
                            });
                        }
                    } else if let Some((exclude, cycle_vis)) = affinity_heal {
                        reset_dwm_capture_affinity(exclude, cycle_vis);
                        UI.with(|cell| {
                            if let Ok(mut guard) = cell.try_borrow_mut() {
                                if let Some(ui) = guard.as_mut() {
                                    let _ = ui.cmd_tx.send(BackendCommand::RefreshBackdrop);
                                    ui.ensure_anim_timer();
                                    ui.tick_and_present();
                                }
                            }
                        });
                    }
                    if segui {
                        apply_recenter_and_resize();
                    }
                    if need_topmost {
                        for h in [vista(), hwnd] {
                            let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        // Alt+F4 mentre il notch ha il fuoco: non deve chiudersi. Si esce dal menu vicino all'orologio.
        WM_CLOSE => LRESULT(0),
        WM_CLIPBOARDUPDATE => {
            appunti::cambiati();
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            if wparam.0 as u32 == WTS_SESSION_UNLOCK {
                let d = UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|ui| ui.data.clone())));
                if let Some(d) = d {
                    let (ora, giorno) = d.lock().map(|g| (g.clock_hhmm.clone(), g.date_short.clone())).unwrap_or_default();
                    eventi::annuncia(&d, eventi::Tipo::Sblocco, tr("Ciao di nuovo"), format!("{giorno} · {ora}"), "");
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            UI.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ui) = guard.as_mut() {
                        ui.stop_anim_timer_if_idle(false);
                    }
                }
            });
            monitors::tray_remove(hwnd);
            let _ = DestroyWindow(vista());
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn install_panic_logger() {
    std::panic::set_hook(Box::new(|info| {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let dir = std::path::PathBuf::from(local).join("LiquidNotch");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("crash.log");
            let msg = format!("{}\n", info);
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, msg.as_bytes()));
        }
    }));
}

fn main() {
    #[cfg(feature = "banco")]
    {
        let a: Vec<String> = std::env::args().collect();
        if a.len() == 4 && a[1] == "--banco" {
            banco::esegui(&a[2], &a[3]);
            return;
        }
    }
    install_panic_logger();
    if attese::chiamato() {
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let _single_instance: monitors::SingleInstanceGuard =
            match monitors::acquire_single_instance() {
                Some(g) => g,
                None => {
                    // È già aperto: chi lo rilancia di solito cerca le impostazioni
                    if let Ok(h) = FindWindowW(w!("LiquidNotchV2WindowClass"), None) {
                        let _ = AllowSetForegroundWindow(u32::MAX);
                        let _ = PostMessageW(h, WM_FINESTRA, WPARAM(0), LPARAM(0));
                    }
                    return;
                }
            };
        let nuovo = monitors::primo_avvio();

        let tb_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        WM_TASKBAR_CREATED.store(tb_msg, Ordering::Relaxed);

        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name: PCWSTR = w!("LiquidNotchV2WindowClass");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::BLACK_BRUSH).0,
            ),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("LiquidNotch"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
        .expect("Failed to create LiquidNotch window");
        // Quasi trasparente: non si vede ma riceve il mouse
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        COMANDI.store(hwnd.0 as isize, Ordering::Relaxed);

        let classe_vista = w!("LiquidNotchVista");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc_vista),
            hInstance: hinst,
            lpszClassName: classe_vista,
            ..Default::default()
        });
        let vetro = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            classe_vista,
            w!("LiquidNotch"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )
        .expect("finestra del vetro");
        VISTA.store(vetro.0 as isize, Ordering::Relaxed);
        avvia_metronomo(hwnd);

        let data = monitors::init_app_data();
        let cfg = data.lock().map(|g| g.config.clone()).unwrap_or_default();
        let initial_capturable = cfg.capturable;
        let (dove, dpi) = schermi::prendi(&cfg.schermo);
        aggiorna_periodo();
        let mut renderer = Renderer::new(dpi, cfg.scala_pillola, cfg.scala).expect("Failed to initialize Direct2D renderer");
        let (phys_w, phys_h) = renderer.phys_size();
        let (win_x, win_y) = (in_mezzo(dove, phys_w), dove.top);

        let _ = SetWindowPos(vetro, HWND_TOPMOST, win_x, win_y, phys_w, phys_h, SWP_NOACTIVATE);
        renderer.collega(vetro).expect("uscita video");

        // Exclude notch from DXGI Desktop Duplication so live blurred backdrop sees ONLY the desktop behind it!
        monitors::set_capture_exclusion(vetro, !initial_capturable);

        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

        let cmd_tx = monitors::spawn_background_workers(data.clone());
        let _ = cmd_tx.send(BackendCommand::SetBackdropRegion {
            x: win_x,
            y: win_y,
            w: phys_w.max(1) as u32,
            h: phys_h.max(1) as u32,
        });

        UI.with(|cell| {
            let mut ui = UiState {
                hwnd,
                win_x,
                win_y,
                renderer,
                motion: MotionState::new(),
                data,
                cmd_tx,
                tab: ActiveTab::default(),
                notif_panel_open: false,
                mixer_open: false,
                anteprima: None,
                altrove: 0,
                ultimo_agente: None,
                minuti_prima: None,
                last_mouse_dip: (0.0, 0.0),
                last_present: Instant::now(),
                cursor_inside: false,
                hover_dwell_since: None,
                fermo: (0.0, 0.0),
                dalla_bolla: None,
                leave_grace_since: None,
                expanded_hover: false,
                user_hidden: false,
                in_gioco: false,
                chiamato: None,
                sotto: None,
                spinge: 0,
                fullscreen_hidden: false,
                anim_timer_on: false,
                lento: 0,
                saltati: 0,
                area: RECT::default(),
                firma: String::new(),
                segnate: 0,
                hovered_hit: None,
                drag_mode: DragMode::None,
                tirata: None,
                presa: None,
                tab_prima: None,
                vol_override: None,
                bright_override: None,
                mic_override: None,
                app_vol_override: None,
                scrub_override: None,
                last_affinity_reset_seq: 0,
                affinity_reset_attempts: 0,
                clic: false,
                vetro_vivo: true,
            };
            ui.ensure_anim_timer();
            ui.tick_and_present();
            *cell.borrow_mut() = Some(ui);
        });

        // Mette anche l'icona vicino all'orologio
        applica(hwnd);
        if nuovo {
            let _ = UI.with(|c| c.borrow().as_ref().map(|ui| ui.cmd_tx.send(BackendCommand::SalvaConfig)));
            apri_impostazioni(finestra::BENVENUTO);
        }

        let per_ripiano = UI.with(|c| c.borrow().as_ref().map(|ui| ui.data.clone()));
        if let Some(d) = per_ripiano {
            appunti::avvia(hwnd, d.clone());
            ripiano::registra(hwnd, d);
        }

        // Fast 180ms lightweight idle watch so real-time notifications (~100ms watcher) pop up near-instantly even from idle rest!
        let _ = SetTimer(hwnd, TIMER_TICK, 180, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        COMANDI.store(0, Ordering::Relaxed);
    }
    // Qui il posto è già libero per la versione nuova
    aggiorna::veglia();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_scorciatoia_passa_da_un_agente_all_altro() {
        let v: Vec<Arc<str>> = ["a", "b", "c"].map(Arc::from).into();
        let p = |u: Option<&str>| prossimo(&v, u).map(|t| t.to_string());
        assert_eq!([None, Some("a"), Some("c"), Some("sparito")].map(p), ["a", "b", "a", "a"].map(|s| Some(s.to_string())));
        assert_eq!(prossimo(&[], Some("a")), None);
    }
}
