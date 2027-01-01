//! Spegnimento vero della videocamera: il dispositivo viene disattivato, come in
//! Gestione dispositivi, perciò sparisce anche alle app che la stanno usando.
//!
//! Serve l'amministratore. Per non chiederlo a ogni tocco, l'utente autorizza una
//! volta sola la creazione di due attività pianificate che eseguono comandi di Windows
//! con argomenti fissi: chi le avvia può solo spegnere e riaccendere le videocamere.

use super::{browser, com_thread, elevation};
use crate::log;
use std::collections::BTreeSet;
use std::os::windows::process::CommandExt;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_Enable_DevNode, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_Status,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB, CM_PROB_DISABLED, CR_SUCCESS, DN_NEED_RESTART,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Media::KernelStreaming::KSCATEGORY_VIDEO_CAMERA;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Services::{
    OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_DISABLED, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_START_TYPE, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_SERVICE_ACCOUNT, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Owned, Result};

const INSTALL: &str = "--autorizza-videocamera";
const REMOVE: &str = "--revoca-videocamera";

const FOLDER: &str = "DashboardPC";
const OFF: &str = "Spegni videocamera";
const ON: &str = "Accendi videocamera";
/// Pieno controllo a Windows e amministratori; chi usa il PC può solo leggerle e avviarle.
const ACCESS: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;IU)";
/// Distribuisce alle app le immagini delle videocamere; riparte da solo quando serve.
const SERVICE: &str = "FrameServer";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SWITCH_LIMIT: Duration = Duration::from_secs(10);
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// Da chiamare all'avvio: `Some` se il programma è stato aperto solo per questo.
pub fn run_as_admin(arguments: &[String]) -> Option<i32> {
    let result = if arguments.iter().any(|a| a == INSTALL) {
        // Una videocamera spenta adesso non compare tra quelle collegate.
        let devices: BTreeSet<String> = authorized().into_iter().chain(cameras()).collect();
        if devices.is_empty() {
            return Some(2);
        }
        install(&devices.into_iter().collect::<Vec<_>>())
    } else if arguments.iter().any(|a| a == REMOVE) {
        remove()
    } else {
        return None;
    };
    Some(i32::from(result.is_err()))
}

/// Mostra la richiesta di consenso di Windows e attende che sia tutto pronto.
pub fn request(enabled: bool) -> std::result::Result<(), String> {
    match elevation::run(if enabled { INSTALL } else { REMOVE })? {
        0 => Ok(()),
        2 => Err("Nessuna videocamera collegata: collegala e riprova".into()),
        _ => Err("Windows non ha permesso di completare l'operazione".into()),
    }
}

/// Le videocamere collegate e accese, escluse quelle virtuali.
pub fn cameras() -> Vec<String> {
    let mut list = Vec::new();
    unsafe {
        let mut length = 0;
        let category = &KSCATEGORY_VIDEO_CAMERA;
        if CM_Get_Device_Interface_List_SizeW(&mut length, category, None, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return list;
        }
        let mut buffer = vec![0u16; length as usize];
        if CM_Get_Device_Interface_ListW(category, None, &mut buffer, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return list;
        }
        for interface in buffer.split(|&c| c == 0).filter(|i| !i.is_empty()) {
            let interface = HSTRING::from_wide(interface);
            let mut id = [0u16; 512];
            let (mut kind, mut size) = (DEVPROPTYPE::default(), size_of_val(&id) as u32);
            let data = Some(id.as_mut_ptr().cast());
            if CM_Get_Device_Interface_PropertyW(&interface, &DEVPKEY_Device_InstanceId, &mut kind, data, &mut size, 0) == CR_SUCCESS {
                let id = String::from_utf16_lossy(&id[..(size as usize / 2).saturating_sub(1)]);
                if !id.starts_with(r"SWD\") && !list.contains(&id) {
                    list.push(id);
                }
            }
        }
    }
    list
}

fn node(device: &str) -> Option<u32> {
    let mut node = 0;
    let result = unsafe { CM_Locate_DevNodeW(&mut node, &HSTRING::from(device), CM_LOCATE_DEVNODE_NORMAL) };
    (result == CR_SUCCESS).then_some(node)
}

/// `None` se non è collegato.
pub fn is_disabled(device: &str) -> Option<bool> {
    status(device).map(|(_, problem)| problem == CM_PROB_DISABLED.0)
}

