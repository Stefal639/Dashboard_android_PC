//! Le app del menu Start: elenco, frequenza d'uso e avvio.

use super::identity::{parse, take_string};
use super::{com_thread, icon};
use serde::Serialize;
use std::collections::HashMap;
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_SUCCESS};
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SEE_MASK_IDLIST, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SHGetIDListFromObject, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Interface, PWSTR, w};

#[derive(Debug, Clone, Serialize)]
pub struct StartApp {
    pub id: String,
    pub name: String,
    /// Quante volte Windows ha registrato l'avvio dell'app.
    pub uses: u32,
}

pub fn item(id: &str) -> Option<IShellItem> {
    parse(&format!(r"shell:AppsFolder\{id}"))
}

/// Tutte le app, dalle più usate alle meno usate.
pub fn list() -> Vec<StartApp> {
    com_thread(|| {
        let uses = usage_counts();
        let mut apps: Vec<StartApp> = enumerate()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name)| StartApp { uses: uses.get(&id.to_lowercase()).copied().unwrap_or(0), id, name })
            .collect();
        apps.sort_by_cached_key(|a| (std::cmp::Reverse(a.uses), a.name.to_lowercase()));
        apps
    })
}

pub fn icon_png(id: String) -> Option<Vec<u8>> {
    com_thread(move || icon::from_shell_item(&item(&id)?))
}

/// L'eseguibile a cui punta il collegamento. `None` se il collegamento passa
/// argomenti: in quel caso il programma è condiviso (cmd.exe, mmc.exe…) e
/// non basta a riconoscere l'app.
pub fn target_exe(item: &IShellItem) -> Option<String> {
    unsafe {
        let item: IShellItem2 = item.cast().ok()?;
        let arguments = item.GetString(&PKEY_Link_Arguments).ok().and_then(|s| take_string(s));
        if arguments.is_some_and(|a| !a.trim().is_empty()) {
            return None;
        }
        let target = take_string(item.GetString(&PKEY_Link_TargetParsingPath).ok()?)?;
        target.to_lowercase().ends_with(".exe").then_some(target)
    }
}

/// Da chiamare in un thread con COM inizializzato.
pub fn launch(id: &str) -> Result<(), String> {
    let item = item(id).ok_or("App non trovata: forse è stata disinstallata")?;
    unsafe {
        let pidl = SHGetIDListFromObject(&item).map_err(|e| e.message())?;
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC,
            lpIDList: pidl.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let result = ShellExecuteExW(&mut info);
        CoTaskMemFree(Some(pidl.cast()));
        match result {
            // L'utente ha risposto "No" alla richiesta di Windows.
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
            other => other.map_err(|e| format!("Avvio non riuscito: {}", e.message())),
        }
    }
}

fn enumerate() -> Option<Vec<(String, String)>> {
    unsafe {
        let folder = parse("shell:AppsFolder")?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems).ok()?;
        let mut apps = Vec::new();
        loop {
            let mut next = [None];
            let mut fetched = 0;
            if items.Next(&mut next, Some(&mut fetched)).is_err() || fetched == 0 {
                return Some(apps);
            }
            let Some(item) = next[0].take() else { return Some(apps) };
            let text = |kind| item.GetDisplayName(kind).ok().and_then(|s| take_string(s));
            if let (Some(id), Some(name)) = (text(SIGDN_PARENTRELATIVEPARSING), text(SIGDN_NORMALDISPLAY)) {
                apps.push((id, name));
            }
        }
    }
}

/// Conteggi di UserAssist, gli stessi con cui Windows propone le app più usate.
/// I nomi sono gli identificativi delle app, offuscati con ROT13.
fn usage_counts() -> HashMap<String, u32> {
    let mut counts = HashMap::new();
    unsafe {
        let mut key = HKEY::default();
        let path = w!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count"
        );
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return counts;
        }
        let mut name = vec![0u16; 16384];
        for index in 0.. {
            let mut name_len = name.len() as u32;
            let mut data = [0u8; 256];
            let mut data_len = data.len() as u32;
            let result = RegEnumValueW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if result != ERROR_SUCCESS {
                break;
            }
            if data_len >= 8 {
                let id: String = String::from_utf16_lossy(&name[..name_len as usize]).chars().map(rot13).collect();
                let count = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                counts.insert(id.to_lowercase(), count);
            }
        }
        let _ = RegCloseKey(key);
    }
    counts
}

fn rot13(c: char) -> char {
    match c {
        'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
        'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
        _ => c,
    }
}
