//! Avvio insieme a Windows, solo per l'utente corrente.

use super::registry;

/// Argomento con cui il programma parte senza aprire la configurazione.
pub const ARGUMENT: &str = "--background";

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "DashboardPC";

pub fn is_enabled() -> bool {
    registry::string(KEY, VALUE).is_some()
}

pub fn set(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let result = if enabled {
        registry::set_string(KEY, VALUE, &format!("\"{}\" {ARGUMENT}", exe.display()))
    } else {
        registry::delete(KEY, VALUE)
    };
    result.map_err(|e| e.message())
}
