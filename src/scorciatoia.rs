//! Le combinazioni di tasti che valgono in qualsiasi programma: aprire il pannello, copiare il testo dallo schermo, leggere le notifiche,
//! spegnere il microfono, andare da chi aspetta.
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_WIN};

/// Nome da mostrare, modificatori, tasto. La prima è "nessuna".
pub const SCELTE: [(&str, HOT_KEY_MODIFIERS, u32); 3] = [
    ("", HOT_KEY_MODIFIERS(0), 0),
    ("Ctrl+Alt+N", HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0), 0x4E),
    ("Win+Alt+N", HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0), 0x4E),
];

pub const PER_IL_TESTO: [(&str, HOT_KEY_MODIFIERS, u32); 3] = [
    ("", HOT_KEY_MODIFIERS(0), 0),
    ("Ctrl+Alt+T", HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0), 0x54),
    ("Win+Alt+C", HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0), 0x43),
];

pub const PER_LE_NOTIFICHE: [(&str, HOT_KEY_MODIFIERS, u32); 3] = [
    ("", HOT_KEY_MODIFIERS(0), 0),
    ("Ctrl+Alt+M", HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0), 0x4D),
    ("Win+Alt+J", HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0), 0x4A),
];

pub const PER_IL_MICROFONO: [(&str, HOT_KEY_MODIFIERS, u32); 3] = [
    ("", HOT_KEY_MODIFIERS(0), 0),
    ("Ctrl+Alt+V", HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0), 0x56),
    ("Win+Alt+V", HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0), 0x56),
];

pub const PER_CHI_ASPETTA: [(&str, HOT_KEY_MODIFIERS, u32); 3] = [
    ("", HOT_KEY_MODIFIERS(0), 0),
    ("Ctrl+Alt+A", HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0), 0x41),
    ("Win+Alt+A", HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0), 0x41),
];

/// L'ha già presa un altro programma: pannello, testo, notifiche, microfono, chi aspetta, a schermo intero
pub static OCCUPATE: [AtomicBool; 6] = [const { AtomicBool::new(false) }; 6];

pub const PANNELLO: usize = 1;
pub const TESTO: usize = 2;
pub const NOTIFICHE: usize = 3;
pub const MICROFONO: usize = 4;
pub const ASPETTA: usize = 5;
/// Come `PANNELLO`, ma presa solo finché c'è qualcosa a schermo intero
pub const INTERO: usize = 6;

/// Va chiamata dal thread della finestra, che poi riceve WM_HOTKEY.
/// `cosa` arriva insieme al messaggio: `PANNELLO`, `TESTO`…
pub fn registra(hwnd: HWND, cosa: usize, quale: u8) {
    let scelte = [&SCELTE, &PER_IL_TESTO, &PER_LE_NOTIFICHE, &PER_IL_MICROFONO, &PER_CHI_ASPETTA, &SCELTE][cosa - 1];
    unsafe {
        let _ = UnregisterHotKey(hwnd, cosa as i32);
        let ok = match scelte.get(quale as usize) {
            Some((_, m, t)) if *t != 0 => RegisterHotKey(hwnd, cosa as i32, *m | MOD_NOREPEAT, *t).is_ok(),
            _ => true,
        };
        OCCUPATE[cosa - 1].store(!ok, Ordering::Relaxed);
    }
}
