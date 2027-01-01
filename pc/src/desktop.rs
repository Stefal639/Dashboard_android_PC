//! Interfaccia tra il server e il sistema operativo.

use crate::protocol::WindowInfo;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Activate,
    Minimize,
    Close,
}

/// Stato del PC in un dato momento.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub windows: Vec<WindowInfo>,
    pub locked: bool,
    /// Nessuno sta usando il PC: il telefono può oscurare lo schermo.
    pub away: bool,
}

/// Icone già estratte: identificativo → PNG in base64.
#[derive(Default)]
pub struct IconStore(Mutex<HashMap<String, Arc<str>>>);

impl IconStore {
    pub fn insert(&self, png: &[u8]) -> String {
        use base64::Engine;
        use sha2::{Digest, Sha256};
        let id: String = Sha256::digest(png)[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.0
            .lock()
            .unwrap()
            .entry(id.clone())
            .or_insert_with(|| base64::engine::general_purpose::STANDARD.encode(png).into());
        id
    }

    pub fn get(&self, id: &str) -> Option<Arc<str>> {
        self.0.lock().unwrap().get(id).cloned()
    }
}

pub trait Desktop: Send + Sync + 'static {
    fn snapshot(&self) -> watch::Receiver<Arc<Snapshot>>;
    fn icons(&self) -> &IconStore;
    /// Può bloccare per qualche millisecondo. L'errore è mostrato all'utente.
    fn perform(&self, action: Action, window: i64) -> Result<(), String>;
}
