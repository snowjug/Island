//! Copia il testo da una zona dello schermo: la si riquadra, Windows la legge e finisce negli appunti.
//! Tutto in memoria, sul PC: nessun file e niente online.
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::core::{w, Result, HSTRING};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::eventi::Tipo;
use crate::lingua::tr;
use crate::state::SharedData;
use crate::theme::ACCENTO;

/// Sotto a questa misura è un clic, non un riquadro
const MINIMO: i32 = 8;
/// Attorno a scritte che toccano il bordo la lettura sbaglia
const MARGINE: u32 = 24;

static APERTO: AtomicBool = AtomicBool::new(false);

/// Si sta scegliendo la zona: il pannello deve restare chiuso, se no finisce nella foto.
pub fn in_corso() -> bool {
    APERTO.load(Ordering::Relaxed)
}

/// Fa scegliere la zona. `attesa` = millisecondi da lasciare al pannello per chiudersi.
pub fn scegli(data: SharedData, attesa: u64) {
    if APERTO.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(attesa));
        let zona = std::panic::catch_unwind(|| unsafe { riquadra() }).ok().flatten();
        APERTO.store(false, Ordering::Relaxed);
        // Il pannello fissato può riaprirsi
        crate::sveglia();
        let Some((px, w, h)) = zona else { return };
        let _com = crate::Com::nuovo(COINIT_MULTITHREADED);
        match leggi(&px, w, h) {
            Ok(t) if !t.is_empty() => {
                let elenco = data.lock().map(|g| g.config.appunti).unwrap_or(false);
                crate::eventi::annuncia(&data, Tipo::Testo, tr("Testo copiato"), crate::appunti::anteprima(&t), if elenco { "appunti" } else { "" });
                crate::appunti::copia(t);
            }
            Ok(_) => crate::eventi::annuncia(&data, Tipo::TestoNo, tr("Nessun testo trovato"), tr("Prova con un riquadro più largo"), ""),
            Err(_) => crate::eventi::annuncia(&data, Tipo::TestoNo, tr("Windows non sa leggere il testo"), tr("Manca la lingua: clic per aggiungerla"), "ms-settings:regionlanguage"),
        }
    });
}

// ── La lettura ───────────────────────────────────────────────────────────────

