use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

use crate::state::{AlbumArt, MediaInfo, SharedData};

const DEFAULT_ACCENT: [u8; 3] = [56, 189, 248];
const ART_TARGET_SIZE: u32 = 160;
const MAX_THUMB_BYTES: usize = 8 * 1024 * 1024;
const TICKS_PER_SEC: f64 = 10_000_000.0;

#[derive(Clone, Copy, Debug)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Prev,
    SeekRatio(f32),
}

pub fn clean_app_name(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let lower = s.to_lowercase();
    if lower.contains("spotify") {
        return "Spotify".to_string();
    }
    if lower.contains("brave") {
        return "Brave".to_string();
    }
    if lower.contains("firefox") {
        return "Firefox".to_string();
    }
    if lower.contains("chrome") {
        return "Chrome".to_string();
    }
    if lower.contains("msedge") || lower.contains("edge") {
        return "Edge".to_string();
    }
    if lower.contains("applemusic") || lower.contains("apple.music") {
        return "Apple Music".to_string();
    }
    if lower.contains("tidal") {
        return "TIDAL".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("fluid") {
        return "Fluid Music".to_string();
    }
    if lower.contains("foobar") {
        return "foobar2000".to_string();
    }
    if lower.contains("discord") {
        return "Discord".to_string();
    }
    let stripped = s
        .rsplit('\\')
        .next()
        .unwrap_or(s)
        .split('!')
        .next()
        .unwrap_or(s);
    stripped.trim_end_matches(".exe").to_string()
}

fn read_thumbnail_bytes(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > MAX_THUMB_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()? as usize;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

/// Decodes raw PNG/JPEG/BMP/WebP bytes via Windows Imaging Component (WIC)
/// into a center-cropped square premultiplied BGRA32 buffer (160x160).
fn decode_album_art_wic(wic: &IWICImagingFactory, raw_bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(raw_bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let mut src_w = 0u32;
        let mut src_h = 0u32;
        frame.GetSize(&mut src_w, &mut src_h).ok()?;
        if src_w == 0 || src_h == 0 {
            return None;
        }

        // Center-crop to square so 16:9 YouTube thumbnails look like crisp 1:1 album covers
        let side = src_w.min(src_h);
        let crop_x = ((src_w - side) / 2) as i32;
        let crop_y = ((src_h - side) / 2) as i32;
        let clipper = wic.CreateBitmapClipper().ok()?;
        let crop_rect = WICRect {
            X: crop_x,
            Y: crop_y,
            Width: side as i32,
            Height: side as i32,
        };
        clipper.Initialize(&frame, &crop_rect).ok()?;

        let target = ART_TARGET_SIZE;
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&clipper, target, target, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = target * 4;
        let mut pixels = vec![0u8; (stride * target) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;
        Some((target, target, pixels))
    }
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 1e-4 { d / max } else { 0.0 };
    let h = if d <= 1e-4 {
        0.0
    } else if (max - r).abs() < 1e-4 {
        60.0 * (((g - b) / d) % 6.0)
    } else if (max - g).abs() < 1e-4 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let h = if h < 0.0 { h + 360.0 } else { h };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Extracts a vibrant, Liquid-Glass-friendly dominant RGB accent color from premultiplied BGRA32 pixels.
pub fn extract_accent_rgb(bgra_premul: &[u8]) -> [u8; 3] {
    const BINS: usize = 24;
    let mut bin_weight = [0.0_f32; BINS];
    let mut bin_r = [0.0_f32; BINS];
    let mut bin_g = [0.0_f32; BINS];
    let mut bin_b = [0.0_f32; BINS];

    // Sample every 4th pixel for speed (~6400 samples on 160x160 -> <0.1ms)
    for chunk in bgra_premul.chunks_exact(4).step_by(4) {
        let a = chunk[3] as f32 / 255.0;
        if a < 0.5 {
            continue;
        }
        let r = (chunk[2] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let g = (chunk[1] as f32 / 255.0 / a).clamp(0.0, 1.0);
        let b = (chunk[0] as f32 / 255.0 / a).clamp(0.0, 1.0);

        let (h, s, v) = rgb_to_hsv(r, g, b);
        if s < 0.22 || v < 0.18 || v > 0.97 && s < 0.35 {
            continue;
        }

        // Favor vibrant mid-bright hues that glow cleanly against obsidian dark glass
        let lum_weight = 1.0 - (v - 0.65).abs() * 0.7;
        let w = (s * s * lum_weight.max(0.15)).max(0.01);
        let idx = ((h / 360.0) * BINS as f32).floor() as usize % BINS;
        bin_weight[idx] += w;
        bin_r[idx] += r * w;
        bin_g[idx] += g * w;
        bin_b[idx] += b * w;
    }

    let mut best_idx = None;
    let mut best_w = 0.0_f32;
    for i in 0..BINS {
        if bin_weight[i] > best_w {
            best_w = bin_weight[i];
            best_idx = Some(i);
        }
    }

    let Some(i) = best_idx else {
        return DEFAULT_ACCENT;
    };
    if best_w < 1.5 {
        return DEFAULT_ACCENT;
    }

    let avg_r = (bin_r[i] / best_w).clamp(0.0, 1.0);
    let avg_g = (bin_g[i] / best_w).clamp(0.0, 1.0);
    let avg_b = (bin_b[i] / best_w).clamp(0.0, 1.0);
    let (h, s, v) = rgb_to_hsv(avg_r, avg_g, avg_b);

    // Gently lift saturation & brightness so the ambient glow always reads luxuriously on #080A10
    hsv_to_rgb(h, s.clamp(0.55, 0.90), v.clamp(0.68, 0.95))
}

/// A che punto è il brano. I lettori lo dicono ogni tanto (i browser solo quando cambia qualcosa): in mezzo si conta.
struct Posizione {
    detta: f32,
    base: f32,
    da: Instant,
    suona: bool,
}

impl Posizione {
    /// `eta`: da quanti secondi il lettore l'ha detta.
    fn passo(&mut self, detta: f32, eta: f32, suona: bool, nuovo: bool, durata: f32, ora: Instant) -> f32 {
        let avanti = if self.suona { ora.saturating_duration_since(self.da).as_secs_f32() } else { 0.0 };
        if nuovo || (detta - self.detta).abs() > 0.45 {
            // Un'ora assurda vuol dire che il lettore non la tiene aggiornata
            let eta = if suona && eta > 0.0 && detta + eta < durata { eta } else { 0.0 };
            (self.detta, self.base, self.da) = (detta, detta + eta, ora);
        } else if suona != self.suona {
            // In pausa e di nuovo in corsa senza una posizione nuova: si resta dove si era arrivati
            (self.base, self.da) = (self.base + avanti, ora);
        }
        self.suona = suona;
        let avanti = if suona { ora.saturating_duration_since(self.da).as_secs_f32() } else { 0.0 };
        (self.base + avanti).clamp(0.0, durata)
    }
}

/// Secondi da un'ora di Windows a adesso.
fn eta(quando: i64) -> f32 {
    let ora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64()) + 11_644_473_600.0;
    (ora - quando as f64 / TICKS_PER_SEC) as f32
}

pub fn spawn_media_worker(data: SharedData, rx: Receiver<MediaCommand>) {
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let wic: Option<IWICImagingFactory> =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };

        let mut manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()
            .and_then(|op| op.get().ok());
        let mut last_mgr_retry = Instant::now();

        let mut cached_track_key = String::new();
        let mut cached_art: Option<AlbumArt> = None;
        let mut cached_accent: [u8; 3] = DEFAULT_ACCENT;
        let mut art_retries_left: u8 = 0;
        let mut next_art_id: u64 = 1;

        let mut posizione = Posizione { detta: 0.0, base: 0.0, da: Instant::now(), suona: false };

        // VLC 3 Windows non lo vede: lo si cerca a parte, una volta al secondo
        let mut vlc: Option<crate::vlc::Vlc> = None;
        let mut da_vlc = false;
        let mut giro = 0u32;

        loop {
            // Wake immediately on commands, otherwise poll every 250ms
            let first_cmd = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(cmd) => Some(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };

            if manager.is_none() && last_mgr_retry.elapsed() >= Duration::from_secs(5) {
                manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .ok()
                    .and_then(|op| op.get().ok());
                last_mgr_retry = Instant::now();
            }

            let mut cmds = Vec::new();
            if let Some(c) = first_cmd {
                cmds.push(c);
                while let Ok(more) = rx.try_recv() {
                    cmds.push(more);
                }
            }

            // I tasti vanno a chi si vede
            if let Some(v) = vlc.as_ref().filter(|_| da_vlc && !cmds.is_empty()) {
                for cmd in cmds.drain(..) {
                    let tasto = match cmd {
                        MediaCommand::PlayPause => crate::vlc::PLAY_PAUSA,
                        MediaCommand::Next => crate::vlc::SUCCESSIVO,
                        MediaCommand::Prev => crate::vlc::PRECEDENTE,
                        MediaCommand::SeekRatio(_) => continue,
                    };
                    crate::vlc::comando(v.finestra, tasto);
                }
                // Al prossimo giro si guarda com'è andata
                giro = 3;
            }

            if !cmds.is_empty() {
                if let Some(ref mgr) = manager {
                    if let Ok(sess) = mgr.GetCurrentSession() {
                        for cmd in cmds {
                            match cmd {
                                MediaCommand::PlayPause => {
                                    let _ = sess
                                        .TryTogglePlayPauseAsync()
                                        .ok()
                                        .and_then(|o| o.get().ok());
                                }
                                MediaCommand::Next => {
                                    let _ = sess
                                        .TrySkipNextAsync()
                                        .ok()
                                        .and_then(|o| o.get().ok());
                                }
                                MediaCommand::Prev => {
                                    let _ = sess
                                        .TrySkipPreviousAsync()
                                        .ok()
                                        .and_then(|o| o.get().ok());
                                }
                                MediaCommand::SeekRatio(ratio) => {
                                    if let Ok(tl) = sess.GetTimelineProperties() {
                                        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                                        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                                        if end > start {
                                            let r = ratio.clamp(0.0, 1.0) as f64;
                                            let target =
                                                start + ((end - start) as f64 * r).round() as i64;
                                            if sess
                                                .TryChangePlaybackPositionAsync(target)
                                                .ok()
                                                .and_then(|o| o.get().ok())
                                                .unwrap_or(false)
                                            {
                                                let p = ((target - start) as f64 / TICKS_PER_SEC) as f32;
                                                (posizione.detta, posizione.base, posizione.da) = (p, p, Instant::now());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let mut info = MediaInfo::default();
            if let Some(ref mgr) = manager {
                if let Ok(sess) = mgr.GetCurrentSession() {
                    info.has_session = true;
                    if let Ok(pb) = sess.GetPlaybackInfo() {
                        if let Ok(status) = pb.PlaybackStatus() {
                            info.playing = status
                                == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
                        }
                        if let Ok(controls) = pb.Controls() {
                            info.can_seek = controls.IsPlaybackPositionEnabled().unwrap_or(false);
                        }
                    }
                    if let Ok(app_id) = sess.SourceAppUserModelId() {
                        info.app = app_id.to_string();
                        info.source_app = clean_app_name(&info.app);
                    }

                    let props_opt = sess
                        .TryGetMediaPropertiesAsync()
                        .ok()
                        .and_then(|op| op.get().ok());
                    if let Some(ref props) = props_opt {
                        info.title = props.Title().map(|s| s.to_string()).unwrap_or_default();
                        info.artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
                        info.album = props
                            .AlbumTitle()
                            .map(|s| s.to_string())
                            .unwrap_or_default();
                    }

                    let track_key = format!(
                        "{}|{}|{}|{}",
                        info.source_app, info.title, info.artist, info.album
                    );
                    let track_changed = track_key != cached_track_key;
                    if track_changed {
                        cached_track_key = track_key;
                        cached_art = None;
                        cached_accent = DEFAULT_ACCENT;
                        art_retries_left = 4;
                    }

                    // Decode album art only when track changes (with brief retries if thumbnail lags)
                    if cached_art.is_none() && art_retries_left > 0 {
                        art_retries_left -= 1;
                        if let (Some(ref props), Some(ref wic_factory)) = (&props_opt, &wic) {
                            if let Ok(thumb) = props.Thumbnail() {
                                if let Some(raw) = read_thumbnail_bytes(&thumb) {
                                    if let Some((w, h, bgra)) =
                                        decode_album_art_wic(wic_factory, &raw)
                                    {
                                        cached_accent = extract_accent_rgb(&bgra);
                                        cached_art = Some(AlbumArt {
                                            id: next_art_id,
                                            width: w,
                                            height: h,
                                            bgra_premul: Arc::new(bgra),
                                        });
                                        next_art_id = next_art_id.wrapping_add(1).max(1);
                                        art_retries_left = 0;
                                    }
                                }
                            }
                        }
                    }

                    // Timeline reading + smooth playback interpolation
                    if let Ok(tl) = sess.GetTimelineProperties() {
                        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                        let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);

                        let dur_secs = ((end - start).max(0) as f64 / TICKS_PER_SEC) as f32;
                        let raw_pos_secs = ((pos - start).max(0) as f64 / TICKS_PER_SEC) as f32;

                        if dur_secs > 0.5 {
                            info.duration_secs = dur_secs;
                            let eta = tl.LastUpdatedTime().map_or(0.0, |t| eta(t.UniversalTime));
                            info.position_secs = posizione.passo(raw_pos_secs, eta, info.playing, track_changed, dur_secs, Instant::now());
                        }
                    }

                    info.album_art = cached_art.clone();
                    info.accent_rgb = cached_accent;
                } else {
                    cached_track_key.clear();
                    cached_art = None;
                    cached_accent = DEFAULT_ACCENT;
                    posizione.suona = false;
                }
            }

            if giro % 4 == 0 {
                vlc = crate::vlc::trova();
            }
            giro = giro.wrapping_add(1);
            // Si mostra VLC quando suona, o quando non c'è altro; in pausa resta lui
            da_vlc = vlc.as_ref().is_some_and(|v| !info.playing && !info.app.to_lowercase().contains("vlc") && (v.suona || !info.has_session || da_vlc));
            if let Some(v) = vlc.as_ref().filter(|_| da_vlc) {
                info = MediaInfo { has_session: true, playing: v.suona, title: v.titolo.clone(), source_app: "VLC".into(), app: v.exe.clone(), ..MediaInfo::default() };
            }

            if let Ok(mut guard) = data.lock() {
                guard.media = info;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_app_name_normalizes_known_players() {
        assert_eq!(clean_app_name("Spotify.exe"), "Spotify");
        assert_eq!(
            clean_app_name("Brave.Q2QWMV4..."),
            "Brave"
        );
        assert_eq!(clean_app_name("msedge.exe"), "Edge");
        assert_eq!(clean_app_name("vlc.exe"), "VLC");
    }

    #[test]
    fn la_posizione_non_salta_e_non_resta_indietro() {
        let t = Instant::now();
        let s = |x: f32| t + Duration::from_secs_f32(x);
        let mut p = Posizione { detta: 0.0, base: 0.0, da: t, suona: false };
        // Il notch parte a brano iniziato: il browser aveva detto "0" quaranta secondi fa
        assert_eq!(p.passo(0.0, 40.0, true, true, 200.0, s(0.0)), 40.0);
        assert!((p.passo(0.0, 45.0, true, false, 200.0, s(5.0)) - 45.0).abs() < 0.01);
        // Pausa e ripresa senza una posizione nuova: si resta lì
        assert!((p.passo(0.0, 46.0, false, false, 200.0, s(6.0)) - 46.0).abs() < 0.01);
        assert!((p.passo(0.0, 90.0, false, false, 200.0, s(50.0)) - 46.0).abs() < 0.01);
        assert!((p.passo(0.0, 91.0, true, false, 200.0, s(51.0)) - 46.0).abs() < 0.01);
        assert!((p.passo(0.0, 93.0, true, false, 200.0, s(53.0)) - 48.0).abs() < 0.01);
        // Si salta avanti; poi un lettore con l'ora sballata
        assert_eq!(p.passo(120.0, 0.0, true, false, 200.0, s(54.0)), 120.0);
        assert_eq!(p.passo(10.0, 9.0e9, true, false, 200.0, s(55.0)), 10.0);
    }

    #[test]
    fn extract_accent_picks_vibrant_color() {
        // Pure vibrant coral-red pixels in BGRA premultiplied
        let mut bgra = Vec::with_capacity(64 * 64 * 4);
        for _ in 0..(64 * 64) {
            bgra.extend_from_slice(&[50, 70, 235, 255]);
        }
        let rgb = extract_accent_rgb(&bgra);
        assert!(rgb[0] > 170, "expected strong red channel, got {:?}", rgb);
        assert!(rgb[0] > rgb[1] && rgb[0] > rgb[2]);
    }

    #[test]
    fn extract_accent_falls_back_on_monochrome() {
        let mut bgra = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..(32 * 32) {
            bgra.extend_from_slice(&[20, 20, 20, 255]);
        }
        assert_eq!(extract_accent_rgb(&bgra), DEFAULT_ACCENT);
    }
}