/// Stato e problema, come li riferisce Windows.
fn status(device: &str) -> Option<(u32, u32)> {
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node(device)?, 0) };
    (result == CR_SUCCESS).then_some((status.0, problem.0))
}

fn service() -> Result<ITaskService> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        Ok(service)
    }
}

fn folder() -> Result<ITaskFolder> {
    unsafe { service()?.GetFolder(&BSTR::from(format!(r"\{FOLDER}"))) }
}

fn task() -> Result<String> {
    com_thread(|| unsafe { folder()?.GetTask(&BSTR::from(OFF))?.Xml().map(|x| x.to_string()) })
}

/// I dispositivi che si possono spegnere. Nessuno se l'autorizzazione è di una
/// versione precedente, che non spegneva il servizio: va chiesta di nuovo.
pub fn covered() -> Vec<String> {
    task().ok().filter(|xml| xml.contains("taskkill")).map(|xml| devices_in(&xml)).unwrap_or_default()
}

/// Anche quelli autorizzati con una versione precedente.
fn authorized() -> Vec<String> {
    task().map(|xml| devices_in(&xml)).unwrap_or_default()
}

fn devices_in(xml: &str) -> Vec<String> {
    xml.split("<Arguments>")
        .skip(1)
        .filter_map(|part| part.split("</Arguments>").next()?.strip_prefix("/disable-device "))
        .map(|id| id.replace("&quot;", "\"").replace("&amp;", "&").trim_matches('"').to_owned())
        .collect()
}

/// I comandi di Windows per spegnere o riaccendere. Finché un'app riceve immagini il
/// dispositivo non si può disattivare, e le app si ricollegano subito: il servizio che le
/// distribuisce va fermato e tenuto spento. Chi la apre direttamente va fermato a parte (`browser`).
fn commands(off: bool, devices: &[String]) -> Vec<(&'static str, String)> {
    let devices = devices.iter().map(|id| ("pnputil", format!("{} \"{id}\"", if off { "/disable-device" } else { "/enable-device" })));
    let mut list = vec![("sc", format!("config {SERVICE} start= {}", if off { "disabled" } else { "demand" }))];
    if off {
        list.push(("sc", format!("stop {SERVICE}")));
        list.push(("taskkill", format!("/F /FI \"SERVICES eq {SERVICE}\"")));
        // Un secondo di attesa: `timeout` non funziona senza una console.
        list.push(("ping", "-n 2 127.0.0.1".into()));
    }
    list.extend(devices);
    list
}

fn task_xml(off: bool, devices: &[String]) -> String {
    let mut buffer = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    let system = String::from_utf16_lossy(&buffer[..length]);
    let actions: String = commands(off, devices)
        .into_iter()
        .map(|(program, arguments)| {
            let arguments = arguments.replace('&', "&amp;");
            format!("<Exec><Command>{system}\\{program}.exe</Command><Arguments>{arguments}</Arguments></Exec>")
        })
        .collect();
    format!(
        r#"<?xml version="1.0"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<Principals><Principal id="a"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>Queue</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowStartOnDemand>true</AllowStartOnDemand><ExecutionTimeLimit>PT1M</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="a">{actions}</Actions>
</Task>"#
    )
}

