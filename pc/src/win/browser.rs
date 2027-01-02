//! Chrome, Edge, Teams e gli altri programmi basati su Chromium usano la videocamera da
//! un processo a parte. Spesso la aprono direttamente, senza passare dal servizio di
//! Windows: terminando quel processo la lasciano, e le schede aperte restano intatte.

use super::identity::process_name;
use crate::log;
use std::collections::BTreeSet;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, NTSTATUS, UNICODE_STRING, WPARAM};
use windows::Win32::Media::KernelStreaming::{KSCATEGORY_VIDEO, KSCATEGORY_VIDEO_CAMERA};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{
    DBT_DEVICEARRIVAL, DBT_DEVTYP_DEVICEINTERFACE, DEV_BROADCAST_DEVICEINTERFACE_W, EnumWindows, FindWindowExW, GetClassNameW,
    GetWindowThreadProcessId, HWND_MESSAGE, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_DEVICECHANGE,
};
use windows::core::{BOOL, Owned, Result};

/// Solo per non restare in un ciclo se le finestre cambiano mentre le si elenca.
const MAX_WINDOWS: usize = 20_000;
const CAPTURE: &str = "--utility-sub-type=video_capture.mojom.VideoCaptureService";
/// `ProcessCommandLineInformation`.
const COMMAND_LINE: u32 = 60;

windows_core::link!("ntdll.dll" "system" fn NtQueryInformationProcess(process: HANDLE, class: u32, data: *mut core::ffi::c_void, size: u32, needed: *mut u32) -> NTSTATUS);

/// Termina i processi dei browser che gestiscono la videocamera; restituisce quanti erano.
pub fn release_camera() -> usize {
    let mut released = 0;
    for pid in capture_processes() {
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

/// I processi con cui i browser usano le videocamere, o ne leggono l'elenco.
pub fn capture_processes() -> Vec<u32> {
    processes().unwrap_or_default().into_iter().filter(|&pid| is_capture(pid)).collect()
}

/// Fa ritrovare la videocamera ai browser dopo che gliela si è tolta. L'avviso si ripete:
/// Windows può impiegare un attimo a ridare il permesso.
pub fn return_camera() {
    for delay in [300, 2500] {
        std::thread::sleep(Duration::from_millis(delay));
        log!("videocamera: avvisati {} browser", announce_camera());
    }
}

/// Avvisa i browser che una videocamera è stata collegata, come farebbe Windows. Conservano
/// l'elenco delle videocamere e, se l'hanno letto mentre gliela si toglieva, è rimasto vuoto.
/// Restituisce quanti programmi hanno ricevuto l'avviso.
pub fn announce_camera() -> usize {
    let mut reached = BTreeSet::new();
    for category in [KSCATEGORY_VIDEO, KSCATEGORY_VIDEO_CAMERA] {
        let event = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: category,
            ..Default::default()
        };
        let (kind, data) = (WPARAM(DBT_DEVICEARRIVAL as usize), LPARAM(&raw const event as isize));
        for (window, pid, _) in listeners() {
            let result = unsafe { SendMessageTimeoutW(window, WM_DEVICECHANGE, kind, data, SMTO_ABORTIFHUNG, 1000, None) };
            if result.0 != 0 {
                reached.insert(pid);
            }
        }
    }
    reached.len()
}

/// Le finestre nascoste dei programmi basati su Chromium, con processo e nome della classe.
/// Una ascolta i dispositivi, ma il suo nome cambia tra le versioni; le altre ignorano l'avviso.
pub fn listeners() -> Vec<(HWND, u32, String)> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut windows as isize));
        // Quelle che ricevono solo messaggi non compaiono tra le altre.
        let mut previous = None;
        while let Ok(window) = FindWindowExW(Some(HWND_MESSAGE), previous, None, None) {
            if windows.len() > MAX_WINDOWS {
                break;
            }
            windows.push(window);
            previous = Some(window);
        }
    }
    let described: Vec<(HWND, u32, String)> = windows
        .into_iter()
        .map(|window| {
            let (mut pid, mut class) = (0, [0u16; 128]);
            let length = unsafe {
                GetWindowThreadProcessId(window, Some(&mut pid));
                GetClassNameW(window, &mut class)
            };
            (window, pid, String::from_utf16_lossy(&class[..length as usize]))
        })
        .collect();
    let chromium: BTreeSet<u32> =
        described.iter().filter(|(_, _, class)| class.starts_with("Chrome_WidgetWin_")).map(|w| w.1).collect();
    described
        .into_iter()
        .filter(|(window, pid, _)| chromium.contains(pid) && !unsafe { IsWindowVisible(*window) }.as_bool())
        .collect()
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
