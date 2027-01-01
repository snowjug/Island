//! Luce notturna. Windows non offre un comando ai programmi: lo stato sta in un blocco binario del registro,
//! e scriverlo la accende e la spegne subito. Se il formato non è quello atteso, non si tocca niente.
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, RRF_RT_REG_BINARY,
};

const CHIAVE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate");
const TESTA: [u8; 4] = [0x43, 0x42, 1, 0];

fn leggi() -> Option<Vec<u8>> {
    let mut b = vec![0u8; 512];
    let mut n = b.len() as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, CHIAVE, w!("Data"), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)) }.ok().ok()?;
    b.truncate(n as usize);
    Some(b)
}

/// Il blocco: testa, ora di modifica (5 byte), lunghezza del contenuto, testa, contenuto. "10 00" all'inizio = accesa.
fn capisci(b: &[u8]) -> Option<bool> {
    let buono = b.len() > 30 && b[..4] == TESTA && b[8] == 0x2a && b[9] == 6 && b[15] == 0x2a && b[16] == 0x2b && b[17] == 0x0e
        && b[19..23] == TESTA && 19 + b[18] as usize <= b.len();
    buono.then(|| b[23] == 0x10 && b[24] == 0)
}

fn girata(b: &[u8], ora: u64) -> Option<Vec<u8>> {
    let accesa = capisci(b)?;
    let mut v = b.to_vec();
    if accesa {
        v.drain(23..25);
        v[18] -= 2;
    } else {
        v.splice(23..23, [0x10, 0]);
        v[18] += 2;
    }
    let mut t = ora;
    for (i, x) in v[10..15].iter_mut().enumerate() {
        *x = (t & 0x7f) as u8 | if i < 4 { 0x80 } else { 0 };
        t >>= 7;
    }
    Some(v)
}

pub fn accesa() -> Option<bool> {
    capisci(&leggi()?)
}

/// Il nuovo stato, o None se non si può.
pub fn cambia() -> Option<bool> {
    let v = girata(&leggi()?, crate::t3::adesso() as u64)?;
    unsafe {
        let mut k = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, CHIAVE, 0, KEY_SET_VALUE, &mut k).ok().ok()?;
        let r = RegSetValueExW(k, w!("Data"), 0, REG_BINARY, Some(&v));
        let _ = RegCloseKey(k);
        r.ok().ok()?;
    }
    capisci(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPENTA: [u8; 38] = [
        0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6, 0xca, 0x93, 0xe6, 0xd1, 6, 0x2a, 0x2b, 0x0e, 0x10, 0x43, 0x42, 1, 0, 0xc6, 0x14, 0xbb, 0xd8,
        0x96, 0xbc, 0xb7, 0xcf, 0xc0, 0xee, 1, 0, 0, 0, 0,
    ];

    #[test]
    fn si_accende_e_torna_come_prima() {
        assert_eq!(capisci(&SPENTA), Some(false));
        let a = girata(&SPENTA, 1_782_000_000).unwrap();
        assert_eq!((capisci(&a), a.len(), a[18]), (Some(true), 40, 0x12));
        let mut s = girata(&a, 1_782_000_001).unwrap();
        s[10..15].copy_from_slice(&SPENTA[10..15]);
        assert_eq!(s, SPENTA);
    }

    #[test]
    fn un_formato_sconosciuto_non_si_tocca() {
        let mut b = SPENTA;
        b[17] = 0;
        assert_eq!(girata(&b, 1), None);
        assert_eq!(girata(&SPENTA[..20], 1), None);
    }
}
