//! Dati salvati sul PC: telefoni abbinati, preferite, pulsanti e opzioni.

use crate::panel::{ButtonAction, Profile, inventor_profile};
use crate::wifi::Identity;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::watch;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Data {
    #[serde(default)]
    devices: Vec<Device>,
    #[serde(default)]
    favorites: Vec<Favorite>,
    /// Assente finché l'utente non modifica i pulsanti predefiniti.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profiles: Option<Vec<Profile>>,
    #[serde(default)]
    wifi: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identity: Option<Identity>,
    /// Chiavi del registro con cui abbiamo bloccato la videocamera.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocked_camera_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calendars: Vec<CalendarSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarSource {
    pub name: String,
    /// Chi la conosce può leggere il calendario: non va mai mostrata né annotata.
    pub url: String,
}

/// App scelta dall'utente per la dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    /// Identificativo nella cartella Applicazioni di Windows (AppUserModelID).
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Device {
    name: String,
    /// Del token si conserva solo l'impronta.
    token_hash: String,
}

pub struct Settings {
    path: PathBuf,
    data: Mutex<Data>,
    wifi: watch::Sender<bool>,
}

impl Settings {
    /// Se il file è illeggibile restituisce un errore invece di azzerarlo.
    pub fn load(path: PathBuf) -> Result<Self> {
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("il file {} è danneggiato", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e).with_context(|| format!("lettura di {}", path.display())),
        };
        Ok(Self { path, wifi: watch::Sender::new(data.wifi), data: Mutex::new(data) })
    }

    pub fn is_paired(&self, token: &str) -> bool {
        let hash = hash(token);
        self.data.lock().unwrap().devices.iter().any(|d| d.token_hash == hash)
    }

    /// Registra il telefono e restituisce il token da consegnargli.
    pub fn add_device(&self, name: &str) -> Result<String> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("numeri casuali: {e}"))?;
        let token = hex(&bytes);
        let device = Device { name: name.chars().take(80).collect(), token_hash: hash(&token) };
        self.update(|data| data.devices.push(device))?;
        Ok(token)
    }

    pub fn forget_devices(&self) -> Result<()> {
        self.update(|data| data.devices.clear())
    }

    pub fn favorites(&self) -> Vec<Favorite> {
        self.data.lock().unwrap().favorites.clone()
    }

    pub fn set_favorites(&self, mut favorites: Vec<Favorite>) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        favorites.retain(|f| seen.insert(f.id.clone()));
        self.update(|data| data.favorites = favorites)
    }

    pub fn profiles(&self) -> Vec<Profile> {
        self.data.lock().unwrap().profiles.clone().unwrap_or_else(|| vec![inventor_profile()])
    }

    pub fn set_profiles(&self, profiles: Vec<Profile>) -> Result<()> {
        for button in profiles.iter().flat_map(|p| &p.contexts).flat_map(|c| &c.buttons) {
            if let ButtonAction::Keys { keys } = &button.action {
                crate::keys::parse(keys).map_err(anyhow::Error::msg)?;
            }
        }
        self.update(|data| data.profiles = Some(profiles))
    }

    /// Se il collegamento Wi-Fi è attivo, con notifica dei cambiamenti.
    pub fn wifi(&self) -> watch::Receiver<bool> {
        self.wifi.subscribe()
    }

    pub fn set_wifi(&self, enabled: bool) -> Result<()> {
        self.update(|data| data.wifi = enabled)?;
        self.wifi.send_replace(enabled);
        Ok(())
    }

    /// Il certificato di questo PC, creato la prima volta che serve.
    pub fn identity(&self, create: impl FnOnce() -> Result<Identity>) -> Result<Identity> {
        if let Some(identity) = self.data.lock().unwrap().identity.clone() {
            return Ok(identity);
        }
        let identity = create()?;
        self.update(|data| data.identity = Some(identity.clone()))?;
        Ok(identity)
    }

    pub fn blocked_camera_keys(&self) -> Vec<String> {
        self.data.lock().unwrap().blocked_camera_keys.clone()
    }

    pub fn set_blocked_camera_keys(&self, keys: Vec<String>) -> Result<()> {
        self.update(|data| data.blocked_camera_keys = keys)
    }

    pub fn calendars(&self) -> Vec<CalendarSource> {
        self.data.lock().unwrap().calendars.clone()
    }

    pub fn set_calendars(&self, calendars: Vec<CalendarSource>) -> Result<()> {
        self.update(|data| data.calendars = calendars)
    }

    /// La cartella dei dati del programma.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    /// Applica una modifica solo se si riesce anche a salvarla.
    fn update(&self, change: impl FnOnce(&mut Data)) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let mut new = data.clone();
        change(&mut new);
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&new)?)?;
        std::fs::rename(&tmp, &self.path).context("salvataggio delle impostazioni")?;
        *data = new;
        Ok(())
    }
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
