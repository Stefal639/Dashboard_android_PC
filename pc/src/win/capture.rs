//! Uso di microfono e videocamera da parte delle app, e loro blocco.
//!
//! Il microfono è in uso se un programma ha una registrazione attiva; per la
//! videocamera lo dice il sistema multimediale di Windows. Le versioni meno recenti
//! lo annotano anche nel registro, che si controlla in più. Il microfono si blocca silenziando i dispositivi;
//! la videocamera togliendo alle app il permesso, come in Impostazioni → Privacy, e
//! chiudendo il processo con cui i browser la usano. Se un programma la tiene accesa lo
//! stesso, la si disattiva del tutto con l'autorizzazione dell'utente (`camera_switch`).

use super::identity::process_name;
use super::{browser, camera_switch, registry};
use crate::log;
use crate::protocol::{Capture, CaptureState};
use crate::settings::Settings;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceCollection,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSensorActivitiesReport, IMFSensorActivitiesReportCallback, IMFSensorActivitiesReportCallback_Impl,
    IMFSensorActivityMonitor, MF_VERSION, MFSTARTUP_LITE,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::core::{Error, HRESULT, Interface, PCSTR, PCWSTR, Ref, Result, implement, s, w};

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const SWITCHABLE_CHECK: Duration = Duration::from_secs(5);
const CAMERA_STOPS_WITHIN: Duration = Duration::from_millis(2500);
/// Un browser potrebbe riprenderla subito: conta solo se resta libera per un po'.
const CAMERA_STAYS_FREE: Duration = Duration::from_millis(600);
const STAYS_AFTER_RESTORE: Duration = Duration::from_secs(120);
const RELEASE_EVERY: Duration = Duration::from_secs(1);

pub struct Blocker {
    settings: Arc<Settings>,
    /// Microfoni visti durante il blocco; `true` se silenziati da noi.
    blocked_microphones: BTreeMap<String, bool>,
    cameras: Option<CameraMonitor>,
    /// Ultimo tentativo di avviare `cameras`.
    started: Instant,
    /// Il blocco c'è, ma Windows non ha confermato che la videocamera sia spenta.
    uncertain: bool,
    /// Ultima volta che la si è tolta a un browser.
    released: Instant,
    /// Quando è stata riaccesa dal telefono.
    restored: Option<Instant>,
    /// Videocamere che si possono spegnere, e quando lo si è controllato.
    switchable: (Vec<String>, Instant),
    /// Se l'autorizzazione a spegnerle è già stata chiesta da quando il programma è aperto.
    asked: bool,
    /// Ultimi utilizzatori annotati nel log, di microfono e videocamera.
    reported: [BTreeSet<String>; 2],
}

impl Blocker {
    pub fn new(settings: Arc<Settings>) -> Self {
        let cameras = CameraMonitor::start()
            .inspect_err(|e| log!("controllo della videocamera non disponibile: {e}"))
            .ok();
        Self { settings, blocked_microphones: BTreeMap::new(), cameras, started: Instant::now(), uncertain: false, released: Instant::now(), restored: None, switchable: (camera_switch::covered(), Instant::now()), asked: false, reported: Default::default() }
    }

    /// Un dispositivo compare se un'app lo usa. Resta finché è bloccato: molte
    /// app lo rilasciano quando è spento, e serve poterlo riattivare.
    pub fn state(&mut self) -> Capture {
        let users = microphone_users().unwrap_or_default();
        let in_use = !users.is_empty();
        self.report(0, "microfono", users);
        let microphone = (in_use || !self.blocked_microphones.is_empty())
            .then(|| CaptureState { in_use, blocked: self.microphones_blocked().unwrap_or(false) })
            .filter(|s| s.in_use || s.blocked);

        if self.switchable.1.elapsed() > SWITCHABLE_CHECK {
            self.switchable = (camera_switch::covered(), Instant::now());
        }
        let switched_off = self.switched_off();
        if self.cameras.is_none() && !switched_off && !camera_switch::service_disabled() && self.started.elapsed() > SWITCHABLE_CHECK {
            self.started = Instant::now();
            self.cameras = CameraMonitor::start().ok();
        }
        // Il registro di Windows può restare indietro: una videocamera spenta non la usa nessuno.
        let users = if switched_off && camera_switch::cameras().is_empty() { BTreeSet::new() } else { self.camera_users() };
        let in_use = !users.is_empty() || self.uncertain;
        self.report(1, "videocamera", users);
        let blocked = self.camera_blocked() || self.held_off();
        if blocked && self.released.elapsed() > RELEASE_EVERY && self.cameras.iter().any(|c| !c.users().is_empty()) {
            self.released = Instant::now();
            browser::release_camera();
        }
        // Dopo averla riaccesa il pulsante resta per un po', anche se l'app non l'ha ancora ripresa.
        let restored = self.restored.is_some_and(|t| t.elapsed() < STAYS_AFTER_RESTORE);
        let camera = (in_use || blocked || restored).then_some(CaptureState { in_use, blocked });
        Capture { microphone, camera }
    }