/// Crea le attività pianificate. Richiede l'amministratore.
pub fn install(devices: &[String]) -> Result<()> {
    // Finiscono in una riga di comando: nessun identificativo vero contiene virgolette.
    let devices: Vec<String> = devices.iter().filter(|d| !d.contains(['"', '<', '>'])).cloned().collect();
    com_thread(move || unsafe {
        let access = VARIANT::from(ACCESS);
        let root = service()?.GetFolder(&BSTR::from(r"\"))?;
        let folder = match folder() {
            Ok(folder) => folder,
            Err(_) => root.CreateFolder(&BSTR::from(FOLDER), &access)?,
        };
        for (name, off) in [(ON, false), (OFF, true)] {
            folder.RegisterTask(
                &BSTR::from(name),
                &BSTR::from(task_xml(off, &devices)),
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_SERVICE_ACCOUNT,
                &access,
            )?;
        }
        Ok(())
    })
}

/// Riaccende le videocamere e cancella le attività. Richiede l'amministratore.
pub fn remove() -> Result<()> {
    for (program, arguments) in commands(false, &[]) {
        let _ = std::process::Command::new(program).args(arguments.split(' ')).creation_flags(CREATE_NO_WINDOW).output();
    }
    for device in authorized() {
        if let Some(node) = node(&device) {
            unsafe { CM_Enable_DevNode(node, 0) };
        }
    }
    com_thread(|| unsafe {
        let Ok(folder) = folder() else { return Ok(()) };
        for name in [OFF, ON] {
            let _ = folder.DeleteTask(&BSTR::from(name), 0);
        }
        service()?.GetFolder(&BSTR::from(r"\"))?.DeleteFolder(&BSTR::from(FOLDER), 0)
    })
}

fn run(name: &'static str) -> Result<()> {
    com_thread(move || unsafe { folder()?.GetTask(&BSTR::from(name))?.Run(&VARIANT::default()).map(drop) })
}

/// Per il registro: stato dei dispositivi ed esito dell'ultimo comando di Windows.
pub fn describe(devices: &[String]) -> String {
    let result = com_thread(|| unsafe { folder()?.GetTask(&BSTR::from(OFF))?.LastTaskResult() });
    let result = result.map_or_else(|e| e.message(), |code| format!("{code:#x}"));
    let devices: Vec<String> = devices.iter().map(|d| format!("{d} spenta={:?} stato={:x?}", is_disabled(d), status(d))).collect();
    let service = service_state().map_or_else(|e| e.message(), |(start, state)| format!("avvio {} stato {}", start.0, state.0));
    format!("[{}] esito dell'attività {result}; servizio {service}", devices.join(", "))
}

/// Spegne o riaccende i dispositivi autorizzati.
pub fn switch(off: bool) -> std::result::Result<(), String> {
    let error = |e: windows::core::Error| format!("Videocamera: {}", e.message());
    let devices = covered();
    let waits_restart = |d: &String| status(d).is_some_and(|(s, p)| s & DN_NEED_RESTART.0 != 0 && p != CM_PROB_DISABLED.0);
    if off && devices.iter().any(waits_restart) {
        log!("videocamera in attesa di un riavvio: {}", describe(&devices));
        return Err("La videocamera potrebbe essere ancora accesa: controlla la spia. Per poterla spegnere del tutto, riavvia il PC".into());
    }
    let mut released = Instant::now();
    if off {
        browser::release_camera();
    }
    run(if off { OFF } else { ON }).map_err(error)?;
    let start = Instant::now();
    let mut retried = false;
    loop {
        let switched = devices.iter().filter_map(|d| is_disabled(d)).all(|disabled| disabled == off);
        if switched && (off || !service_disabled()) {
            return Ok(());
        }
        if !retried && start.elapsed() > RETRY_AFTER {
            log!("videocamera non {}: {}", if off { "spenta" } else { "riaccesa" }, describe(&devices));
            retried = true;
            let _ = run(if off { OFF } else { ON });
        }
        // Una pagina può riprenderla subito: finché Windows non l'ha spenta si insiste.
        if off && released.elapsed() > Duration::from_secs(1) {
            released = Instant::now();
            browser::release_camera();
        }
        if start.elapsed() > SWITCH_LIMIT {
            log!("videocamera, rinuncia: {}", describe(&devices));
            return Err(if off {
                "La videocamera potrebbe essere ancora accesa: controlla la spia e spegnila anche dall'app".into()
            } else {
                "Windows non riesce a riaccendere la videocamera: scollegala e ricollegala, o riavvia il PC".into()
            });
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Se al servizio delle videocamere è vietato partire.
pub fn service_disabled() -> bool {
    service_state().is_ok_and(|(start, _)| start == SERVICE_DISABLED)
}

fn service_state() -> Result<(SERVICE_START_TYPE, SERVICE_STATUS_CURRENT_STATE)> {
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let service = Owned::new(OpenServiceW(*manager, &HSTRING::from(SERVICE), SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)?);
        let mut status = SERVICE_STATUS::default();
        QueryServiceStatus(*service, &mut status)?;
        // La struttura è seguita dai suoi testi.
        let mut buffer = [0u64; 1024];
        let mut size = 0;
        QueryServiceConfigW(*service, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size)?;
        Ok(((*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType, status.dwCurrentState))
    }
}
