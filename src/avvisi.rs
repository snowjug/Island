//! Clic su una notifica: fa quello che farebbe Windows, cioè porta al messaggio e non solo al programma.
use std::ffi::c_void;

use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::eventi::{sottochiavi, testo_registro};

/// Il punto d'ingresso con cui Windows avvisa un programma che si è cliccato su una sua notifica.
#[interface("53E31837-6600-4A81-9395-75CFFE746F94")]
unsafe trait IRichiamoNotifica: IUnknown {
    fn Activate(&self, app: PCWSTR, argomenti: PCWSTR, dati: *const c_void, n: u32) -> HRESULT;
}

/// System.AppUserModel.ToastActivatorCLSID
const ATTIVATORE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 26 };

fn voce(app: &str) -> Option<IShellItem2> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{app}")), None).ok() }
}

fn identificatore(s: &str) -> Option<GUID> {
    u128::from_str_radix(&s.replace(['{', '}', '-'], ""), 16).ok().map(GUID::from_u128)
}

/// Le app dello Store (es. WhatsApp) lo scrivono nel loro manifesto.
fn dal_pacchetto(app: &str) -> Option<GUID> {
    const BASE: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
    let (nome, autore) = app.split_once('!')?.0.rsplit_once('_')?;
    let (inizio, fine) = (format!("{nome}_").to_lowercase(), format!("_{autore}").to_lowercase());
    let k = sottochiavi(BASE).into_iter().find(|k| {
        let k = k.to_lowercase();
        k.starts_with(&inizio) && k.ends_with(&fine) && !k.contains("_neutral_split")
    })?;
    let dove = testo_registro(&format!("{BASE}\\{k}"), "PackageRootFolder")?;
    let m = std::fs::read_to_string(std::path::Path::new(&dove).join("AppxManifest.xml")).ok()?;
    identificatore(m.split_once("ToastActivatorCLSID=\"")?.1.split('"').next()?)
}

fn attivatore(app: &str) -> Option<GUID> {
    let da_registro = testo_registro(&format!("Software\\Classes\\AppUserModelId\\{app}"), "CustomActivator")
        .and_then(|s| identificatore(&s));
    da_registro.or_else(|| dal_pacchetto(app)).or_else(|| unsafe { voce(app)?.GetCLSID(&ATTIVATORE).ok() }).filter(|g| *g != GUID::zeroed())
}

/// Un indirizzo che si può aprire da una notifica: niente file che eseguono codice.
pub fn indirizzo_buono(s: &str) -> bool {
    let Some((schema, resto)) = s.split_once(':') else { return false };
    let forma = schema.len() >= 2 && schema.starts_with(|c: char| c.is_ascii_alphabetic())
        && schema.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    forma && !resto.is_empty() && !["file", "shell", "javascript", "data", "vbscript"].contains(&schema.to_lowercase().as_str())
}

/// Da chiamare fuori dal thread dell'interfaccia: il programma può metterci un po' a rispondere.
pub fn apri(app: &str, argomenti: &str, protocollo: bool, apri_shell: impl Fn(&str) -> bool) -> bool {
    let _com = crate::Com::nuovo(COINIT_APARTMENTTHREADED);
    unsafe {
        // Il clic è arrivato a noi: si cede il diritto di venire davanti
        let _ = AllowSetForegroundWindow(u32::MAX);
        if protocollo {
            if indirizzo_buono(argomenti) && apri_shell(argomenti) {
                return true;
            }
        } else if let Some(g) = attivatore(app) {
            let r: windows::core::Result<IRichiamoNotifica> = CoCreateInstance(&g, None, CLSCTX_LOCAL_SERVER);
            if let Ok(r) = r {
                if r.Activate(PCWSTR(HSTRING::from(app).as_ptr()), PCWSTR(HSTRING::from(argomenti).as_ptr()), std::ptr::null(), 0).is_ok() {
                    return true;
                }
            }
        }
        // Almeno il programma: se è già aperto viene davanti
        voce(app).is_some() && apri_shell(&format!("shell:AppsFolder\\{app}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_indirizzi_che_non_eseguono_codice() {
        for s in ["https://example.com/x", "ms-settings:display", "discord://channels/1/2", "t3code://threads/a/b"] {
            assert!(indirizzo_buono(s), "{s}");
        }
        for s in ["", "dismiss", "C:\\x.exe", "file:///C:/x.exe", "shell:startup", "https:", "javascript:alert(1)"] {
            assert!(!indirizzo_buono(s), "{s}");
        }
    }

    #[test]
    fn cerca_l_attivatore_senza_cadere() {
        let _com = crate::Com::nuovo(COINIT_APARTMENTTHREADED);
        assert_eq!(attivatore("questa.app.non.esiste"), None);
        for a in ["com.squirrel.Discord.Discord", "com.t3tools.t3code", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm!Telegram.TelegramDesktop.Store"] {
            println!("{a}: voce {} attivatore {:?}", voce(a).is_some(), attivatore(a));
        }
    }
}