    fn camera_users(&self) -> BTreeSet<String> {
        let mut users = registry_users("webcam");
        users.extend(self.cameras.iter().flat_map(CameraMonitor::users));
        users
    }

    /// Se il rilevamento sbaglia, dal log si capisce quale programma c'entra.
    fn report(&mut self, slot: usize, device: &str, users: BTreeSet<String>) {
        if self.reported[slot] != users {
            let names: Vec<&str> = users.iter().map(String::as_str).collect();
            log!("{device} in uso da: {}", if names.is_empty() { "nessuno".into() } else { names.join(", ") });
            self.reported[slot] = users;
        }
    }

    fn microphones_blocked(&mut self) -> Result<bool> {
        let microphones = microphones()?;
        if !self.blocked_microphones.is_empty() {
            for (id, device) in &microphones {
                if unsafe { device.GetMute()? }.as_bool() {
                    continue;
                }
                if self.blocked_microphones.contains_key(id) {
                    // Riattivato dall'utente in Windows: il blocco non vale più.
                    self.blocked_microphones.clear();
                    return Ok(false);
                }
                // Collegato durante il blocco, per esempio una cuffia.
                unsafe { device.SetMute(true, std::ptr::null())? };
                self.blocked_microphones.insert(id.clone(), true);
            }
        }
        let mut all = !microphones.is_empty();
        for (_, device) in &microphones {
            all &= unsafe { device.GetMute()? }.as_bool();
        }
        Ok(all)
    }

    pub fn block_microphone(&mut self, blocked: bool) -> std::result::Result<(), String> {
        let error = |e: windows::core::Error| format!("Microfono: {}", e.message());
        let microphones = microphones().map_err(error)?;
        if microphones.is_empty() {
            return Err("Nessun microfono collegato".into());
        }
        let before = std::mem::take(&mut self.blocked_microphones);
        for (id, device) in microphones {
            unsafe {
                let muted = device.GetMute().map_err(error)?.as_bool();
                if blocked {
                    device.SetMute(true, std::ptr::null()).map_err(error)?;
                    self.blocked_microphones.insert(id, !muted);
                } else if before.get(&id).copied().unwrap_or(true) {
                    // Quelli che erano già silenziati prima del blocco restano tali.
                    device.SetMute(false, std::ptr::null()).map_err(error)?;
                }
            }
        }
        Ok(())
    }

    fn switched_off(&self) -> bool {
        self.switchable.0.iter().any(|d| camera_switch::is_disabled(d) == Some(true))
    }

    /// Spenta da DashboardPC, anche se il programma è stato chiuso o aggiornato nel frattempo.
    fn held_off(&self) -> bool {
        let denied = || camera_keys().iter().all(|k| registry::string(k, "Value").as_deref() == Some("Deny"));
        !self.switchable.0.is_empty() && (self.switched_off() || camera_switch::service_disabled() || denied())
    }

    fn camera_blocked(&self) -> bool {
        let keys = self.settings.blocked_camera_keys();
        if keys.is_empty() {
            return false;
        }
        let blocked = keys.iter().all(|k| registry::string(k, "Value").as_deref() == Some("Deny"));
        if !blocked {
            // Permesso ridato dalle impostazioni di Windows.
            self.remember_camera_keys(Vec::new());
        }
        blocked
    }

