//! Privilegi di amministratore: il programma li usa solo per singole operazioni,
//! riavviando sé stesso con il consenso dell'utente, e per il resto ne fa a meno.

use super::com_thread;
use crate::log;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TOKEN_ELEVATION,
    TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenElevation, TokenElevationType, TokenElevationTypeFull,
    TokenPrimary,
};
use windows::Win32::System::Threading::{
    CreateProcessWithTokenW, GetCurrentProcess, GetExitCodeProcess, INFINITE, LOGON_WITH_PROFILE, OpenProcess, OpenProcessToken,
    PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows::core::{Error, HSTRING, Owned, PCWSTR, PWSTR, Result as WinResult, w};

/// Mostra la richiesta di Windows, attende la fine e restituisce il codice di uscita.
pub fn run(arguments: &str) -> Result<u32, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let arguments = HSTRING::from(arguments);
    com_thread(move || unsafe {
        let file = HSTRING::from(program.as_path());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            ..Default::default()
        };
        ShellExecuteExW(&mut info)?;
        let mut code = 1;
        WaitForSingleObject(info.hProcess, INFINITE);
        let result = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        result.map(|()| code)
    })
    .map_err(|e: Error| {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            "Autorizzazione annullata".to_owned()
        } else {
            format!("Autorizzazione non riuscita: {}", e.message())
        }
    })
}

/// Evita di ripetere all'infinito il riavvio, se non ottiene l'effetto voluto.
const RESTARTED: &str = "--senza-amministratore";

/// Aperto "come amministratore", Windows gli impedirebbe di parlare con i programmi
/// aperti normalmente, come Inventor: si riapre da solo nel modo consueto.
pub fn restart_as_user(arguments: &[String]) -> bool {
    if arguments.iter().any(|a| a == RESTARTED) || !has_extra_privileges().unwrap_or(false) {
        return false;
    }
    let command = arguments.iter().map(String::as_str).chain([RESTARTED]).collect::<Vec<_>>().join(" ");
    start_as_user(&command).inspect_err(|e| log!("riavvio senza privilegi: {e}")).is_ok()
}

unsafe fn token_value<T: Default>(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> WinResult<T> {
    let (mut value, mut size) = (T::default(), 0);
    unsafe { GetTokenInformation(token, class, Some((&raw mut value).cast()), size_of::<T>() as u32, &mut size)? };
    Ok(value)
}

/// Vero se il programma ha più privilegi di quelli con cui l'utente lavora di solito.
fn has_extra_privileges() -> WinResult<bool> {
    unsafe {
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token)?;
        Ok(token_value::<TOKEN_ELEVATION_TYPE>(*token, TokenElevationType)? == TokenElevationTypeFull)
    }
}

/// Se un programma è aperto come amministratore.
pub fn is_elevated(pid: u32) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let process = Owned::new(process);
        let mut token = Owned::new(HANDLE::default());
        // A chi non è amministratore Windows nega perfino la domanda.
        OpenProcessToken(*process, TOKEN_QUERY, &mut *token).is_err()
            || token_value::<TOKEN_ELEVATION>(*token, TokenElevation).is_ok_and(|e| e.TokenIsElevated != 0)
    }
}

/// Si avvia con i privilegi del desktop, cioè quelli dell'utente.
fn start_as_user(arguments: &str) -> WinResult<()> {
    let program = std::env::current_exe()?;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
        let shell = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(*shell, TOKEN_DUPLICATE | TOKEN_QUERY, &mut *token)?;
        let mut copy = Owned::new(HANDLE::default());
        DuplicateTokenEx(*token, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut *copy)?;
        let mut line: Vec<u16> = format!("\"{}\" {arguments}", program.display()).encode_utf16().chain([0]).collect();
        let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut process = PROCESS_INFORMATION::default();
        CreateProcessWithTokenW(
            *copy,
            LOGON_WITH_PROFILE,
            &HSTRING::from(program.as_path()),
            Some(PWSTR(line.as_mut_ptr())),
            Default::default(),
            None,
            PCWSTR::null(),
            &startup,
            &mut process,
        )?;
        let _ = CloseHandle(process.hThread);
        CloseHandle(process.hProcess)
    }
}