/// Pixel BGRA. Una riga di testo per riga letta; vuoto se non c'è niente da leggere.
fn leggi(px: &[u8], w: u32, h: u32) -> Result<String> {
    let motore = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let (px, w, h) = prepara(px, w, h, OcrEngine::MaxImageDimension()?);
    let s = DataWriter::new()?;
    s.WriteBytes(&px)?;
    let foto = SoftwareBitmap::CreateCopyFromBuffer(&s.DetachBuffer()?, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
    let letto = motore.RecognizeAsync(&foto)?.get()?;
    let lingua = motore.RecognizerLanguage()?.LanguageTag()?.to_string();
    let righe: Vec<String> = letto.Lines()?.into_iter().filter_map(|r| r.Text().ok()).map(|r| attacca(&r.to_string(), &lingua)).collect();
    Ok(righe.join("\r\n").trim().to_string())
}

/// Cinese e giapponese non hanno spazi, ma Windows ne mette uno fra un segno e l'altro.
fn attacca(riga: &str, lingua: &str) -> String {
    if lingua.starts_with("zh") || lingua.starts_with("ja") { riga.replace(' ', "") } else { riga.to_string() }
}

/// Le scritte dello schermo sono piccole: raddoppiate si leggono molto meglio. Attorno si mette un margine.
fn prepara(px: &[u8], w: u32, h: u32, massimo: u32) -> (Vec<u8>, u32, u32) {
    let lato = w.max(h);
    let doppia = lato * 2 + 2 * MARGINE <= massimo && w * h <= 2_000_000;
    // Oltre il massimo si saltano dei pixel
    let salto = (lato + 2 * MARGINE).div_ceil(massimo).max(1);
    let (lw, lh) = if doppia { (w * 2, h * 2) } else { (w / salto, h / salto) };
    let (nw, nh) = (lw + 2 * MARGINE, lh + 2 * MARGINE);
    let vedi = |x: u32, y: u32, c: usize| px[((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize + c] as u32;
    // Il margine ha il colore dell'angolo, così non sembra un bordo
    let mut v: Vec<u8> = [px[0], px[1], px[2], 255].repeat((nw * nh) as usize);
    for y in 0..lh {
        for x in 0..lw {
            let i = (((y + MARGINE) * nw + x + MARGINE) * 4) as usize;
            for c in 0..3 {
                v[i + c] = if doppia {
                    let (x0, y0, dx, dy) = (x / 2, y / 2, x % 2, y % 2);
                    ((vedi(x0, y0, c) + vedi(x0 + dx, y0, c) + vedi(x0, y0 + dy, c) + vedi(x0 + dx, y0 + dy, c) + 2) / 4) as u8
                } else {
                    vedi(x * salto, y * salto, c) as u8
                };
            }
        }
    }
    (v, nw, nh)
}

// ── Il riquadro ──────────────────────────────────────────────────────────────

/// Un'immagine in memoria su cui GDI sa disegnare.
struct Tela {
    dc: HDC,
    dib: HBITMAP,
    prima: HGDIOBJ,
    bit: *mut u8,
    w: i32,
    h: i32,
}

impl Tela {
    unsafe fn new(w: i32, h: i32) -> Option<Self> {
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut bit = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bit, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        Some(Self { dc, dib, prima: SelectObject(dc, dib), bit: bit as *mut u8, w, h })
    }

    unsafe fn pixel(&mut self) -> &mut [u8] {
        let _ = GdiFlush();
        std::slice::from_raw_parts_mut(self.bit, (self.w * self.h * 4) as usize)
    }
}

impl Drop for Tela {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.prima);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Quadro {
    chiaro: Tela,
    scuro: Tela,
    da: Option<(i32, i32)>,
    a: (i32, i32),
    fatto: bool,
}

impl Quadro {
    fn zona(&self) -> RECT {
        let Some(d) = self.da else { return RECT::default() };
        RECT { left: d.0.min(self.a.0).max(0), top: d.1.min(self.a.1).max(0), right: d.0.max(self.a.0).min(self.chiaro.w), bottom: d.1.max(self.a.1).min(self.chiaro.h) }
    }

    fn abbastanza(&self) -> bool {
        let q = self.zona();
        q.right - q.left >= MINIMO && q.bottom - q.top >= MINIMO
    }

    /// Scuro ovunque tranne che nel riquadro. Ogni pixel si scrive una volta sola: niente sfarfallio.
    unsafe fn dipinge(&self, dc: HDC, p: RECT) {
        let z = self.zona();
        let cornice = if self.da.is_some() { gonfia(z, 2) } else { RECT::default() };
        let stato = SaveDC(dc);
        ExcludeClipRect(dc, cornice.left, cornice.top, cornice.right, cornice.bottom);
        let _ = BitBlt(dc, p.left, p.top, p.right - p.left, p.bottom - p.top, self.scuro.dc, p.left, p.top, SRCCOPY);
        let _ = RestoreDC(dc, stato);
        if self.da.is_none() {
            return;
        }
        let _ = BitBlt(dc, z.left, z.top, z.right - z.left, z.bottom - z.top, self.chiaro.dc, z.left, z.top, SRCCOPY);
        let [r, g, b] = ACCENTO.map(u32::from);
        let tinta = CreateSolidBrush(COLORREF(r | g << 8 | b << 16));
        for q in [RECT { bottom: z.top, ..cornice }, RECT { top: z.bottom, ..cornice }, RECT { right: z.left, ..cornice }, RECT { left: z.right, ..cornice }] {
            FillRect(dc, &q, tinta);
        }
        let _ = DeleteObject(tinta);
    }
}

thread_local! {
    static QUADRO: RefCell<Option<Quadro>> = const { RefCell::new(None) };
}

fn con<T>(f: impl FnOnce(&mut Quadro) -> T) -> Option<T> {
    QUADRO.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}

fn gonfia(q: RECT, n: i32) -> RECT {
    RECT { left: q.left - n, top: q.top - n, right: q.right + n, bottom: q.bottom + n }
}

/// Ferma lo schermo com'è, lo scurisce e lascia riquadrare. `None` = annullato.
unsafe fn riquadra() -> Option<(Vec<u8>, u32, u32)> {
    let (x0, y0, w, h) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let mut chiaro = Tela::new(w, h)?;
    let s = GetDC(None);
    let preso = BitBlt(chiaro.dc, 0, 0, w, h, s, x0, y0, SRCCOPY);
    ReleaseDC(None, s);
    preso.ok()?;
    let mut scuro = scurisci(&mut chiaro)?;
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    invito(&mut scuro, p, (x0, y0));

    let inst = GetModuleHandleW(None).ok()?;
    let classe = w!("LiquidNotchTesto");
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), hCursor: LoadCursorW(None, IDC_CROSS).ok()?, lpszClassName: classe, ..Default::default() });
    QUADRO.with(|c| *c.borrow_mut() = Some(Quadro { chiaro, scuro, da: None, a: (0, 0), fatto: false }));
    let fin = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, classe, &HSTRING::from(tr("Copia testo dallo schermo")), WS_POPUP, x0, y0, w, h, None, None, inst, None);
    if let Ok(fin) = fin {
        let _ = ShowWindow(fin, SW_SHOW);
        let _ = SetForegroundWindow(fin);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
    let mut q = QUADRO.with(|c| c.take())?;
    if !q.fatto {
        return None;
    }
    let z = q.zona();
    let (larga, lw, lh) = (q.chiaro.w as usize, (z.right - z.left) as usize, (z.bottom - z.top) as usize);
    let px = q.chiaro.pixel();
    let v = (z.top as usize..z.top as usize + lh).flat_map(|y| {
        let i = (y * larga + z.left as usize) * 4;
        px[i..i + lw * 4].iter().copied()
    }).collect();
    Some((v, lw as u32, lh as u32))
}