    pub fn block_camera(&mut self, blocked: bool) -> std::result::Result<(), String> {
        let error = |e: windows::core::Error| format!("Videocamera: {}", e.message());
        self.switchable = (camera_switch::covered(), Instant::now());
        if !blocked {
            log!("videocamera da riaccendere");
            self.uncertain = false;
            // Prima i permessi: vanno ridati anche se il resto non riesce.
            for key in camera_keys() {
                registry::set_string(&key, "Value", "Allow").map_err(error)?;
            }
            self.remember_camera_keys(Vec::new());
            if self.switched_off() || !self.switchable.0.is_empty() && camera_switch::service_disabled() {
                self.cameras = None; // Il servizio a cui era collegato non c'è più.
                camera_switch::switch(false)?;
            }
            self.restored = Some(Instant::now());
            // Chi ne ha letto l'elenco durante il blocco la crede scollegata.
            browser::release_camera();
            std::thread::spawn(|| {
                for delay in [700, 2500] {
                    std::thread::sleep(Duration::from_millis(delay));
                    log!("videocamera: avvisati {} browser", browser::announce_camera());
                }
            });
            log!("videocamera riaccesa: {}", camera_switch::describe(&self.switchable.0));
            return Ok(());
        }
        log!("videocamera da spegnere: collegate {:?}, autorizzate {:?}", camera_switch::cameras(), self.switchable.0);
        if self.cameras.is_none() {
            self.cameras = CameraMonitor::start().ok();
            // Appena avviato non sa ancora chi la sta usando.
            std::thread::sleep(Duration::from_millis(1500));
        }
        self.deny_camera()?;
        if self.camera_stops() {
            if self.cameras.is_some() {
                log!("videocamera spenta");
                return Ok(());
            }
            self.uncertain = true;
            return Err("Videocamera bloccata, ma Windows non dice se è ancora accesa: controlla la spia".into());
        }
        // Resta il modo più drastico, che per alcune videocamere richiede poi un riavvio.
        let (monitor, registry) = (self.cameras.iter().flat_map(CameraMonitor::users).collect::<Vec<_>>(), registry_users("webcam"));
        log!("videocamera ancora in uso: secondo Windows {monitor:?}, secondo il registro {registry:?}");
        if self.switchable.0.iter().any(|d| camera_switch::is_disabled(d).is_some()) {
            // Dipende dal servizio che sta per fermarsi: riparte da solo alla riaccensione.
            self.cameras = None;
            if let Err(message) = camera_switch::switch(true) {
                self.uncertain = true;
                return Err(message);
            }
            log!("videocamera spenta del tutto");
            if camera_switch::cameras().is_empty() {
                return Ok(());
            }
            return Err("Un'altra videocamera è ancora accesa: nelle opzioni di DashboardPC togli e rimetti «Spegni del tutto la videocamera»".into());
        }
        if !self.asked && !camera_switch::cameras().is_empty() {
            self.asked = true;
            // La richiesta di Windows attende l'utente: nel frattempo il resto deve funzionare.
            std::thread::spawn(|| {
                let result = camera_switch::request(true).and_then(|()| camera_switch::switch(true));
                log!("videocamera, prima autorizzazione: {result:?}");
            });
            return Err("Conferma sul PC la richiesta di Windows: la videocamera si spegnerà subito dopo".into());
        }
        // Le app classiche non perdono una videocamera già accesa: meglio dirlo.
        Err("L'app sta ancora usando la videocamera. Attiva «Spegni del tutto la videocamera» nelle opzioni di DashboardPC".into())
    }

    /// Toglie alle app il permesso di usare le videocamere, come nelle impostazioni di Windows.
    fn deny_camera(&self) -> std::result::Result<(), String> {
        let error = |e: windows::core::Error| format!("Videocamera: {}", e.message());
        let keys = camera_keys();
        // Si annotano prima di cambiarle: dopo un'interruzione si può sempre sbloccare.
        self.settings.set_blocked_camera_keys(keys.to_vec()).map_err(|e| format!("{e:#}"))?;
        for key in &keys {
            registry::set_string(key, "Value", "Deny").map_err(error)?;
        }
        Ok(())
    }

