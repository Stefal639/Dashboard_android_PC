//! A quale programma appartiene una finestra.

use super::start_menu;
use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, ERROR_SUCCESS, HANDLE, HWND};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::{HSTRING, PWSTR, w};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identity {
    /// AppUserModelID: presente per le app dello Store e per molte altre.
    pub aumid: Option<String>,
    pub exe: Option<String>,
}

pub fn of_window(hwnd: HWND) -> Identity {
    let mut identity = Identity { aumid: window_aumid(hwnd), exe: None };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            identity.exe = exe_path(process);
            identity.aumid = identity.aumid.or_else(|| process_aumid(process));
            let _ = CloseHandle(process);
        }
    }
    identity
}

impl Identity {
    /// L'app nel menu Start se Windows la conosce, altrimenti il suo eseguibile.
    pub fn shell_item(&self) -> Option<IShellItem> {
        self.start_menu_item().or_else(|| parse(self.exe.as_deref()?))
    }

    pub fn display_name(&self) -> String {
        if let Some(name) = self.start_menu_item().and_then(|item| unsafe {
            take_string(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)
        }) {
            return name;
        }
        let Some(exe) = &self.exe else { return String::new() };
        file_description(exe).unwrap_or_else(|| {
            Path::new(exe).file_stem().unwrap_or_default().to_string_lossy().into_owned()
        })
    }

    pub fn start_menu_item(&self) -> Option<IShellItem> {
        start_menu::item(self.aumid.as_deref()?)
    }
}

pub fn parse(name: &str) -> Option<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }.ok()
}

fn window_aumid(hwnd: HWND) -> Option<String> {
    let value = unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        store.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string()
    };
    (!value.is_empty()).then_some(value)
}

/// Solo per le app installate come pacchetto, per esempio il Blocco note di Windows 11.
unsafe fn process_aumid(process: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    let result = unsafe { GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    // La lunghezza comprende il terminatore.
    (result == ERROR_SUCCESS && len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}

unsafe fn exe_path(process: HANDLE) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// Il nome del programma, per il registro. `None` se il processo è terminato.
pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(process) => process,
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return None,
            Err(_) => return Some(format!("processo {pid}")), // Protetto, ma esiste.
        };
        let exe = exe_path(process);
        let _ = CloseHandle(process);
        let exe = exe?;
        Some(Path::new(&exe).file_name()?.to_string_lossy().into_owned())
    }
}

/// Il nome leggibile scritto nell'eseguibile, per esempio "Google Chrome".
fn file_description(exe: &str) -> Option<String> {
    let exe = HSTRING::from(exe);
    unsafe {
        let size = GetFileVersionInfoSizeW(&exe, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&exe, None, size, data.as_mut_ptr().cast()).ok()?;

        let mut pointer: *mut c_void = std::ptr::null_mut();
        let mut len = 0;
        let found =
            VerQueryValueW(data.as_ptr().cast(), w!(r"\VarFileInfo\Translation"), &mut pointer, &mut len);
        if !found.as_bool() || len < 4 {
            return None;
        }
        let [language, codepage] = pointer.cast::<[u16; 2]>().read_unaligned();
        let query = HSTRING::from(format!(r"\StringFileInfo\{language:04x}{codepage:04x}\FileDescription"));
        if !VerQueryValueW(data.as_ptr().cast(), &query, &mut pointer, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(pointer.cast::<u16>(), len as usize);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// Converte e libera una stringa restituita da COM.
pub unsafe fn take_string(text: PWSTR) -> Option<String> {
    unsafe {
        let result = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        result.filter(|s| !s.is_empty())
    }
}
