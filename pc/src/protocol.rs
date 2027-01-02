//! Messaggi scambiati con il telefono: JSON su WebSocket.
//! Il corrispondente Android è in `Protocol.kt`.

use crate::wifi::WifiInfo;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 7;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        version: u32,
        device: String,
        #[serde(default)]
        token: Option<String>,
    },
    Pair {
        code: String,
    },
    Activate {
        id: i64,
    },
    Minimize {
        id: i64,
    },
    Close {
        id: i64,
    },
    /// Passa all'app preferita, avviandola se è chiusa.
    Open {
        id: String,
        /// Apre comunque una nuova finestra.
        new_window: bool,
    },
    /// Preme un pulsante del pannello dedicato al programma attivo.
    Press {
        id: String,
    },
    Media {
        action: MediaAction,
    },
    /// Volume generale, da 0 a 100.
    Volume {
        level: u8,
    },
    Mute {
        muted: bool,
    },
    BlockMicrophone {
        blocked: bool,
    },
    BlockCamera {
        blocked: bool,
    },
    /// Riduce a icona tutte le finestre, o le riporta, come Win+D.
    ShowDesktop,
    /// Chiede le schede aperte in un browser ([`WindowInfo::browser`]).
    Tabs {
        browser: String,
    },
    /// Passa a una scheda e alla sua finestra.
    SelectTab {
        id: String,
    },
    /// Blocca il PC, come Win+L.
    Lock,
    /// Chiede la sfida per sbloccare il PC.
    UnlockRequest,
    /// Password cifrata per la schermata di blocco, in base64 (`unlock/src/crypto.rs`).
    Unlock {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Le versioni dei due programmi non sono compatibili.
    Incompatible { version: u32 },
    PairRequired,
    /// Via Wi-Fi non ci si abbina: serve prima il cavo.
    Unpaired,
    PairFailed { message: String },
    Paired { token: String },
    Ready { pc_name: String },
    Icon { id: String, png: String },
    Favorites { items: Vec<FavoriteInfo> },
    Windows { items: Vec<WindowInfo> },
    Panel { panel: Option<PanelInfo> },
    /// Risposta a [`ClientMessage::Tabs`].
    Tabs { browser: String, windows: Vec<BrowserWindow>, problem: Option<String> },
    /// Come collegarsi senza cavo; `None` se il Wi-Fi è disattivato.
    Wifi { info: Option<WifiInfo> },
    /// Brano in riproduzione, se c'è un lettore aperto.
    Media { track: Option<MediaInfo> },
    /// Copertina del brano, in base64.
    Cover { image: Option<String> },
    /// `None` se il PC non ha un dispositivo audio.
    Volume { volume: Option<VolumeInfo> },
    /// Microfono e videocamera, se qualche app li sta usando.
    Capture { capture: Capture },
    /// Impegni dei prossimi giorni. Il telefono non è in rete, quindi prende da qui
    /// anche l'ora esatta (millisecondi dal 1970) e il fuso.
    Calendar { now: i64, zone: String, calendar: CalendarInfo },
    /// Il colore principale di Windows, come `#D98C5A`.
    Theme { accent: Option<String> },
    /// Sfondo del desktop, già sfumato: PNG in base64.
    Wallpaper { image: Option<String> },
    /// Chiave con cui cifrare la password, in base64; `None` se lo sblocco è disattivato.
    UnlockKey { key: Option<String> },
    /// `None` se la schermata di blocco non è ancora pronta.
    UnlockChallenge { challenge: Option<String> },
    UnlockFailed { wrong_password: bool, message: String },
    Status { locked: bool, away: bool },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct WindowInfo {
    pub id: i64,
    pub title: String,
    pub app: String,
    /// Identificativo dell'immagine inviata con [`ServerMessage::Icon`].
    pub icon: Option<String>,
    pub active: bool,
    pub minimized: bool,
    /// Il browser di cui si possono elencare le schede.
    #[serde(default)]
    pub browser: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct BrowserWindow {
    pub id: i64,
    pub tabs: Vec<BrowserTab>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    /// Quella visibile nella sua finestra.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct FavoriteInfo {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// Ha almeno una finestra aperta.
    pub open: bool,
    pub active: bool,
    /// Come [`WindowInfo::browser`], se è aperto.
    #[serde(default)]
    pub browser: Option<String>,
}

/// Pulsanti per il programma in primo piano.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PanelInfo {
    pub title: String,
    /// Messaggio da mostrare se i pulsanti non sono disponibili.
    pub hint: Option<String>,
    pub buttons: Vec<PanelButton>,
    /// Viste del modello, sempre allo stesso posto.
    #[serde(default)]
    pub views: Vec<PanelButton>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PanelButton {
    pub id: String,
    pub label: String,
    /// Tracciato SVG in un riquadro 24×24.
    pub icon: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    Previous,
    Toggle,
    Next,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct VolumeInfo {
    pub level: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Capture {
    pub microphone: Option<CaptureState>,
    pub camera: Option<CaptureState>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct CaptureState {
    /// Un'app lo sta usando in questo momento.
    pub in_use: bool,
    pub blocked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct CalendarInfo {
    /// Falso se sul PC non è stato aggiunto alcun calendario.
    pub configured: bool,
    pub events: Vec<CalendarEvent>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct CalendarEvent {
    pub title: String,
    pub location: String,
    /// Millisecondi dal 1970.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}
