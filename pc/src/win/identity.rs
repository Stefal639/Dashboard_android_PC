//! A quale programma appartiene una finestra.

use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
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
    aumid: Option<String>,
    exe: Option<String>,
}

pub fn of_window(hwnd: HWND) -> Identity {
    Identity { aumid: aumid(hwnd), exe: exe_path(hwnd) }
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

    fn start_menu_item(&self) -> Option<IShellItem> {
        parse(&format!(r"shell:AppsFolder\{}", self.aumid.as_deref()?))
    }
}

fn parse(name: &str) -> Option<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(name), None) }.ok()
}

fn aumid(hwnd: HWND) -> Option<String> {
    let value = unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        store.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string()
    };
    (!value.is_empty()).then_some(value)
}

fn exe_path(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let result =
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&buffer[..len as usize]))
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

unsafe fn take_string(text: PWSTR) -> Option<String> {
    unsafe {
        let result = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        result.filter(|s| !s.is_empty())
    }
}
