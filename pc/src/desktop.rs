//! Interfaccia tra il server e il sistema operativo.

use crate::protocol::{BrowserTab, Capture, FavoriteInfo, MediaInfo, PanelInfo, VolumeInfo, WindowInfo};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Activate,
    Minimize,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaCommand {
    Previous,
    Toggle,
    Next,
    Volume(u8),
    Mute(bool),
    BlockMicrophone(bool),
    BlockCamera(bool),
}

/// Perché il PC non si è sbloccato.
#[derive(Debug, Clone, PartialEq)]
pub enum UnlockError {
    WrongPassword,
    Other(String),
}

/// Stato del PC in un dato momento.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub favorites: Vec<FavoriteInfo>,
    pub windows: Vec<WindowInfo>,
    pub panel: Option<PanelInfo>,
    pub track: Option<MediaInfo>,
    /// Copertina del brano in base64.
    pub cover: Option<Arc<str>>,
    pub volume: Option<VolumeInfo>,
    pub capture: Capture,
    /// Colore principale di Windows, come `#D98C5A`.
    pub accent: Option<String>,
    /// Sfondo del desktop già sfumato, in base64.
    pub wallpaper: Option<Arc<str>>,
    /// Chiave pubblica per lo sblocco con l'impronta, in base64; `None` se disattivato.
    pub unlock_key: Option<String>,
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
    /// Passa all'app preferita se è aperta, altrimenti (o se `new_window`) la avvia.
    fn open(&self, favorite: &str, new_window: bool) -> Result<(), String>;
    /// Preme un pulsante del pannello.
    fn press(&self, button: &str) -> Result<(), String>;
    /// Le schede di una finestra di un browser.
    fn tabs(&self, window: i64) -> Result<Vec<BrowserTab>, String>;
    /// La finestra a cui appartiene una scheda.
    fn tab_window(&self, tab: &str) -> Option<i64>;
    fn select_tab(&self, tab: &str) -> Result<(), String>;
    fn media(&self, command: MediaCommand) -> Result<(), String>;
    /// Riduce a icona tutte le finestre, o le riporta.
    fn show_desktop(&self) -> Result<(), String>;
    /// Sfida per il prossimo sblocco, in base64; `None` se la schermata di blocco non è pronta.
    fn unlock_challenge(&self) -> Option<String>;
    /// Consegna alla schermata di blocco il messaggio cifrato del telefono.
    fn unlock(&self, message: &str) -> Result<(), UnlockError>;
    /// Blocca il PC.
    fn lock(&self) -> Result<(), String>;
}

/// Una finestra vista da [`windows_of`].
pub struct Candidate<'a> {
    pub window: isize,
    pub aumid: Option<&'a str>,
    pub exe: Option<&'a str>,
    /// L'AUMID corrisponde a una voce del menu Start.
    pub in_start_menu: bool,
}

/// Le finestre che appartengono a un'app del menu Start, nell'ordine ricevuto.
///
/// L'AppUserModelID è il criterio esatto. Molti programmi classici non lo
/// dichiarano e si riconoscono dall'eseguibile, purché la finestra non sia di
/// un'altra app che lo condivide (per esempio le web app di Chrome).
pub fn windows_of(id: &str, exe: Option<&str>, windows: &[Candidate]) -> Vec<isize> {
    let same = |a: Option<&str>, b: &str| a.is_some_and(|a| a.to_lowercase() == b.to_lowercase());
    let exact: Vec<_> = windows.iter().filter(|w| same(w.aumid, id)).map(|w| w.window).collect();
    if !exact.is_empty() {
        return exact;
    }
    let Some(exe) = exe else { return Vec::new() };
    windows.iter().filter(|w| !w.in_start_menu && same(w.exe, exe)).map(|w| w.window).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = r"C:\Chrome\chrome.exe";

    fn window(window: isize, aumid: Option<&'static str>, in_start_menu: bool) -> Candidate<'static> {
        Candidate { window, aumid, exe: Some(CHROME), in_start_menu }
    }

    #[test]
    fn prefers_app_id_over_executable() {
        let list = [window(1, Some("Altro"), false), window(2, Some("chrome"), true)];
        assert_eq!(windows_of("Chrome", Some(CHROME), &list), [2]);
    }

    #[test]
    fn falls_back_to_executable_but_skips_other_apps() {
        let list = [window(1, Some("WebApp"), true), window(2, Some("Ignoto"), false), window(3, None, false)];
        assert_eq!(windows_of("Chrome", Some(&CHROME.to_uppercase()), &list), [2, 3]);
        assert!(windows_of("Chrome", None, &list).is_empty());
    }
}
