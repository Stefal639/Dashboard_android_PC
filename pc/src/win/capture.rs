//! Uso di microfono e videocamera da parte delle app, e loro blocco.
//!
//! Windows annota nel registro chi li sta usando: è la fonte dell'icona che
//! compare vicino all'orologio. Il microfono si blocca silenziando i dispositivi;
//! la videocamera togliendo alle app il permesso, come in Impostazioni → Privacy.

use super::registry;
use crate::log;
use crate::protocol::{Capture, CaptureState};
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::core::Result;

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const CAMERA_STOPS_WITHIN: Duration = Duration::from_millis(2500);

pub struct Blocker {
    settings: Arc<Settings>,
    /// Microfoni visti durante il blocco; `true` se silenziati da noi.
    blocked_microphones: BTreeMap<String, bool>,
}

impl Blocker {
    pub fn new(settings: Arc<Settings>) -> Self {
        Self { settings, blocked_microphones: BTreeMap::new() }
    }

    /// Un dispositivo compare se un'app lo usa. Resta finché è bloccato: molte
    /// app lo rilasciano quando è spento, e serve poterlo riattivare.
    pub fn state(&mut self) -> Capture {
        let in_use = is_in_use("microphone");
        let microphone = (in_use || !self.blocked_microphones.is_empty())
            .then(|| CaptureState { in_use, blocked: self.microphones_blocked().unwrap_or(false) })
            .filter(|s| s.in_use || s.blocked);

        let in_use = is_in_use("webcam");
        let blocked = self.camera_blocked();
        let camera = (in_use || blocked).then_some(CaptureState { in_use, blocked });
        Capture { microphone, camera }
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

    pub fn block_camera(&self, blocked: bool) -> std::result::Result<(), String> {
        let error = |e: windows::core::Error| format!("Videocamera: {}", e.message());
        if !blocked {
            for key in self.settings.blocked_camera_keys() {
                registry::set_string(&key, "Value", "Allow").map_err(error)?;
            }
            self.remember_camera_keys(Vec::new());
            return Ok(());
        }
        // La prima riguarda tutte le app, la seconda quelle classiche.
        let keys: Vec<String> = [format!(r"{STORE}\webcam"), format!(r"{STORE}\webcam\NonPackaged")]
            .into_iter()
            .filter(|k| registry::string(k, "Value").as_deref() != Some("Deny"))
            .collect();
        // Si annotano prima di cambiarle: dopo un'interruzione si può sempre sbloccare.
        self.settings.set_blocked_camera_keys(keys.clone()).map_err(|e| format!("{e:#}"))?;
        for key in &keys {
            registry::set_string(key, "Value", "Deny").map_err(error)?;
        }
        // Non tutte le app perdono una videocamera già accesa: meglio dirlo.
        let start = Instant::now();
        while is_in_use("webcam") {
            if start.elapsed() > CAMERA_STOPS_WITHIN {
                return Err("Attenzione: l'app sta ancora usando la videocamera. Spegnila dall'app.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn remember_camera_keys(&self, keys: Vec<String>) {
        if let Err(e) = self.settings.set_blocked_camera_keys(keys) {
            log!("blocco della videocamera: {e:#}");
        }
    }
}

fn is_in_use(device: &str) -> bool {
    let store = format!(r"{STORE}\{device}");
    let classic = format!(r"{store}\NonPackaged");
    // Dopo uno spegnimento improvviso restano voci mai chiuse: si ignorano.
    let boot = unsafe {
        let now = GetSystemTimeAsFileTime();
        let now = (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime);
        now.saturating_sub(GetTickCount64() * 10_000)
    };
    [store, classic].iter().any(|parent| {
        registry::subkeys(parent).iter().any(|app| {
            let app = format!(r"{parent}\{app}");
            registry::qword(&app, "LastUsedTimeStop") == Some(0)
                && registry::qword(&app, "LastUsedTimeStart").is_some_and(|start| start > boot)
        })
    })
}

/// I microfoni attivi, con il loro identificativo.
fn microphones() -> Result<Vec<(String, IAudioEndpointVolume)>> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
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
