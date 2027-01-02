//! Real-time Windows toast notifications for unpackaged apps.
//!
//! Windows persists every toast in `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db(-wal)`.
//! A watcher thread blocks on `ReadDirectoryChangesW` (zero polling CPU); on change we snapshot the DB
//! (+wal/shm) to %TEMP% and query it through the OS-provided `winsqlite3.dll` (loaded dynamically, no C build).

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HMODULE, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use crate::lingua::tr;
use crate::state::{NotificationItem, SharedData};

/// Sono raggruppate per app: di più non si leggerebbero.
const MAX_ITEMS: usize = 50;
const QUERY: &str = "select n.Id, n.ArrivalTime, ifnull(h.PrimaryId,''), cast(n.Payload as text) \
    from Notification n left join NotificationHandler h on h.RecordId = n.HandlerId \
    where n.Type = 'toast' order by n.ArrivalTime desc limit 50";

#[derive(Clone, Copy, Debug)]
pub enum NotifCommand {
    Refresh,
    Dismiss(u64),
    ClearAll,
    MarkRead,
}

// ---------------------------------------------------------------------------
// Minimal dynamic winsqlite3 binding
// ---------------------------------------------------------------------------

type SqOpen = unsafe extern "C" fn(*const u8, *mut *mut c_void, i32, *const u8) -> i32;
type SqPrepare = unsafe extern "C" fn(*mut c_void, *const u8, i32, *mut *mut c_void, *mut *const u8) -> i32;
type SqStep = unsafe extern "C" fn(*mut c_void) -> i32;
type SqColText = unsafe extern "C" fn(*mut c_void, i32) -> *const u8;
type SqColBytes = unsafe extern "C" fn(*mut c_void, i32) -> i32;
type SqFinalize = unsafe extern "C" fn(*mut c_void) -> i32;
type SqClose = unsafe extern "C" fn(*mut c_void) -> i32;

pub struct Sqlite {
    _lib: HMODULE,
    open: SqOpen,
    prepare: SqPrepare,
    step: SqStep,
    colonne: SqStep,
    col_text: SqColText,
    col_bytes: SqColBytes,
    finalize: SqFinalize,
    close: SqClose,
}

impl Sqlite {
    pub fn load() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
            macro_rules! sym {
                ($name:literal) => {
                    std::mem::transmute(GetProcAddress(lib, PCSTR(concat!($name, "\0").as_ptr()))?)
                };
            }
            Some(Self {
                _lib: lib,
                open: sym!("sqlite3_open_v2"),
                prepare: sym!("sqlite3_prepare_v2"),
                step: sym!("sqlite3_step"),
                colonne: sym!("sqlite3_column_count"),
                col_text: sym!("sqlite3_column_text"),
                col_bytes: sym!("sqlite3_column_bytes"),
                finalize: sym!("sqlite3_finalize"),
                close: sym!("sqlite3_close"),
            })
        }
    }

    /// Tutte le righe come testo. `modo`: 1 = sola lettura, 2 = lettura e scrittura.
    pub fn interroga(&self, path: &str, modo: i32, sql: &str) -> Option<Vec<Vec<String>>> {
        unsafe {
            let cpath = format!("{path}\0");
            let mut db: *mut c_void = std::ptr::null_mut();
            if (self.open)(cpath.as_ptr(), &mut db, modo, std::ptr::null()) != 0 || db.is_null() {
                if !db.is_null() {
                    (self.close)(db);
                }
                return None;
            }
            let sql = format!("{sql}\0");
            let mut st: *mut c_void = std::ptr::null_mut();
            if (self.prepare)(db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) != 0 || st.is_null() {
                (self.close)(db);
                return None;
            }
            let text = |col: i32| -> String {
                let p = (self.col_text)(st, col);
                if p.is_null() {
                    return String::new();
                }
                let n = (self.col_bytes)(st, col).max(0) as usize;
                String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned()
            };
            let colonne = (self.colonne)(st);
            let mut rows = Vec::new();
            let fine = loop {
                match (self.step)(st) {
                    100 => rows.push((0..colonne).map(text).collect()),
                    r => break r,
                }
            };
            (self.finalize)(st);
            (self.close)(db);
            // 101 = finito davvero; altrimenti l'archivio era occupato
            (fine == 101).then_some(rows)
        }
    }

    /// Runs the notification query against a (copied) database file.
    fn query_notifications(&self, path: &str) -> Option<Vec<RawNotification>> {
        // Lettura e scrittura: la copia è nostra e il recupero del WAL ne ha bisogno
        let righe = self.interroga(path, 2, QUERY)?;
        Some(righe.into_iter().filter_map(|c| {
            let [id, quando, primary_id, payload] = <[String; 4]>::try_from(c).ok()?;
            Some(RawNotification { id: id.parse().ok()?, arrival_filetime: quando.parse().ok()?, primary_id, payload })
        }).collect())
    }
}

