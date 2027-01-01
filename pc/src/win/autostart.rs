//! Avvio insieme a Windows, solo per l'utente corrente.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegGetValueW,
    RegSetValueExW,
};
use windows::core::{PCWSTR, w};

/// Argomento con cui il programma parte senza aprire la configurazione.
pub const ARGUMENT: &str = "--background";

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE: PCWSTR = w!("DashboardPC");

pub fn is_enabled() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, VALUE, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn set(enabled: bool) -> Result<(), String> {
    let check = |result: WIN32_ERROR| result.ok().map_err(|e| e.message());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    unsafe {
        let mut key = HKEY::default();
        // Su un profilo Windows nuovo la chiave può non esistere ancora.
        check(RegCreateKeyW(HKEY_CURRENT_USER, KEY, &mut key))?;
        let result = if enabled {
            let command = format!("\"{}\" {ARGUMENT}\0", exe.display());
            let bytes: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
            RegSetValueExW(key, VALUE, None, REG_SZ, Some(&bytes))
        } else {
            match RegDeleteValueW(key, VALUE) {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                other => other,
            }
        };
        let _ = RegCloseKey(key);
        check(result)
    }
}
