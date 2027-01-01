//! Dati salvati sul PC: telefoni abbinati e app preferite.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Data {
    #[serde(default)]
    devices: Vec<Device>,
    #[serde(default)]
    favorites: Vec<Favorite>,
}

/// App scelta dall'utente per la dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Favorite {
    /// Identificativo nella cartella Applicazioni di Windows (AppUserModelID).
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Device {
    name: String,
    /// Del token si conserva solo l'impronta.
    token_hash: String,
}

pub struct Settings {
    path: PathBuf,
    data: Mutex<Data>,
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
        Ok(Self { path, data: Mutex::new(data) })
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
        let mut data = self.data.lock().unwrap();
        data.devices.push(Device { name: name.chars().take(80).collect(), token_hash: hash(&token) });
        if let Err(e) = self.save(&data) {
            data.devices.pop();
            return Err(e);
        }
        Ok(token)
    }

    pub fn forget_devices(&self) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        data.devices.clear();
        self.save(&data)
    }

    pub fn favorites(&self) -> Vec<Favorite> {
        self.data.lock().unwrap().favorites.clone()
    }

    pub fn set_favorites(&self, mut favorites: Vec<Favorite>) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        favorites.retain(|f| seen.insert(f.id.clone()));
        let mut data = self.data.lock().unwrap();
        let old = std::mem::replace(&mut data.favorites, favorites);
        if let Err(e) = self.save(&data) {
            data.favorites = old;
            return Err(e);
        }
        Ok(())
    }

    fn save(&self, data: &Data) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(data)?)?;
        std::fs::rename(&tmp, &self.path).context("salvataggio delle impostazioni")
    }
}

fn hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
