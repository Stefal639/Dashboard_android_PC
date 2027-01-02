//! Le versioni dalla 0.8 alla 0.9.1 potevano bloccare la videocamera. La funzione non c'è
//! più: qui si toglie quello che può aver lasciato in Windows, cioè il permesso negato, il
//! dispositivo o il suo servizio disattivati, e le due attività pianificate per farlo.

use super::{com_thread, elevation, registry};
use crate::log;
use crate::settings::Settings;
use std::os::windows::process::CommandExt;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_Enable_DevNode, CM_Get_DevNode_Status, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB,
    CM_PROB_DISABLED, CR_SUCCESS,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Services::{
    OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW, SC_MANAGER_CONNECT, SERVICE_DISABLED,
    SERVICE_QUERY_CONFIG,
};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, HSTRING, Owned, Result};

const REMOVE: &str = "--revoca-videocamera";
const FOLDER: &str = "DashboardPC";
const OFF: &str = "Spegni videocamera";
const ON: &str = "Accendi videocamera";
/// Distribuisce alle app le immagini delle videocamere.
const SERVICE: &str = "FrameServer";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Da chiamare all'avvio: `Some` se il programma è stato aperto solo per questo.
pub fn run_as_admin(arguments: &[String]) -> Option<i32> {
    arguments.iter().any(|a| a == REMOVE).then(|| i32::from(remove().is_err()))
}

/// Mostra la richiesta di consenso di Windows e cancella le attività pianificate.
pub fn request_removal() -> std::result::Result<(), String> {
    match elevation::run(REMOVE)? {
        0 => Ok(()),
        _ => Err("Windows non ha permesso di completare l'operazione".into()),
    }
}

/// Se restano le attività pianificate: per cancellarle serve l'amministratore.
pub fn needed() -> bool {
    task(OFF).is_ok() || task(ON).is_ok()
}

/// Rende di nuovo utilizzabile una videocamera rimasta bloccata.
pub fn restore(settings: &Settings) {
    let keys = settings.blocked_camera_keys();
    if !keys.is_empty() {
        // Solo i permessi negati da noi: gli altri li ha scelti l'utente.
        let denied = keys.iter().filter(|k| registry::string(k, "Value").as_deref() == Some("Deny"));
        let result: Result<()> = denied.map(|k| registry::set_string(k, "Value", "Allow")).collect();
        match result {
            Ok(()) => {
                log!("videocamera: permesso ridato");
                if let Err(e) = settings.forget_blocked_camera() {
                    log!("videocamera: {e:#}");
                }
            }
            Err(e) => log!("videocamera: permesso non ridato: {e}"),
        }
    }
    if needed() && (service_disabled() || devices().iter().any(|d| is_disabled(d) == Some(true))) {
        let result = com_thread(|| unsafe { folder()?.GetTask(&BSTR::from(ON))?.Run(&VARIANT::default()).map(drop) });
        log!("videocamera da riaccendere: {result:?}");
    }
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

fn task(name: &'static str) -> Result<String> {
    com_thread(move || unsafe { folder()?.GetTask(&BSTR::from(name))?.Xml().map(|x| x.to_string()) })
}

/// I dispositivi che le attività potevano spegnere.
fn devices() -> Vec<String> {
    let xml = task(OFF).unwrap_or_default();
    xml.split("<Arguments>")
        .skip(1)
        .filter_map(|part| part.split("</Arguments>").next()?.strip_prefix("/disable-device "))
        .map(|id| id.replace("&quot;", "\"").replace("&amp;", "&").trim_matches('"').to_owned())
        .collect()
}

/// Riaccende le videocamere e cancella le attività. Richiede l'amministratore.
pub fn remove() -> Result<()> {
    if service_disabled() {
        let arguments = ["config", SERVICE, "start=", "demand"];
        let _ = std::process::Command::new("sc").args(arguments).creation_flags(CREATE_NO_WINDOW).output();
    }
    for device in devices() {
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

/// Se al servizio delle videocamere è vietato partire.
pub fn service_disabled() -> bool {
    let start = || unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let service = Owned::new(OpenServiceW(*manager, &HSTRING::from(SERVICE), SERVICE_QUERY_CONFIG)?);
        // La struttura è seguita dai suoi testi.
        let mut buffer = [0u64; 1024];
        let mut size = 0;
        QueryServiceConfigW(*service, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size)?;
        Result::Ok((*buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()).dwStartType)
    };
    start().is_ok_and(|start| start == SERVICE_DISABLED)
}