    /// La toglie ai browser e attende che nessuno la usi più.
    fn camera_stops(&mut self) -> bool {
        let start = Instant::now();
        let mut free_since = None;
        browser::release_camera();
        self.released = start;
        while start.elapsed() < CAMERA_STOPS_WITHIN {
            if self.camera_users().is_empty() {
                if free_since.get_or_insert_with(Instant::now).elapsed() > CAMERA_STAYS_FREE {
                    return true;
                }
            } else {
                free_since = None;
                if self.released.elapsed() > RELEASE_EVERY {
                    self.released = Instant::now();
                    browser::release_camera();
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn remember_camera_keys(&self, keys: Vec<String>) {
        if let Err(e) = self.settings.set_blocked_camera_keys(keys) {
            log!("blocco della videocamera: {e:#}");
        }
    }
}

/// I permessi di usare le videocamere: di tutte le app, e di quelle classiche.
fn camera_keys() -> [String; 2] {
    [format!(r"{STORE}\webcam"), format!(r"{STORE}\webcam\NonPackaged")]
}

/// Chi risulta usare il dispositivo secondo il registro. Le versioni recenti di
/// Windows 11 non lo aggiornano più, quindi da solo non basta.
fn registry_users(device: &str) -> BTreeSet<String> {
    let store = format!(r"{STORE}\{device}");
    let classic = format!(r"{store}\NonPackaged");
    // Dopo uno spegnimento improvviso restano voci mai chiuse: si ignorano.
    let boot = unsafe {
        let now = GetSystemTimeAsFileTime();
        let now = (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime);
        now.saturating_sub(GetTickCount64() * 10_000)
    };
    let mut users = BTreeSet::new();
    for parent in [store, classic] {
        for app in registry::subkeys(&parent) {
            let key = format!(r"{parent}\{app}");
            if registry::qword(&key, "LastUsedTimeStop") == Some(0)
                && registry::qword(&key, "LastUsedTimeStart").is_some_and(|start| start > boot)
            {
                users.insert(app.rsplit('#').next().unwrap_or(&app).to_owned());
            }
        }
    }
    users
}

/// I programmi che stanno registrando da un microfono qualsiasi.
fn microphone_users() -> Result<BTreeSet<String>> {
    let mut users = registry_users("microphone");
    unsafe {
        let list = capture_devices()?;
        for i in 0..list.GetCount()? {
            // Un dispositivo scollegato proprio adesso non deve nascondere gli altri.
            let _ = list.Item(i).and_then(|device| {
                let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
                let sessions = manager.GetSessionEnumerator()?;
                for i in 0..sessions.GetCount()? {
                    let session = sessions.GetSession(i)?;
                    if session.GetState()? == AudioSessionStateActive {
                        // Con più processi insieme l'identificativo è comunque valido.
                        let pid = session.cast::<IAudioSessionControl2>()?.GetProcessId().unwrap_or_default();
                        users.extend(process_name(pid));
                    }
                }
                Ok(())
            });
        }
    }
    Ok(users)
}

type CameraUsers = Arc<Mutex<HashMap<String, Vec<u32>>>>;

/// Avvisa quando un programma accende o spegne una videocamera.
struct CameraMonitor {
    /// Processi che stanno ricevendo immagini, per videocamera.
    streaming: CameraUsers,
    monitor: IMFSensorActivityMonitor,
}

impl CameraMonitor {
    fn start() -> Result<Self> {
        type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
        type Create = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
        let streaming = CameraUsers::default();
        let callback: IMFSensorActivitiesReportCallback = CameraCallback(streaming.clone()).into();
        unsafe {
            // Caricate solo qui: le edizioni N di Windows possono non averle, e
            // il programma deve partire lo stesso.
            let startup: Startup = std::mem::transmute(function(w!("mfplat.dll"), s!("MFStartup"))?);
            startup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            let create: Create = std::mem::transmute(function(w!("mfsensorgroup.dll"), s!("MFCreateSensorActivityMonitor"))?);
            let mut monitor = std::ptr::null_mut();
            create(callback.as_raw(), &mut monitor).ok()?;
            let monitor = IMFSensorActivityMonitor::from_raw(monitor);
            monitor.Start()?;
            Ok(Self { streaming, monitor })
        }
    }

    fn users(&self) -> Vec<String> {
        // Chi è terminato senza avvisare non conta più.
        self.streaming.lock().unwrap().values().flatten().filter_map(|pid| process_name(*pid)).collect()
    }
}

impl Drop for CameraMonitor {
    fn drop(&mut self) {
        let _ = unsafe { self.monitor.Stop() };
    }
}

unsafe fn function(library: PCWSTR, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize> {
    unsafe {
        let library = LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        GetProcAddress(library, name).ok_or_else(Error::from_thread)
    }
}

#[implement(IMFSensorActivitiesReportCallback)]
struct CameraCallback(CameraUsers);

impl IMFSensorActivitiesReportCallback_Impl for CameraCallback_Impl {
    fn OnActivitiesReport(&self, report: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let report = report.ok()?;
        unsafe {
            for i in 0..report.GetCount()? {
                let camera = report.GetActivityReport(i)?;
                let mut link = [0u16; 1024];
                let mut length = 0;
                camera.GetSymbolicLink(&mut link, &mut length)?;
                let mut streaming = Vec::new();
                for i in 0..camera.GetProcessCount()? {
                    let process = camera.GetProcessActivity(i)?;
                    if process.GetStreamingState()?.as_bool() {
                        streaming.push(process.GetProcessId()?);
                    }
                }
                let link = String::from_utf16_lossy(&link[..(length as usize).min(link.len())]);
                self.0.lock().unwrap().insert(link, streaming);
            }
        }
        Ok(())
    }
}

fn capture_devices() -> Result<IMMDeviceCollection> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
    }
}

/// I microfoni attivi, con il loro identificativo.
fn microphones() -> Result<Vec<(String, IAudioEndpointVolume)>> {
    unsafe {
        let list = capture_devices()?;
        (0..list.GetCount()?)
            .map(|i| {
                let device = list.Item(i)?;
                let raw = device.GetId()?;
                let id = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.as_ptr().cast()));
                Ok((id, device.Activate(CLSCTX_ALL, None)?))
            })
            .collect()
    }
}
