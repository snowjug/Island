//! Lingua dell'interfaccia. I testi nel codice sono in italiano e fanno da chiave; qui c'è l'inglese.
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Lingua {
    /// Quella di Windows; inglese se non è l'italiano
    #[default]
    Auto,
    English,
    Italiano,
}

static ITALIANO: AtomicBool = AtomicBool::new(false);

pub fn imposta(l: Lingua) {
    let it = match l {
        Lingua::Auto => (unsafe { GetUserDefaultUILanguage() } & 0x3FF) == 0x10,
        Lingua::English => false,
        Lingua::Italiano => true,
    };
    #[cfg(test)]
    MIA.set(it);
    ITALIANO.store(it, Ordering::Relaxed);
}

// Le prove girano insieme: ognuna ha la sua lingua, qualunque sia quella del PC.
#[cfg(test)]
thread_local!(static MIA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

pub fn italiano() -> bool {
    #[cfg(test)]
    return MIA.get();
    #[cfg(not(test))]
    ITALIANO.load(Ordering::Relaxed)
}

/// Un testo fisso nella lingua scelta.
pub fn tr(it: &'static str) -> &'static str {
    if italiano() { it } else { inglese(it).unwrap_or(it) }
}

/// Un testo con dei `{}` da riempire in ordine.
pub fn tf(it: &'static str, valori: &[&dyn Display]) -> String {
    let mut s = String::new();
    let mut v = valori.iter();
    for (i, p) in tr(it).split("{}").enumerate() {
        if i > 0 {
            s.push_str(&v.next().map(|x| x.to_string()).unwrap_or_default());
        }
        s.push_str(p);
    }
    s
}

static FAHRENHEIT: AtomicBool = AtomicBool::new(false);

pub fn usa_fahrenheit(si: bool) {
    FAHRENHEIT.store(si, Ordering::Relaxed);
}

/// Da Celsius all'unità scelta.
pub fn gradi(c: i32) -> i32 {
    if FAHRENHEIT.load(Ordering::Relaxed) { (c as f32 * 1.8 + 32.0).round() as i32 } else { c }
}

/// Virgola in italiano, punto in inglese.
pub fn decimale(s: String) -> String {
    if italiano() { s.replace('.', ",") } else { s }
}

fn inglese(it: &str) -> Option<&'static str> {
    TESTI.iter().find(|(a, _)| *a == it).map(|(_, b)| *b)
}

const TESTI: &[(&str, &str)] = &[
    // Pillola, bolla e avvisi
    ("In riproduzione", "Now playing"),
    ("ha finito", "finished"),
    ("errore", "error"),
    ("Altre {} cose in corso", "{} more in progress"),
    ("Agenti che hanno finito", "Agents that finished"),
    ("Con un pallino, finché non apri la chat", "With a dot, until you open the chat"),
    ("aspetta te", "needs you"),
    ("{} aspetta te", "{} needs you"),
    ("Altri {} aspettano te", "{} more need you"),
    ("{} file sul ripiano", "{} files on the shelf"),
    ("{} nuove da {}", "{} new from {}"),
    ("{} notifiche da leggere", "{} unread notifications"),
    ("Timer terminato", "Timer finished"),
    ("Salvato in Immagini · clic per vederlo", "Saved to Pictures · click to view"),
    ("Negli appunti · clic per salvarlo", "On the clipboard · click to save"),
    ("Screenshot fatto", "Screenshot taken"),
    ("Microfono silenziato", "Microphone muted"),
    ("Microfono attivo", "Microphone on"),
    ("Uscita: {}", "Output: {}"),
    ("Unità USB", "USB drive"),
    ("Controller Xbox", "Xbox Controller"),
    ("Bloc Maiusc attivo", "Caps Lock on"),
    ("Bloc Maiusc disattivo", "Caps Lock off"),
    ("Uscita audio", "Audio output"),
    ("Microfono spento", "Microphone off"),
    ("Microfono acceso", "Microphone on"),
    ("Collegata come {}:", "Connected as {}:"),
    ("Scollegata", "Disconnected"),
    ("Scaricato · {}", "Downloaded · {}"),
    ("Collegato", "Connected"),
    ("Scollegato", "Disconnected"),
    ("Sta usando il microfono", "Is using the microphone"),
    ("Sta usando la webcam", "Is using the camera"),
    ("Partita", "Game"),
    ("{} a {}", "{} at {}"),
    ("Oltre la soglia di {}", "Above your limit of {}"),
    ("Ciao di nuovo", "Welcome back"),
    ("Al lavoro", "Working"),
    ("Conversazione", "Chat"),
    ("Ha finito · {}", "Finished · {}"),
    ("Si è fermato per un errore", "Stopped with an error"),
    ("Aspetta una tua risposta", "Waiting for your reply"),
    ("L'agente", "The agent"),
    ("vuole eseguire", "wants to run"),
    ("vuole modificare un file", "wants to change a file"),
    ("chiede un permesso", "asks for permission"),
    ("ti fa una domanda", "has a question"),
    ("(file vuoto)", "(empty file)"),
    ("(in tutto il file)", "(everywhere in the file)"),
    ("(fuori dalla sandbox)", "(outside the sandbox)"),
    ("e altre {}", "and {} more"),
    ("Il piano è pronto da leggere", "The plan is ready to read"),
    ("Consenti", "Allow"),
    ("Nega", "Deny"),
    ("Leggi tutto nella chat", "Read it all in the chat"),
    ("Mostra cosa chiedono", "Show what they ask"),
    ("Il comando, il file o la domanda, sotto a chi aspetta", "The command, file or question, right under who's waiting"),
    ("Rispondi dal notch", "Answer from the notch"),
    ("Consenti, nega o scegli: per Claude Code, anche dentro T3 Code", "Allow, deny or pick: for Claude Code, inside T3 Code too"),
    ("Rispondi anche a Codex", "Answer Codex too"),
    ("Se guardi altro hai 25 secondi per farlo da qui. Riapprovalo con /hooks", "You get 25 seconds when you're elsewhere. Re-approve it with /hooks"),
    ("Rispondi anche a Copilot", "Answer Copilot too"),
    ("Se guardi altro hai un minuto per farlo da qui. Vale per le sessioni nuove", "You get a minute when you're elsewhere. Works from the next session on"),
    ("crea {}", "creates {}"),
    ("elimina {}", "deletes {}"),
    ("Prima collega un agente qui sotto", "Connect an agent below first"),
    ("Consenti o nega senza tornare al terminale", "Allow or deny without going back to the terminal"),
    ("{} non si può aprire da qui", "{} can't be opened from here"),
    ("Cattura schermo", "Screen capture"),
    ("Gestione Attività", "Task Manager"),
    ("Notch fissato", "Kept open"),
    ("Chiusura automatica attiva", "Closes by itself"),
    ("Timer in pausa", "Timer paused"),
    ("Timer avviato", "Timer started"),
    ("Timer azzerato", "Timer reset"),
    ("+1 min aggiunto", "+1 min added"),
    ("Timer completato!", "Timer finished!"),
    // Nomi delle app
    ("Posta", "Mail"),
    ("Terminale", "Terminal"),
    ("Sicurezza di Windows", "Windows Security"),
    ("Sistema", "System"),
    ("Grafica di Windows", "Windows graphics"),
    ("Esplora risorse", "File Explorer"),
    // Meteo
    ("Sereno", "Clear"),
    ("Quasi sereno", "Mostly clear"),
    ("Poco nuvoloso", "Partly cloudy"),
    ("Nuvoloso", "Cloudy"),
    ("Nebbia", "Fog"),
    ("Pioviggine", "Drizzle"),
    ("Pioviggine gelata", "Freezing drizzle"),
    ("Pioggia", "Rain"),
    ("Pioggia gelata", "Freezing rain"),
    ("Neve", "Snow"),
    ("Rovesci", "Showers"),
    ("Rovesci di neve", "Snow showers"),
    ("Temporale", "Thunderstorm"),
    ("Variabile", "Mixed"),
    ("Città del meteo", "Weather city"),
    ("Di quale città vuoi vedere il meteo?", "Which city do you want the weather for?"),
    ("Salva", "Save"),
    ("Annulla", "Cancel"),
    ("Cerco...", "Searching..."),
    ("Non riesco a collegarmi, riprova", "Can't connect, try again"),
    ("Risposta non valida, riprova", "Invalid reply, try again"),
    ("Città non trovata: prova il nome completo", "City not found: try the full name"),
    ("Non riesco a salvare la scelta", "Can't save your choice"),
    ("Scegli\nla città", "Choose\na city"),
    ("Meteo\nassente", "No\nweather"),
    // Pannello
    ("Centro", "Controls"),
    ("Media", "Media"),
    ("Timer", "Timer"),
    ("Ripiano", "Shelf"),
    ("Appunti", "Clipboard"),
    ("Non c'è", "None"),
    ("Spento", "Off"),
    ("Acceso", "On"),
    ("Microfono", "Mic"),
    ("Notturna", "Night light"),
    ("Accesa", "On"),
    ("Spenta", "Off"),
    ("Apri", "Open"),
    ("Silenzio", "Quiet"),
    ("Niente avvisi", "No alerts"),
    ("Avvisi attivi", "Alerts on"),
    ("Sveglio", "Stay awake"),
    ("Sempre", "Always"),
    ("Cattura", "Snip"),
    ("Schermo", "Screen"),
    ("Programmi", "Programs"),
    ("Consumi", "Usage"),
    ("Uscita", "Output"),
    ("App", "Apps"),
    ("Nessuna app sta suonando", "No app is playing"),
    ("Niente in riproduzione", "Nothing playing"),
    ("Avvia un brano e apparirà qui", "Play something and it shows up here"),
    ("Un attimo…", "One moment…"),
    ("sono io", "that's me"),
    ("Chiudi", "Close"),
    ("Chiudo…", "Closing…"),
    ("Forza", "Force"),
    ("in corso", "running"),
    ("in pausa", "paused"),
    ("pronto", "ready"),
    ("Ancora niente", "Nothing yet"),
    ("Quello che copi compare qui. Resta solo in memoria, mai su disco", "What you copy shows up here. Kept in memory only, never on disk"),
    ("Appunti spenti", "Clipboard is off"),
    ("Si accendono dalle impostazioni", "Turn it on in Settings"),
    ("un clic per ricopiare", "click to copy again"),
    ("adesso", "now"),
    ("ieri", "yesterday"),
    ("{} fa", "{} ago"),
    ("Copiato", "Copied"),
    ("1 elemento", "1 item"),
    ("{} elementi", "{} items"),
    ("Trascina tutti", "Drag all"),
    ("Lascia qui", "Drop here"),
    ("Trascina qui i file", "Drag files here"),
    ("Restano a portata finché non li riprendi", "They stay handy until you take them back"),
    ("Notifiche", "Notifications"),
    ("Tutto tranquillo", "All quiet"),
    ("Gli avvisi sono in silenzio", "Alerts are silenced"),
    ("Qui trovi le notifiche, divise per app", "Your notifications, grouped by app"),
    ("Cancella", "Clear"),
    ("Riduci", "Less"),
    // Agenti IA
    ("Agenti IA", "AI agents"),
    ("Sessione", "Session"),
    ("Settimana", "Week"),
    ("Mese", "Month"),
    ("{} ore", "{} hours"),
    ("{} giorni", "{} days"),
    ("{} g {} h", "{} d {} h"),
    ("non usata", "unused"),
    ("{} al {}", "{} at {}"),
    ("si azzera tra {}", "resets in {}"),
    ("Le quote compaiono quando usi un agente in T3 Code", "Limits show up once you use an agent in T3 Code"),
    ("Quanto resta di sessione e settimana", "How much of your session and week is left"),
    ("Quota quasi finita", "Limit almost reached"),
    ("Quando un agente IA arriva al 90%", "When an AI agent reaches 90%"),
    // Impostazioni rapide
    ("Nascosto a schermo intero", "Hide in full screen"),
    ("Chiamalo con i tasti", "Call it with a shortcut"),
    ("Lo apre anche sopra ai giochi", "Opens it over games too"),
    ("Chiamalo col mouse", "Call it with the mouse"),
    ("Nei video: spingi il puntatore in alto al centro", "In videos: push the pointer to the top center"),
    ("Avvio con Windows", "Start with Windows"),
    ("Attività dal vivo", "Live activities"),
    ("Riepilogo partite", "Game recap"),
    ("Si capisce dal titolo del terminale: non tocca le sue impostazioni", "Read from the terminal's title, its settings stay untouched"),
    ("Risparmio", "Power saver"),
    // Menu
    ("Island: tasto destro per le opzioni", "Island: right-click for options"),
    ("Mostra Island", "Show Island"),
    ("Nascondi Island", "Hide Island"),
    ("Tieni aperto", "Keep open"),
    ("Impostazioni...", "Settings..."),
    ("Riavvia", "Restart"),
    ("Esci", "Quit"),
    // Finestra delle impostazioni
    ("Impostazioni", "Settings"),
    ("Generale", "General"),
    ("Aspetto", "Appearance"),
    ("Avvisi", "Alerts"),
    ("Giochi", "Games"),
    ("Prestazioni", "Performance"),
    ("Informazioni", "About"),
    ("Lingua", "Language"),
    ("Automatica segue la lingua di Windows", "Automatic follows your Windows language"),
    ("Automatica", "Automatic"),
    ("Automatico", "Automatic"),
    ("Parte da solo quando accendi il PC", "Opens by itself when you turn on the PC"),
    ("Come si apre", "How it opens"),
    ("Passandoci sopra o solo quando fai clic", "When you hover over it, or only when you click"),
    ("Passaggio", "Hover"),
    ("Clic", "Click"),
    ("Scorciatoia", "Shortcut"),
    ("Copia testo dallo schermo", "Copy text from the screen"),
    ("Accanto a Cattura. Lo legge Windows, sul tuo PC", "Next to Capture. Windows reads it, on your PC"),
    ("Scorciatoia per il testo", "Text shortcut"),
    ("Scorciatoia per le notifiche", "Notifications shortcut"),
    ("Agenti", "Agents"),
    ("Scorciatoia per il microfono", "Microphone shortcut"),
    ("Lo spegne e lo riaccende, anche in gioco", "Mutes and unmutes it, in games too"),
    ("Scorciatoia per gli agenti", "Agents shortcut"),
    ("Va da chi ti aspetta, poi al prossimo", "Goes to the one that needs you, then the next"),
    ("Nessun agente ti aspetta", "No agent is waiting for you"),
    ("Nessun microfono", "No microphone"),
    ("Finché scaricano, nella cartella Download", "While they grow in your Downloads folder"),
    ("Download in corso", "Downloading"),
    ("{} download in corso", "{} downloads in progress"),
    ("{} · tempo scaduto", "{} · time's up"),
    ("Scrivi: 20 pizza, oppure 18:30 riunione", "Type: 20 pizza, or 18:30 call"),
    ("suona alle {}", "ends at {}"),
    ("Prima i minuti o l'ora", "Minutes or a time first"),
    ("Le apre ovunque sei, senza mouse", "Opens them from any program, no mouse needed"),
    ("Copia il testo da una zona dello schermo", "Copies the text from an area of the screen"),
    ("Riquadra il testo da copiare · Esc per annullare", "Draw a box around the text to copy · Esc to cancel"),
    ("Testo copiato", "Text copied"),
    ("Nessun testo trovato", "No text found"),
    ("Prova con un riquadro più largo", "Try a wider box"),
    ("Windows non sa leggere il testo", "Windows can't read text yet"),
    ("Manca la lingua: clic per aggiungerla", "A language is missing: click to add it"),
    ("Quante cose mostrare", "How much to show"),
    ("Essenziale", "Essential"),
    ("Completo", "Everything"),
    ("Su misura", "Custom"),
    ("Musica, meteo, notifiche e poco altro", "Music, weather, notifications and little else"),
    ("Tutte le schede e tutti gli avvisi", "Every tab and every alert"),
    ("Come le hai scelte tu, voce per voce", "The way you picked them, one by one"),
    ("Cerca", "Search"),
    ("Risultati", "Results"),
    ("Nessuna impostazione trovata", "No settings found"),
    ("Nella pillola, accanto all'ora", "In the pill, next to the time"),
    ("Apre e chiude il pannello ovunque sei", "Opens and closes the panel from any program"),
    ("Già usata da un altro programma: scegline un'altra", "Already used by another program: pick a different one"),
    ("Nessuna", "None"),
    ("Orologio", "Clock"),
    ("Formato dell'ora", "Time format"),
    ("24 ore", "24-hour"),
    ("12 ore", "12-hour"),
    ("Temperature", "Temperature"),
    ("Unità per meteo, scheda video e processore", "Unit for weather, graphics card and processor"),
    ("Meteo", "Weather"),
    ("Nessuna città scelta", "No city chosen"),
    ("Scegli", "Choose"),
    ("Cambia", "Change"),
    ("Cambia città", "Change city"),
    ("Previsioni in arrivo…", "Forecast on its way…"),
    ("{} non ha finestre aperte", "{} has no open windows"),
    ("Forma", "Shape"),
    ("Pillola staccata o notch attaccato al bordo", "Floating pill, or a notch attached to the edge"),
    ("Pillola", "Pill"),
    ("Notch", "Notch"),
    ("Vetro", "Glass"),
    ("Scuro si legge meglio, chiaro è più trasparente", "Dark is easier to read, clear is more see-through"),
    ("Scuro", "Dark"),
    ("Chiaro", "Clear"),
    ("Dimensione", "Size"),
    ("Da chiuso, con avvisi e richieste", "When closed, with alerts and requests"),
    ("Pannello", "Panel"),
    ("Da aperto. Si apre mentre la cambi", "When open. It opens while you drag"),
    ("Monitor", "Display"),
    ("Principale", "Main"),
    ("Secondario", "Second"),
    ("Segue il mouse", "Follows the mouse"),
    ("Dove sta il notch. Il secondario è {}", "Where the notch lives. The second one is {}"),
    ("Normale", "Normal"),
    ("Visibile negli screenshot", "Visible in screenshots"),
    ("Se spento non compare in catture e dirette", "When off, it stays out of captures and streams"),
    ("Schede da mostrare", "Tabs to show"),
    ("Brano in ascolto e controlli", "What's playing, with controls"),
    ("Consumi, temperature e programmi", "Usage, temperatures and programs"),
    ("Conto alla rovescia", "Countdown"),
    ("File da tenere a portata", "Files to keep at hand"),
    ("Ultime cose copiate, solo in memoria", "Last things you copied, in memory only"),
    ("Conversazioni al lavoro o che aspettano te", "Chats that are working or waiting for you"),
    ("Banner delle notifiche", "Notification banners"),
    ("Le notifiche di Windows scendono dal notch", "Windows notifications drop down from the notch"),
    ("Durata", "Duration"),
    ("Quanto restano sullo schermo", "How long they stay on screen"),
    ("Breve", "Short"),
    ("Lunga", "Long"),
    ("Piccoli avvisi quando succede qualcosa", "Small alerts when something happens"),
    ("Brani", "Tracks"),
    ("Quando cambia la canzone", "When the song changes"),
    ("Cuffie, controller e chiavette", "Headphones, controllers and USB drives"),
    ("Quando li colleghi o li stacchi", "When you plug them in or out"),
    ("Download", "Downloads"),
    ("Quando un file è pronto", "When a file is ready"),
    ("Microfono e Bloc Maiusc", "Microphone and Caps Lock"),
    ("Quando li accendi o li spegni", "When you turn them on or off"),
    ("Privacy", "Privacy"),
    ("Quando un'app usa microfono o webcam", "When an app uses the microphone or camera"),
    ("Screenshot", "Screenshots"),
    ("Anteprima da salvare con un clic", "A preview you can save with one click"),
    ("Saluto", "Greeting"),
    ("Quando sblocchi il PC", "When you unlock the PC"),
    ("In giochi e video scende per gli avvisi importanti, o se lo chiami", "In games and videos it drops down for alerts, or when you call it"),
    ("Durata e temperature massime a fine partita", "Play time and peak temperatures when you quit"),
    ("Allarme scheda video", "Graphics card alarm"),
    ("Allarme processore", "Processor alarm"),
    ("Avvisa quando supera la soglia", "Warns you above this temperature"),
    ("Serve una scheda NVIDIA", "Needs an NVIDIA card"),
    ("Serve MSI Afterburner aperto", "Needs MSI Afterburner running"),
    ("spento", "off"),
    ("Modalità", "Mode"),
    ("Automatica: risparmia solo a batteria", "Automatic: saves only on battery"),
    ("Fluida", "Smooth"),
    ("Vetro dal vivo", "Live glass"),
    ("Mostra lo schermo che c'è dietro. Spento consuma meno", "Shows the screen behind it. Uses less power when off"),
    ("Animazioni", "Animations"),
    ("Spente: tutto cambia all'istante", "When off, everything changes instantly"),
    ("Quanto consuma adesso", "What it's using right now"),
    ("Processore", "Processor"),
    ("Memoria", "Memory"),
    ("Versione {}", "Version {}"),
    ("I tuoi dati restano qui", "Your data stays here"),
    ("Va online solo su {}. Nessun account", "It only goes online to {}. No account"),
    // Aggiornamenti
    ("È uscita la {}", "Island {} is out"),
    ("Clicca per aggiornare", "Click to update"),
    ("Aggiornato alla {}", "Updated to {}"),
    ("Clicca per vedere le novità", "Click to see what's new"),
    ("Aggiorna alla {}...", "Update to {}..."),
    ("Controllo...", "Checking..."),
    ("Guardo se è uscita una versione nuova", "Looking for a new version"),
    ("Scarico la {}", "Downloading {}"),
    ("Poi si riavvia da solo", "It restarts by itself when done"),
    ("Non riesco a controllare", "Couldn't check"),
    ("GitHub non risponde: riprova fra un po'", "GitHub isn't answering: try again later"),
    ("Riprova", "Try again"),
    ("La {} non si è scaricata", "{} didn't download"),
    ("Il file è arrivato rovinato e l'ho buttato", "The file arrived damaged, so it was thrown away"),
    ("La {} non si è installata", "{} wasn't installed"),
    ("Non posso scrivere nella cartella del programma", "The program's folder can't be written to"),
    ("Non è partita, quindi è tornata quella di prima", "It didn't start, so you're back on the previous one"),
    ("La {} non è partita", "{} didn't start"),
    ("È tornata quella di prima", "You're back on the previous one"),
    ("Scarica a mano", "Download it yourself"),
    ("Si scarica e si riavvia da solo. Impostazioni e file restano", "Downloads and restarts by itself. Settings and files stay"),
    ("Aggiorna", "Update"),
    ("Island è aggiornato", "Island is up to date"),
    ("Gli aggiornamenti arrivano dal Microsoft Store", "Updates come from the Microsoft Store"),
    ("Si installano da soli", "They install on their own"),
    ("Hai l'ultima versione", "You have the latest version"),
    ("Controlla", "Check"),
    ("Versione nuova", "New version"),
    ("Guarda se ne è uscita una", "See if there is one"),
    ("Novità", "What's new"),
    ("Cosa cambia, sulla pagina di GitHub", "What changes, on the GitHub page"),
    ("Avvisami delle versioni nuove", "Tell me about new versions"),
    ("Guarda su GitHub una volta al giorno. Installa solo se lo dici tu", "Checks GitHub once a day. Only installs when you say so"),
    ("Cartella dei dati", "Data folder"),
    ("Impostazioni e file del ripiano", "Settings and shelf files"),
    ("Crediti e licenze", "Credits and licenses"),
    ("Dati meteo di Open-Meteo.com (CC BY 4.0), e tutti gli altri", "Weather data by Open-Meteo.com (CC BY 4.0), and all the rest"),
    ("Ripristina tutto", "Reset everything"),
    ("Rimette le impostazioni di partenza", "Puts the original settings back"),
    ("Ripristina", "Reset"),
    ("Sicuro?", "Sure?"),
    // Primo piano
    ("Quello che hai scelto per la pillola, in grande. Si apre per prima", "What you picked for the pill, in large. Opens first"),
    ("Uso {}", "Load {}"),
    ("{} di {} GB", "{} of {} GB"),
    ("Watt GPU", "GPU power"),
    ("riparte tra {}", "resets in {}"),
    ("Scegli cosa mettere qui", "Choose what goes here"),
    ("Impostazioni, Primo piano", "Settings, Pill"),
    ("Seconda barra del Centro", "Second slider in Controls"),
    ("Sotto al volume: microfono o luminosità", "Below the volume: mic or screen brightness"),
    ("Luminosità", "Brightness"),
    ("Nelle bolle accanto", "In the bubbles beside it"),
    ("Notifiche da leggere", "Unread notifications"),
    ("L'icona di chi ha scritto, finché non le apri", "The sender's icon, until you open them"),
    ("Quanto manca, mentre corre", "Time left, while it runs"),
    ("Quanti file ci hai lasciato", "How many files you left there"),
    ("Risparmio: animazioni e vetro si aggiornano meno spesso", "Saver: animations and glass refresh less often"),
    ("Primo piano", "Pill"),
    ("Temperatura GPU", "GPU temperature"),
    ("Temperatura CPU", "CPU temperature"),
    ("Uso GPU", "GPU load"),
    ("Uso CPU", "CPU load"),
    ("Watt della GPU", "GPU watts"),
    ("Rete", "Network"),
    ("Data", "Date"),
    ("Agente IA", "AI agent"),
    ("Batteria", "Battery"),
    ("Mentre suona qualcosa", "While music plays"),
    ("Il brano, oppure la pillola di sempre", "The track, or your usual pill"),
    ("Brano", "Track"),
    ("Le mie voci", "My picks"),
    ("usato", "used"),
    ("rimasto", "left"),
    ("Usato", "Used"),
    ("Rimasto", "Left"),
    ("Luce quando aspetta te", "Glow when it needs you"),
    ("Il bordo resta acceso finché un agente non ha la tua risposta", "The edge stays lit until an agent has your answer"),
    ("Agenti nel terminale", "Agents in the terminal"),
    ("Avvisa il notch quando aspetta il tuo sì", "Tells the notch when it's waiting for your OK"),
    ("Collegato. Vale per le sessioni nuove", "Connected. Works from the next session on"),
    ("Ora approvalo in Codex: scrivi /hooks", "Now approve it in Codex: type /hooks"),
    ("Le sue impostazioni non si leggono: non le tocco", "Can't read its settings, so they're left alone"),
    ("Prima estrai Island dallo zip: da qui il collegamento non durerebbe", "Extract Island from the zip first, or the link won't last"),
    ("Quote degli agenti", "Agent limits"),
    ("Quanto resta, oppure quanto hai usato", "What's left, or what you've used"),
    ("Quello che ha consumato di più", "The one that has used the most"),
    ("{}: resta il {}", "{}: {} left"),
    ("Agente: {}", "Agent: {}"),
    ("Agente nella pillola", "Agent in the pill"),
    ("Tutti quelli che stai usando in T3 Code, anche insieme", "Every one you're using in T3 Code, even at once"),
    ("Cerchio fuori: sessione. Cerchio dentro: settimana", "Outer ring: session. Inner ring: week"),
    ("Testi delle canzoni", "Lyrics"),
    ("A tempo con la musica. Cerca titolo e artista su lrclib.net", "In time with the music. Looks up title and artist on lrclib.net"),
    ("Caricatore collegato o staccato, batteria quasi scarica", "Charger plugged in or out, battery running low"),
    ("Quattro al massimo: togline una per cambiarla", "Four at most: remove one to swap it"),
    ("Scegli cosa vedere accanto all'ora, nell'ordine che vuoi", "Pick what to see next to the clock, in the order you like"),
    ("In carica", "Charging"),
    ("A batteria", "On battery"),
    ("Batteria quasi scarica", "Battery running low"),
    // Benvenuto
    ("Benvenuto in Island", "Welcome to Island"),
    ("Tre cose da sapere, poi è tutto tuo.", "Three things to know, then it's all yours."),
    ("Passaci sopra", "Hover over it"),
    ("È in alto al centro: il pannello si apre da solo", "It's at the top center: the panel opens by itself"),
    ("Trascina i file", "Drag files onto it"),
    ("Restano lì finché ti servono", "They stay there until you need them"),
    ("Tasto destro", "Right-click it"),
    ("Per impostazioni, nasconderlo o uscire", "For settings, hiding it or quitting"),
    ("Inizia", "Get started"),
];

/// I test condividono la lingua: si forza qui e si tiene il lucchetto finché serve.
#[cfg(test)]
pub fn prova(l: Lingua) -> std::sync::MutexGuard<'static, ()> {
    static UNO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = UNO.lock().unwrap_or_else(|e| e.into_inner());
    imposta(l);
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ogni testo usato nel codice ha la sua traduzione, con gli stessi segnaposto.
    #[test]
    fn niente_testi_senza_traduzione() {
        let mut mancano = Vec::new();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
            if f.file_name() == "lingua.rs" {
                continue;
            }
            let s = std::fs::read_to_string(f.path()).unwrap_or_default();
            for (i, p) in s.match_indices("tr(\"").chain(s.match_indices("tf(\"")) {
                if i > 0 && s.as_bytes()[i - 1].is_ascii_alphanumeric() | (s.as_bytes()[i - 1] == b'_') {
                    continue;
                }
                let r = &s[i + p.len()..];
                let testo = r[..r.find('"').unwrap()].replace("\\n", "\n");
                if inglese(&testo).is_none() {
                    mancano.push(format!("{:?}: {testo}", f.file_name()));
                }
            }
        }
        assert!(mancano.is_empty(), "{mancano:#?}");
        for (i, (it, en)) in TESTI.iter().enumerate() {
            assert_eq!(it.matches("{}").count(), en.matches("{}").count(), "{it}");
            assert!(!TESTI[..i].iter().any(|(a, _)| a == it), "doppio: {it}");
        }
    }

    #[test]
    fn riempie_i_segnaposto() {
        let _g = prova(Lingua::English);
        assert_eq!(tf("{} nuove da {}", &[&3, &"Discord"]), "3 new from Discord");
        imposta(Lingua::Italiano);
        assert_eq!(tf("{} fa", &[&"2 min"]), "2 min fa");
        assert_eq!(gradi(52), 52);
    }
}