struct RawNotification {
    id: u64,
    arrival_filetime: i64,
    primary_id: String,
    payload: String,
}

// ---------------------------------------------------------------------------
// Parsing helpers (unit-tested)
// ---------------------------------------------------------------------------

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(end) = tail.find(';').filter(|&e| e <= 10) {
            let ent = &tail[1..end];
            let rep = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

fn attr_value(tag: &str, name: &str) -> Option<String> {
    // Gli attributi possono stare fra virgolette o apici; lo spazio davanti evita "xxlaunch"
    ['"', '\''].iter().find_map(|v| {
        let pat = format!(" {name}={v}");
        let start = tag.find(&pat)? + pat.len();
        let end = tag[start..].find(*v)? + start;
        Some(decode_entities(&tag[start..end]))
    })
}

/// Returns (title, body, header_title) from a toast XML payload.
pub fn parse_toast_xml(xml: &str) -> (String, String, Option<String>) {
    let mut texts: Vec<String> = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<text") {
        let after = &rest[i + 5..];
        // ensure it's "<text" followed by space, '>' or '/'
        let next = after.chars().next().unwrap_or(' ');
        if !(next == ' ' || next == '>' || next == '/') {
            rest = after;
            continue;
        }
        let Some(tag_end) = after.find('>') else { break };
        let tag = &after[..tag_end];
        if tag.ends_with('/') {
            rest = &after[tag_end + 1..];
            continue;
        }
        let body_start = tag_end + 1;
        let Some(close) = after[body_start..].find("</text>") else { break };
        let content = decode_entities(after[body_start..body_start + close].trim());
        let attribution = attr_value(tag, "placement").as_deref() == Some("attribution");
        if !content.is_empty() && !attribution {
            texts.push(content);
        }
        rest = &after[body_start + close + 7..];
    }
    let header = xml.find("<header").and_then(|i| {
        let tag_end = xml[i..].find('>')? + i;
        attr_value(&xml[i..tag_end], "title")
    });
    let mut it = texts.into_iter();
    let title = it.next().unwrap_or_default();
    let body = it.collect::<Vec<_>>().join("\n");
    (title, body, header.filter(|h| !h.trim().is_empty()))
}

