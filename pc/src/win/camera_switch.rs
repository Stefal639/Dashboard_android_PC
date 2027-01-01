//! Spegnimento vero della videocamera: il dispositivo viene disattivato, come in
//! Gestione dispositivi, perciò sparisce anche alle app che la stanno usando.
//!
//! Serve l'amministratore. Per non chiederlo a ogni tocco, l'utente autorizza una
//! volta sola la creazione di due attività pianificate che eseguono `pnputil` di
//! Windows con argomenti fissi: chi le avvia può solo spegnere e riaccendere le
//! videocamere, non eseguire altro. Prima di spegnerle si ferma il servizio con cui
//! Windows le distribuisce alle app: finché le tiene aperte può rifiutare.

use super::{com_thread, elevation};
use crate::log;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_Enable_DevNode, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_Status,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB, CM_PROB_DISABLED, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Media::KernelStreaming::KSCATEGORY_VIDEO_CAMERA;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::TaskScheduler::{
    ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_SERVICE_ACCOUNT, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Result};

const INSTALL: &str = "--autorizza-videocamera";
const REMOVE: &str = "--revoca-videocamera";

const FOLDER: &str = "DashboardPC";
const OFF: &str = "Spegni videocamera";
const ON: &str = "Accendi videocamera";
/// Pieno controllo a Windows e amministratori; chi usa il PC può solo leggerle e avviarle.
const ACCESS: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;IU)";
/// Distribuisce alle app le immagini delle videocamere; riparte da solo quando serve.
const SERVICE: &str = "FrameServer";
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
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS::default(), CM_PROB::default());
    let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node(device)?, 0) };
    (result == CR_SUCCESS).then_some(problem == CM_PROB_DISABLED)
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
/// versione precedente, che non fermava il servizio: va chiesta di nuovo.
pub fn covered() -> Vec<String> {
    task().ok().filter(|xml| xml.contains(SERVICE)).map(|xml| devices_in(&xml)).unwrap_or_default()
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

fn task_xml(option: &str, stop_service: bool, devices: &[String]) -> String {
    let mut buffer = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    let system = String::from_utf16_lossy(&buffer[..length]);
    let stop = format!("<Exec><Command>{system}\\net.exe</Command><Arguments>stop {SERVICE} /y</Arguments></Exec>");
    let actions: String = stop_service
        .then_some(stop)
        .into_iter()
        .chain(devices.iter().map(|id| {
            let id = id.replace('&', "&amp;");
            format!(r#"<Exec><Command>{system}\pnputil.exe</Command><Arguments>{option} "{id}"</Arguments></Exec>"#)
        }))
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
        for (name, option) in [(ON, "/enable-device"), (OFF, "/disable-device")] {
            folder.RegisterTask(
                &BSTR::from(name),
                &BSTR::from(task_xml(option, name == OFF, &devices)),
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
    let devices: Vec<String> = devices.iter().map(|d| format!("{d} spenta={:?}", is_disabled(d))).collect();
    format!("[{}] esito dell'attività {result}", devices.join(", "))
}

/// Spegne o riaccende i dispositivi autorizzati.
pub fn switch(off: bool) -> std::result::Result<(), String> {
    let error = |e: windows::core::Error| format!("Videocamera: {}", e.message());
    let devices = covered();
    run(if off { OFF } else { ON }).map_err(error)?;
    let start = Instant::now();
    let mut retried = false;
    while devices.iter().filter_map(|d| is_disabled(d)).any(|disabled| disabled != off) {
        if !retried && start.elapsed() > RETRY_AFTER {
            retried = true;
            let _ = run(if off { OFF } else { ON });
        }
        if start.elapsed() > SWITCH_LIMIT {
            log!("videocamera non {}: {}", if off { "spenta" } else { "riaccesa" }, describe(&devices));
            if !off {
                return Err("Windows non riesce a riaccendere la videocamera: scollegala e ricollegala, o riavvia il PC".into());
            }
            // Altrimenti Windows la spegnerebbe al prossimo riavvio.
            let _ = run(ON);
            return Err("Windows non riesce a spegnere la videocamera mentre è in uso: spegnila dall'app".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
