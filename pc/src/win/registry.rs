//! Accesso essenziale al registro di sistema, solo sotto HKEY_CURRENT_USER.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_QWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyW,
    RegDeleteKeyValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, PWSTR, Result};

pub fn string(path: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut size = size_of_val(&buffer) as u32;
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let data = Some(buffer.as_mut_ptr().cast());
    let result =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &path, &name, RRF_RT_REG_SZ, None::<*mut REG_VALUE_TYPE>, data, Some(&mut size)) };
    (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
}

pub fn qword(path: &str, name: &str) -> Option<u64> {
    let mut value = 0u64;
    let mut size = size_of::<u64>() as u32;
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let data = Some((&raw mut value).cast());
    let result =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &path, &name, RRF_RT_REG_QWORD, None::<*mut REG_VALUE_TYPE>, data, Some(&mut size)) };
    (result == ERROR_SUCCESS).then_some(value)
}

/// Crea anche la chiave: su un profilo Windows nuovo può non esistere ancora.
pub fn set_string(path: &str, name: &str, value: &str) -> Result<()> {
    let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(path), &mut key).ok()?;
        let result = RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(&bytes));
        let _ = RegCloseKey(key);
        result.ok()
    }
}

pub fn delete(path: &str, name: &str) -> Result<()> {
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name)) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        other => other.ok(),
    }
}

pub fn subkeys(path: &str) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return names;
        }
        loop {
            let mut buffer = [0u16; 256]; // Limite di Windows per il nome di una chiave.
            let mut length = buffer.len() as u32;
            let name = Some(PWSTR(buffer.as_mut_ptr()));
            if RegEnumKeyExW(key, names.len() as u32, name, &mut length, None, None, None, None).is_err() {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        let _ = RegCloseKey(key);
    }
    names
}
