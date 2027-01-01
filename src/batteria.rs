//! Batteria e caricatore, sui portatili.
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::eventi::Tipo;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Batteria {
    pub pct: u8,
    pub in_carica: bool,
}

/// None sui PC fissi.
pub fn leggi() -> Option<Batteria> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    // 128 = nessuna batteria, 255 = non si sa
    (s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 && s.BatteryLifePercent <= 100).then_some(Batteria { pct: s.BatteryLifePercent, in_carica: s.ACLineStatus == 1 })
}

impl Batteria {
    pub fn icona(self) -> &'static str {
        match self.pct {
            _ if self.in_carica => "battery-charging",
            0..=20 => "battery-low",
            21..=60 => "battery-medium",
            61..=90 => "battery-high",
            _ => "battery-full",
        }
    }
}

/// Cosa vale la pena dire: attaccata, staccata, o appena scesa sotto il 20 e il 10%.
pub fn novita(prima: Batteria, ora: Batteria) -> Option<Tipo> {
    match (prima.in_carica, ora.in_carica) {
        (false, true) => Some(Tipo::InCarica),
        (true, false) => Some(Tipo::Staccata),
        (false, false) if [20, 10].iter().any(|s| prima.pct > *s && ora.pct <= *s) => Some(Tipo::Scarica),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avvisa_solo_quando_serve() {
        let b = |pct, in_carica| Batteria { pct, in_carica };
        assert_eq!(novita(b(50, false), b(50, true)), Some(Tipo::InCarica));
        assert_eq!(novita(b(50, true), b(50, false)), Some(Tipo::Staccata));
        assert_eq!(novita(b(21, false), b(20, false)), Some(Tipo::Scarica));
        assert_eq!(novita(b(20, false), b(19, false)), None, "una volta sola");
        assert_eq!(novita(b(11, false), b(9, false)), Some(Tipo::Scarica));
        assert_eq!(novita(b(19, true), b(21, true)), None);
    }
}
