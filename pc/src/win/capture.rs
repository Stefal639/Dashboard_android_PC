//! Uso del microfono da parte delle app, e suo blocco.
//!
//! È in uso se un programma ha una registrazione attiva. Le versioni meno recenti di Windows
//! lo annotano anche nel registro, che si controlla in più. Si blocca silenziando i dispositivi.

use super::identity::process_name;
use super::registry;
use crate::log;
use crate::protocol::{Capture, CaptureState};
use std::collections::{BTreeMap, BTreeSet};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceCollection,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::core::{Interface, Result};

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Default)]
pub struct Blocker {
    /// Microfoni visti durante il blocco; `true` se silenziati da noi.
    blocked_microphones: BTreeMap<String, bool>,
    /// Ultimi utilizzatori annotati nel log.
    reported: BTreeSet<String>,
}

impl Blocker {
    /// Il microfono compare se un'app lo usa. Resta finché è bloccato: molte
    /// app lo rilasciano quando è spento, e serve poterlo riattivare.
    pub fn state(&mut self) -> Capture {
        let users = microphone_users().unwrap_or_default();
        let in_use = !users.is_empty();
        self.report(users);
        let microphone = (in_use || !self.blocked_microphones.is_empty())
            .then(|| CaptureState { in_use, blocked: self.microphones_blocked().unwrap_or(false) })
            .filter(|s| s.in_use || s.blocked);
        Capture { microphone }
    }

    /// Se il rilevamento sbaglia, dal log si capisce quale programma c'entra.
    fn report(&mut self, users: BTreeSet<String>) {
        if self.reported != users {
            let names: Vec<&str> = users.iter().map(String::as_str).collect();
            log!("microfono in uso da: {}", if names.is_empty() { "nessuno".into() } else { names.join(", ") });
            self.reported = users;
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