unsafe fn scurisci(chiaro: &mut Tela) -> Option<Tela> {
    let mut scuro = Tela::new(chiaro.w, chiaro.h)?;
    for (b, a) in scuro.pixel().iter_mut().zip(chiaro.pixel().iter()) {
        *b = (*a as u16 * 115 / 256) as u8;
    }
    Some(scuro)
}

/// La scritta che dice cosa fare, in alto sullo schermo dove sta il mouse.
unsafe fn invito(t: &mut Tela, mouse: POINT, (x0, y0): (i32, i32)) {
    let m = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(m, &mut mi);
    let (mut dx, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let k = dx as f32 / 96.0;
    let mut scritta: Vec<u16> = tr("Riquadra il testo da copiare · Esc per annullare").encode_utf16().collect();
    let car = CreateFontW(-(15.0 * k) as i32, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, w!("Segoe UI"));
    let vecchio = SelectObject(t.dc, car);
    let mut q = RECT::default();
    DrawTextW(t.dc, &mut scritta, &mut q, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
    let (w, h) = (q.right + (44.0 * k) as i32, (40.0 * k) as i32);
    let (x, y) = ((mi.rcMonitor.left + mi.rcMonitor.right - w) / 2 - x0, mi.rcMonitor.top - y0 + (56.0 * k) as i32);
    let mut z = RECT { left: x.max(0), top: y.max(0), right: (x + w).min(t.w), bottom: (y + h).min(t.h) };
    // Una pillola con i bordi morbidi, che GDI da solo non sa fare
    let larga = t.w;
    let px = t.pixel();
    let raggio = h as f32 * 0.5;
    for py in z.top..z.bottom {
        for pxx in z.left..z.right {
            let (cx, cy) = (pxx as f32 + 0.5 - x as f32, py as f32 + 0.5 - y as f32);
            let fuori = (cx - cx.clamp(raggio, w as f32 - raggio)).hypot(cy - raggio) - raggio;
            let (dentro, filo) = ((0.5 - fuori).clamp(0.0, 1.0), (1.0 - (fuori + 1.0).abs()).clamp(0.0, 1.0) * 0.22);
            let i = ((py * larga + pxx) * 4) as usize;
            for (c, f) in [44.0f32, 33.0, 30.0].into_iter().enumerate() {
                let v = px[i + c] as f32 * (1.0 - dentro * 0.94) + f * dentro * 0.94;
                px[i + c] = (v + (255.0 - v) * filo) as u8;
            }
        }
    }
    SetBkMode(t.dc, TRANSPARENT);
    SetTextColor(t.dc, COLORREF(0x00F5F5F5));
    DrawTextW(t.dc, &mut scritta, &mut z, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    SelectObject(t.dc, vecchio);
    let _ = DeleteObject(car);
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let punto = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
    let rifai = |a: RECT, b: RECT| {
        for q in [a, b] {
            let _ = InvalidateRect(h, Some(&gonfia(q, 3)), false);
        }
    };
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            con(|f| f.dipinge(dc, ps.rcPaint));
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_LBUTTONDOWN => {
            con(|f| (f.da, f.a) = (Some(punto), punto));
            SetCapture(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(Some((prima, dopo))) = con(|f| {
                let prima = f.da.map(|_| f.zona())?;
                f.a = punto;
                Some((prima, f.zona()))
            }) {
                rifai(prima, dopo);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let fatto = con(|f| {
                f.a = punto;
                f.fatto = f.da.is_some() && f.abbastanza();
                if !f.fatto {
                    f.da = None;
                }
                f.fatto
            });
            if fatto == Some(true) {
                let _ = DestroyWindow(h);
            } else {
                let _ = InvalidateRect(h, None, false);
            }
            LRESULT(0)
        }
        // Tasto destro, Esc o un'altra finestra davanti: non se ne fa niente
        WM_RBUTTONUP => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_ACTIVATE if wp.0 & 0xFFFF == 0 => {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Una riga scritta piccola come sullo schermo, chiara su scuro o il contrario.
    fn scrivi(testo: &str, alta: i32, scuro: bool) -> (Vec<u8>, u32, u32) {
        unsafe {
            let mut t = Tela::new(420, 70).unwrap();
            t.pixel().fill(if scuro { 28 } else { 255 });
            let car = CreateFontW(-alta, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32, 0, w!("Segoe UI"));
            let vecchio = SelectObject(t.dc, car);
            SetBkMode(t.dc, TRANSPARENT);
            SetTextColor(t.dc, COLORREF(if scuro { 0xE8E8E8 } else { 0x202020 }));
            let mut s: Vec<u16> = testo.encode_utf16().collect();
            DrawTextW(t.dc, &mut s, &mut RECT { left: 3, top: 2, right: 420, bottom: 70 }, DT_NOPREFIX);
            SelectObject(t.dc, vecchio);
            let _ = DeleteObject(car);
            (t.pixel().to_vec(), 420, 70)
        }
    }

    #[test]
    fn legge_le_scritte_piccole_dello_schermo() {
        if OcrEngine::TryCreateFromUserProfileLanguages().is_err() {
            return; // Windows senza lettura del testo (server)
        }
        for (alta, scuro) in [(12, false), (12, true), (16, true), (20, false)] {
            let (px, w, h) = scrivi("Invoice 4821 total 96\nsecond line here", alta, scuro);
            let t = leggi(&px, w, h).unwrap();
            assert_eq!(t, "Invoice 4821 total 96\r\nsecond line here", "{alta} px, scuro {scuro}");
        }
        // Una zona vuota non è un errore
        assert_eq!(leggi(&vec![255; 60 * 40 * 4], 60, 40).unwrap(), "");
    }

    #[test]
    fn l_immagine_sta_sempre_nei_limiti() {
        for (w, h, max) in [(10, 8, 10_000), (4000, 30, 10_000), (900, 700, 1000), (3000, 40, 1000)] {
            let (v, nw, nh) = prepara(&vec![9; (w * h * 4) as usize], w, h, max);
            assert!(nw <= max && nh <= max, "{w}x{h} → {nw}x{nh}");
            assert_eq!(v.len(), (nw * nh * 4) as usize);
        }
        assert_eq!(prepara(&[9; 40 * 20 * 4], 40, 20, 10_000).1, 80 + 2 * MARGINE);
    }

    #[test]
    fn il_riquadro_vale_in_tutte_le_direzioni() {
        let mut q = unsafe { Quadro { chiaro: Tela::new(100, 80).unwrap(), scuro: Tela::new(1, 1).unwrap(), da: Some((60, 50)), a: (20, -5), fatto: false } };
        assert_eq!(q.zona(), RECT { left: 20, top: 0, right: 60, bottom: 50 });
        assert!(q.abbastanza());
        q.a = (63, 90);
        assert!(!q.abbastanza(), "troppo stretto: è un clic");
    }

    #[test]
    fn il_giapponese_resta_senza_spazi() {
        assert_eq!(attacca("日 本 語", "ja"), "日本語");
        assert_eq!(attacca("due parole", "it-IT"), "due parole");
    }
    /// Per guardarlo senza coprire lo schermo: RIQUADRO=file.bgra cargo test il_riquadro_si_vede -- --ignored
    #[test]
    #[ignore]
    fn il_riquadro_si_vede() {
        let Some(dove) = std::env::var_os("RIQUADRO") else { return };
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        unsafe {
            let mut chiaro = Tela::new(1280, 420).unwrap();
            for (i, p) in chiaro.pixel().chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&[230 - (i / 1280 / 4) as u8, 200, 180 + (i % 1280 / 32) as u8, 255]);
            }
            let mut scuro = scurisci(&mut chiaro).unwrap();
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), &mut mi);
            // Come se la tela fosse la parte alta dello schermo, al centro
            invito(&mut scuro, POINT::default(), ((mi.rcMonitor.right - 1280) / 2, 0));
            let q = Quadro { chiaro, scuro, da: Some((420, 180)), a: (860, 330), fatto: false };
            let mut o = Tela::new(1280, 420).unwrap();
            q.dipinge(o.dc, RECT { left: 0, top: 0, right: 1280, bottom: 420 });
            std::fs::write(dove, o.pixel()).unwrap();
        }
    }
}