fn hsv_accent(seed: &str) -> [u8; 3] {
    let mut h: u32 = 2166136261;
    for b in seed.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32;
    let (s, v) = (0.62_f32, 0.95_f32);
    let c = v * s;
    let x = c * (1.0 - (((hue / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    ]
}

/// Clean app name + brand accent colour from the raw AppUserModelId / header title.
pub fn app_identity(primary_id: &str, header: Option<&str>) -> (String, [u8; 3]) {
    let lower = primary_id.to_lowercase();
    let known: &[(&str, &str, [u8; 3])] = &[
        ("discord", "Discord", [88, 101, 242]),
        ("whatsapp", "WhatsApp", [37, 211, 102]),
        ("telegram", "Telegram", [42, 171, 238]),
        ("spotify", "Spotify", [30, 215, 96]),
        ("steam", "Steam", [102, 192, 244]),
        ("brave", "Brave", [251, 84, 43]),
        ("chrome", "Chrome", [66, 133, 244]),
        ("firefox", "Firefox", [255, 113, 57]),
        ("msedge", "Edge", [50, 190, 200]),
        ("outlook", tr("Posta"), [10, 132, 255]),
        ("microsoft.windowscommunicationsapps", tr("Posta"), [10, 132, 255]),
        ("teams", "Teams", [98, 100, 167]),
        ("slack", "Slack", [224, 30, 90]),
        ("battle.net", "Battle.net", [0, 174, 255]),
        ("epicgames", "Epic Games", [200, 200, 210]),
        ("xbox", "Xbox", [16, 185, 16]),
        ("nvidia", "NVIDIA", [118, 185, 0]),
        ("powershell", "PowerShell", [56, 120, 220]),
        ("windowsterminal", tr("Terminale"), [76, 194, 255]),
        ("windows.defender", tr("Sicurezza di Windows"), [59, 130, 246]),
        ("securityhealth", tr("Sicurezza di Windows"), [59, 130, 246]),
        ("windows.systemtoast", tr("Sistema"), [167, 139, 250]),
        ("microsoft.windows.", tr("Sistema"), [167, 139, 250]),
        ("windowsupdate", "Windows Update", [56, 189, 248]),
    ];
    for (needle, name, rgb) in known {
        if lower.contains(needle) {
            return (name.to_string(), *rgb);
        }
    }
    let name = header
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| {
            let seg = primary_id.split('!').next().unwrap_or(primary_id);
            // Path-style AUMIDs, e.g. "{GUID}\WindowsPowerShell\v1.0\powershell.exe" -> "powershell"
            let seg = seg.rsplit(['\\', '/']).next().unwrap_or(seg);
            let seg = seg
                .strip_suffix(".exe")
                .or_else(|| seg.strip_suffix(".EXE"))
                .unwrap_or(seg);
            let seg = seg.rsplit('.').next().unwrap_or(seg);
            let seg = seg.split('_').next().unwrap_or(seg).trim();
            if seg.is_empty() {
                "App".to_string()
            } else {
                let mut c = seg.chars();
                format!("{}{}", c.next().unwrap().to_uppercase(), c.as_str())
            }
        });
    let accent = hsv_accent(&name);
    (name, accent)
}

fn filetime_to_local_hhmm_unix(ft: i64) -> (String, i64) {
    let unix = ft / 10_000_000 - 11_644_473_600;
    unsafe {
        let f = FILETIME {
            dwLowDateTime: (ft as u64 & 0xFFFF_FFFF) as u32,
            dwHighDateTime: ((ft as u64) >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        if FileTimeToSystemTime(&f, &mut utc).is_ok()
            && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok()
        {
            return (format!("{:02}:{:02}", local.wHour, local.wMinute), unix);
        }
    }
    ("--:--".to_string(), unix)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

fn build_item(raw: &RawNotification, read: bool) -> NotificationItem {
    let (title, body, header) = parse_toast_xml(&raw.payload);
    let (app_name, accent) = app_identity(&raw.primary_id, header.as_deref());
    let (time_hhmm, unix) = filetime_to_local_hhmm_unix(raw.arrival_filetime);
    let testa = raw.payload.find("<toast").map_or("", |i| raw.payload[i..].split('>').next().unwrap_or(""));
    let title = if title.is_empty() { app_name.clone() } else { title };
    NotificationItem {
        id: raw.id,
        app_id: raw.primary_id.clone(),
        app_name,
        app_accent_rgb: accent,
        title: truncate_chars(&title, 90),
        body: truncate_chars(&body, 220),
        time_hhmm,
        arrival_unix: unix,
        read,
        attiva: attr_value(testa, "launch").unwrap_or_default(),
        protocollo: attr_value(testa, "activationType").as_deref() == Some("protocol"),
    }
}

// ---------------------------------------------------------------------------
// Snapshot + worker
// ---------------------------------------------------------------------------

fn notifications_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Microsoft").join("Windows").join("Notifications"))
}

fn snapshot_dir() -> PathBuf {
    std::env::temp_dir().join(crate::pacchetto::CARTELLA).join("wpn")
}

fn mtime_key(dir: &PathBuf) -> (u64, Option<SystemTime>, u64, Option<SystemTime>) {
    let m = |n: &str| std::fs::metadata(dir.join(n)).ok();
    let a = m("wpndatabase.db");
    let b = m("wpndatabase.db-wal");
    (
        a.as_ref().map(|x| x.len()).unwrap_or(0),
        a.and_then(|x| x.modified().ok()),
        b.as_ref().map(|x| x.len()).unwrap_or(0),
        b.and_then(|x| x.modified().ok()),
    )
}

/// SQLite's WAL-index header (first 48 bytes of `-shm`) changes on every commit, and unlike directory
/// change notifications / file timestamps (lazily flushed by NTFS, ~1 s late) it is updated immediately.
pub fn shm_token(file: &mut Option<std::fs::File>, shm: &std::path::Path) -> u64 {
    use std::os::windows::fs::{FileExt, OpenOptionsExt};
    if file.is_none() {
        *file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(7)
            .open(shm)
            .ok();
    }
    let Some(f) = file.as_ref() else {
        return 0;
    };
    let mut buf = [0u8; 48];
    match f.seek_read(&mut buf, 0) {
        Ok(n) if n >= 32 => buf.iter().fold(1469598103934665603u64, |h, &b| (h ^ b as u64).wrapping_mul(1099511628211)),
        _ => {
            *file = None;
            0
        }
    }
}

fn take_snapshot(src: &PathBuf) -> Option<String> {
    let dst = snapshot_dir();
    std::fs::create_dir_all(&dst).ok()?;
    for f in ["wpndatabase.db", "wpndatabase.db-wal", "wpndatabase.db-shm"] {
        let from = src.join(f);
        let to = dst.join(f);
        if from.exists() {
            std::fs::copy(&from, &to).ok()?;
        } else {
            let _ = std::fs::remove_file(&to);
        }
    }
    Some(dst.join("wpndatabase.db").to_string_lossy().into_owned())
}

/// Si legge da una copia, che serve solo il tempo di leggerla: dentro ci sono i messaggi.
fn leggi_notifiche(sql: &Sqlite, dir: &PathBuf) -> Option<Vec<RawNotification>> {
    let righe = take_snapshot(dir).and_then(|p| sql.query_notifications(&p));
    for f in ["wpndatabase.db", "wpndatabase.db-wal", "wpndatabase.db-shm"] {
        let _ = std::fs::remove_file(snapshot_dir().join(f));
    }
    righe
}

/// Blocks on ReadDirectoryChangesW and nudges the worker (debounced by the worker).
fn spawn_watcher(dir: PathBuf, tx: Sender<NotifCommand>) {
    thread::spawn(move || unsafe {
        let wide: Vec<u16> = dir.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        let handle = match CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return, // worker's 5s poll fallback still works
        };
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let mut returned = 0u32;
            let ok = ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE,
                Some(&mut returned),
                None,
                None,
            )
            .is_ok();
            if !ok {
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            if tx.send(NotifCommand::Refresh).is_err() {
                let _ = CloseHandle(handle);
                return;
            }
        }
    });
}

/// Le ultime notifiche vere, per provarne l'aspetto nel banco.
#[cfg(feature = "banco")]
pub fn ultime() -> Vec<NotificationItem> {
    let v = notifications_dir().and_then(|d| leggi_notifiche(&Sqlite::load()?, &d));
    v.unwrap_or_default().iter().map(|r| build_item(r, false)).collect()
}

pub fn spawn_notification_worker(data: SharedData, tx: Sender<NotifCommand>, rx: Receiver<NotifCommand>) {
    let Some(dir) = notifications_dir() else {
        return;
    };
    spawn_watcher(dir.clone(), tx);

    thread::spawn(move || {
        let Some(sql) = Sqlite::load() else {
            return;
        };
        // L'ora di arrivo della più recente vista, None finché non si è letto niente
        let mut massimo: Option<i64> = None;
        let file_tolte = crate::pacchetto::dati().map(|d| d.join("tolte.json"));
        let mut tolte = file_tolte.as_deref().map(leggi_tolte).unwrap_or_default();
        let mut items: Vec<NotificationItem> = Vec::new();
        let mut latest_seq: u64 = 0;
        let mut last_key = (u64::MAX, None, 0u64, None);
        let mut last_refresh = crate::fa(Duration::from_secs(10));
        let mut shm: Option<std::fs::File> = None;
        let file_shm = dir.join("wpndatabase.db-shm");
        let mut last_token = shm_token(&mut shm, &file_shm);

        loop {
            let mut need_refresh = false;
            let mut publish_only = false;
            let mut force = false;
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(cmd) => {
                    let mut cmds = vec![cmd];
                    thread::sleep(Duration::from_millis(15));
                    while let Ok(more) = rx.try_recv() {
                        cmds.push(more);
                    }
                    let prima = tolte.len();
                    for c in cmds {
                        match c {
                            NotifCommand::Refresh => {
                                need_refresh = true;
                                force = true;
                            }
                            NotifCommand::Dismiss(id) => {
                                tolte.extend(items.iter().filter(|i| i.id == id).map(|i| (i.id, i.arrival_unix)));
                                items.retain(|i| i.id != id);
                                publish_only = true;
                            }
                            NotifCommand::ClearAll => {
                                tolte.extend(items.iter().map(|i| (i.id, i.arrival_unix)));
                                items.clear();
                                publish_only = true;
                            }
                            NotifCommand::MarkRead => {
                                for i in items.iter_mut() {
                                    i.read = true;
                                }
                                publish_only = true;
                            }
                        }
                    }
                    if tolte.len() != prima {
                        if let Some(f) = &file_tolte {
                            salva_tolte(f, &tolte);
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let token = shm_token(&mut shm, &file_shm);
            if token != last_token {
                last_token = token;
                need_refresh = true;
                force = true;
            } else if last_refresh.elapsed() > Duration::from_secs(5) {
                need_refresh = true;
            }

            if need_refresh {
                let key = mtime_key(&dir);
                if force || key != last_key || last_refresh.elapsed() > Duration::from_secs(30) {
                    // Anche quando va male: altrimenti si riproverebbe ogni 80 millisecondi
                    last_refresh = Instant::now();
                    if let Some(rows) = leggi_notifiche(&sql, &dir) {
                        last_key = key;
                        latest_seq = latest_seq.wrapping_add(aggiorna_elenco(&mut items, &rows, &tolte, &mut massimo));
                        publish_only = true;
                    }
                }
            }

            if publish_only {
                if let Ok(mut g) = data.lock() {
                    g.notifications.available = massimo.is_some();
                    g.notifications.latest_seq = latest_seq;
                    g.notifications.unread_count = items.iter().filter(|i| !i.read).count() as u32;
                    g.notifications.items = items.clone();
                }
            }
        }
    });
}

/// Mette nell'elenco quello che c'è adesso e dice quante sono appena arrivate. Nuova è solo una arrivata dopo tutte
/// quelle viste: una vecchia che rientra tra le ultime 50, perché ne sono state tolte altre, non lo è.
fn aggiorna_elenco(items: &mut Vec<NotificationItem>, rows: &[RawNotification], tolte: &HashSet<(u64, i64)>, massimo: &mut Option<i64>) -> u64 {
    let prima = *massimo;
    *massimo = Some(rows.iter().map(|r| r.arrival_filetime).fold(prima.unwrap_or(0), i64::max));
    // Quelle che Windows ha tolto dal centro notifiche
    items.retain(|i| rows.iter().any(|r| r.id == i.id));
    let mut nuove = 0;
    for raw in rows.iter().rev() {
        if items.iter().any(|i| i.id == raw.id) || tolte.contains(&(raw.id, filetime_to_local_hhmm_unix(raw.arrival_filetime).1)) {
            continue;
        }
        let nuova = prima.is_some_and(|m| raw.arrival_filetime > m);
        nuove += u64::from(nuova);
        items.push(build_item(raw, !nuova));
    }
    items.sort_by(|a, b| b.arrival_unix.cmp(&a.arrival_unix).then(b.id.cmp(&a.id)));
    items.truncate(MAX_ITEMS);
    nuove
}

/// Le notifiche tolte dal notch restano tolte al prossimo avvio: Windows le tiene ancora. Bastano numero e ora.
fn leggi_tolte(f: &std::path::Path) -> HashSet<(u64, i64)> {
    std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Vec<(u64, i64)>>(&b).ok()).unwrap_or_default().into_iter().collect()
}

fn salva_tolte(f: &std::path::Path, tolte: &HashSet<(u64, i64)>) {
    let mut v: Vec<&(u64, i64)> = tolte.iter().collect();
    // Di quelle vecchie Windows non si ricorda più
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v.truncate(500);
    let tmp = f.with_extension("json.tmp");
    if serde_json::to_vec(&v).is_ok_and(|b| std::fs::write(&tmp, b).is_ok()) {
        let _ = std::fs::rename(&tmp, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFENDER: &str = r#"<toast duration="short" launch="x" activationType="protocol"><visual><binding template="ToastGeneric"><text id="1">Analisi di sicurezza richiesta</text><text id="2">Per proteggere il dispositivo &amp; i dati, l'analisi potrebbe impiegare 10 secondi.</text></binding></visual><actions><action content="Ignora" arguments="dismiss"/></actions><header activationType="protocol" id="Windows_Defender_SecurityCenter_11012" title="Sicurezza di Windows" arguments=""/></toast>"#;

    #[test]
    fn parses_title_body_header_and_entities() {
        let (t, b, h) = parse_toast_xml(DEFENDER);
        assert_eq!(t, "Analisi di sicurezza richiesta");
        assert!(b.starts_with("Per proteggere il dispositivo & i dati"));
        assert_eq!(h.as_deref(), Some("Sicurezza di Windows"));
    }

    #[test]
    fn sa_dove_porta_il_clic() {
        let raw = |x: &str| RawNotification { id: 1, arrival_filetime: 0, primary_id: "a".into(), payload: x.into() };
        let i = build_item(&raw(DEFENDER), false);
        assert_eq!((i.attiva.as_str(), i.protocollo), ("x", true));
        let i = build_item(&raw("<?xml version='1.0'?><toast launch='chat=5&amp;m=2'><visual/><actions><action activationType=\"protocol\"/></actions></toast>"), false);
        assert_eq!((i.attiva.as_str(), i.protocollo), ("chat=5&m=2", false));
        assert_eq!(build_item(&raw("<toast><visual/></toast>"), false).attiva, "");
    }

    #[test]
    fn skips_attribution_and_empty_text() {
        let xml = r#"<toast><visual><binding template="ToastGeneric"><text>Mario</text><text>Ciao &#128512; &lt;3</text><text placement="attribution">via Mail</text></binding></visual></toast>"#;
        let (t, b, _) = parse_toast_xml(xml);
        assert_eq!(t, "Mario");
        assert_eq!(b, "Ciao 😀 <3");
    }

    #[test]
    fn identifies_known_apps_and_unknown_fallback() {
        let _g = crate::lingua::prova(crate::lingua::Lingua::Italiano);
        assert_eq!(app_identity("com.squirrel.Discord.Discord", None).0, "Discord");
        assert_eq!(app_identity("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", None).0, "WhatsApp");
        assert_eq!(app_identity("Windows.Defender.SecurityCenter", None).0, "Sicurezza di Windows");
        let (n, rgb) = app_identity("Contoso.Weird_abc!App", Some("Contoso Hub"));
        assert_eq!(n, "Contoso Hub");
        assert!(rgb.iter().any(|&c| c > 120));
    }

    #[test]
    fn truncates_with_ellipsis() {
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("abc", 4), "abc");
    }

    #[test]
    fn una_vecchia_che_rientra_non_e_nuova() {
        let n = |id, quando| RawNotification { id, arrival_filetime: quando, primary_id: String::new(), payload: String::new() };
        let ft = |s: i64| 134_000_000_000_000_000 + s * 10_000_000;
        let (mut items, mut massimo) = (Vec::new(), None);
        let mut tolte = HashSet::new();
        let passa = |items: &mut Vec<NotificationItem>, tolte: &HashSet<(u64, i64)>, massimo: &mut Option<i64>, rows: &[RawNotification]| {
            (aggiorna_elenco(items, rows, tolte, massimo), items.iter().map(|i| i.id).collect::<Vec<_>>())
        };
        // Quelle che c'erano all'avvio non sono nuove
        assert_eq!(passa(&mut items, &tolte, &mut massimo, &[n(3, ft(30)), n(2, ft(20))]), (0, vec![3, 2]));
        // Tolta la più recente, ne rientra una più vecchia
        tolte.extend(items.iter().filter(|i| i.id == 3).map(|i| (i.id, i.arrival_unix)));
        items.retain(|i| i.id != 3);
        assert_eq!(passa(&mut items, &tolte, &mut massimo, &[n(2, ft(20)), n(1, ft(10))]), (0, vec![2, 1]));
        assert_eq!(passa(&mut items, &tolte, &mut massimo, &[n(4, ft(40)), n(3, ft(30)), n(2, ft(20))]), (1, vec![4, 2]));
        // Anche dopo un riavvio quella tolta resta tolta, ma un numero riusato no
        let f = std::env::temp_dir().join(format!("island-tolte-{}.json", std::process::id()));
        salva_tolte(&f, &tolte);
        assert_eq!(leggi_tolte(&f), tolte);
        std::fs::remove_file(&f).unwrap();
        assert_eq!(passa(&mut Vec::new(), &tolte, &mut None, &[n(3, ft(30)), n(3, ft(90))]).1, [3]);
    }

    #[test]
    fn live_database_smoke_check() {
        let Some(dir) = notifications_dir() else { return };
        let Some(sql) = Sqlite::load() else { return };
        if dir.join("wpndatabase.db").exists() {
            let rows = leggi_notifiche(&sql, &dir).expect("query should succeed on live snapshot");
            for r in rows.iter().take(3) {
                let item = build_item(r, true);
                assert!(!item.app_name.is_empty());
            }
            assert!(!snapshot_dir().join("wpndatabase.db").exists(), "la copia coi messaggi resta in giro");
        }
    }
}
