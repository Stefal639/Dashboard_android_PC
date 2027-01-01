//! Chrome, Edge, Teams e gli altri programmi basati su Chromium usano la videocamera da
//! un processo a parte. Spesso la aprono direttamente, senza passare dal servizio di
//! Windows: terminando quel processo la lasciano, e le schede aperte restano intatte.

use super::identity::process_name;
use crate::log;
use windows::Win32::Foundation::{CloseHandle, HANDLE, NTSTATUS, UNICODE_STRING};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess};
use windows::core::{Owned, Result};

const CAPTURE: &str = "--utility-sub-type=video_capture.mojom.VideoCaptureService";
/// `ProcessCommandLineInformation`.
const COMMAND_LINE: u32 = 60;

windows_core::link!("ntdll.dll" "system" fn NtQueryInformationProcess(process: HANDLE, class: u32, data: *mut core::ffi::c_void, size: u32, needed: *mut u32) -> NTSTATUS);

/// Termina i processi dei browser che gestiscono la videocamera; restituisce quanti erano.
pub fn release_camera() -> usize {
    let found: Vec<u32> = processes().unwrap_or_default().into_iter().filter(|&pid| is_capture(pid)).collect();
    let mut released = 0;
    for pid in found {
        let name = process_name(pid).unwrap_or_default();
        let result = unsafe {
            OpenProcess(PROCESS_TERMINATE, false, pid).and_then(|process| {
                let process = Owned::new(process);
                TerminateProcess(*process, 1)
            })
        };
        match result {
            Ok(()) => {
                log!("videocamera tolta a {name}");
                released += 1;
            }
            Err(e) => log!("videocamera non tolta a {name}: {e}"),
        }
    }
    released
}

fn is_capture(pid: u32) -> bool {
    command_line(pid).is_some_and(|line| line.split_whitespace().any(|argument| argument == CAPTURE))
}

fn processes() -> Result<Vec<u32>> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut list = Vec::new();
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            list.push(entry.th32ProcessID);
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
        Ok(list)
    }
}

fn command_line(pid: u32) -> Option<String> {
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        // La struttura è seguita dal testo, lungo al massimo 64 KB.
        let mut buffer = vec![0u64; 8200];
        let (data, size) = (buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32);
        let mut needed = 0;
        if NtQueryInformationProcess(*process, COMMAND_LINE, data, size, &mut needed).is_err() {
            return None;
        }
        let text = buffer.as_ptr().cast::<UNICODE_STRING>().read();
        (!text.Buffer.is_null())
            .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer.0, text.Length as usize / 2)))
    }
}
