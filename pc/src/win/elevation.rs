//! Operazioni da amministratore: il programma riavvia sé stesso con il consenso dell'utente.

use super::com_thread;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{Error, HSTRING, PCWSTR, w};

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
