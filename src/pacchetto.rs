//! Dove stanno le cose di Island, e cosa cambia quando arriva dal Microsoft Store: lì il programma gira dentro un
//! pacchetto, che non si può riscrivere e che tiene private le scritture in AppData e nel registro.
use std::path::PathBuf;
use std::sync::OnceLock;

use windows::core::{h, PWSTR};
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Storage::ApplicationData;
use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

/// Lo stesso nome dell'alias in `store/AppxManifest.xml`.
const ALIAS: &str = "island-notch.exe";
/// La cartella dei dati: "Island" e basta può essere di un altro programma.
pub const CARTELLA: &str = "IslandNotch";

pub fn impacchettato() -> bool {
    static SI: OnceLock<bool> = OnceLock::new();
    *SI.get_or_init(|| {
        // Il banco può far finta, per fotografare le pagine della versione dello Store
        if cfg!(feature = "banco") && std::env::var_os("STORE").is_some() {
            return true;
        }
        let mut n = 0;
        unsafe { GetCurrentPackageFullName(&mut n, PWSTR::null()) != APPMODEL_ERROR_NO_PACKAGE }
    })
}

pub fn locale() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA")).map(PathBuf::from)
}

/// Impostazioni, note degli agenti, ripiano. Dentro il pacchetto è la sua cartella vera, che anche gli altri
/// programmi vedono: quello che si trascina fuori dal ripiano o si apre col Blocco note deve esistere anche per loro.
pub fn dati() -> Option<PathBuf> {
    if impacchettato() {
        if let Ok(p) = ApplicationData::Current().and_then(|d| d.LocalFolder()).and_then(|f| f.Path()) {
            return Some(PathBuf::from(p.to_os_string()));
        }
    }
    locale().map(|d| d.join(CARTELLA))
}

/// Il programma da far chiamare: dentro il pacchetto l'alias, perché la sua cartella cambia a ogni versione.
pub fn programma() -> Option<PathBuf> {
    if impacchettato() {
        return locale().map(|d| d.join(r"Microsoft\WindowsApps").join(ALIAS));
    }
    std::env::current_exe().ok()
}

fn attivita() -> windows::core::Result<StartupTask> {
    StartupTask::GetAsync(h!("IslandStartup"))?.get()
}

pub fn avvio_acceso() -> bool {
    attivita().and_then(|t| t.State()).is_ok_and(|s| s == StartupTaskState::Enabled || s == StartupTaskState::EnabledByPolicy)
}

pub fn avvio(si: bool) {
    let Ok(t) = attivita() else { return };
    if !si {
        let _ = t.Disable();
    } else if t.RequestEnableAsync().and_then(|r| r.get()) == Ok(StartupTaskState::DisabledByUser) {
        // Spento da Gestione attività: lo può riaccendere solo l'utente
        crate::monitors::shell_open("ms-settings:startupapps");
    }
}
