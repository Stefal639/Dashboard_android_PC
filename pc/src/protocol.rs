//! Messaggi scambiati con il telefono: JSON su WebSocket.
//! Il corrispondente Android è in `Protocol.kt`.

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 2;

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
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Le versioni dei due programmi non sono compatibili.
    Incompatible { version: u32 },
    PairRequired,
    PairFailed { message: String },
    Paired { token: String },
    Ready { pc_name: String },
    Icon { id: String, png: String },
    Favorites { items: Vec<FavoriteInfo> },
    Windows { items: Vec<WindowInfo> },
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
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct FavoriteInfo {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// Ha almeno una finestra aperta.
    pub open: bool,
    pub active: bool,
}
