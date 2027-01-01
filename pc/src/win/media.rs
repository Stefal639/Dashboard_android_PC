//! Brano in riproduzione, volume generale e blocco di microfono e videocamera.
//!
//! Il brano arriva dai controlli multimediali di sistema, gli stessi dei tasti
//! play/pausa della tastiera: funziona con Spotify, browser, VLC e così via.

use super::Wake;
use super::capture::Blocker;
use crate::desktop::MediaCommand;
use crate::log;
use crate::protocol::{Capture, MediaInfo, VolumeInfo};
use crate::settings::Settings;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::{Buffer, DataReader, IRandomAccessStreamReference, InputStreamOptions};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{Error, Interface, Result};
use windows_future::{AsyncStatus, IAsyncInfo};

const POLL: Duration = Duration::from_millis(500);
/// Un lettore bloccato non deve fermare anche il controllo del volume.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);
const COMMAND_LIMIT: Duration = Duration::from_secs(4);
/// Spegnere la videocamera passa da Windows e può richiedere qualche secondo.
const CAMERA_LIMIT: Duration = Duration::from_secs(15);
/// Molti lettori pubblicano la copertina poco dopo il titolo.
const COVER_SETTLES: Duration = Duration::from_secs(4);
/// Se manca del tutto si insiste più a lungo: alcuni lettori la scaricano da Internet.
const COVER_ARRIVES: Duration = Duration::from_secs(60);
const MAX_COVER: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub track: Option<MediaInfo>,
    /// Immagine in base64.
    pub cover: Option<Arc<str>>,
    pub volume: Option<VolumeInfo>,
    pub capture: Capture,
}

type Request = (MediaCommand, mpsc::Sender<std::result::Result<(), String>>);

pub struct Media {
    requests: Mutex<mpsc::Sender<Request>>,
    /// Microfono e videocamera hanno un thread loro: spegnerla richiede qualche secondo.
    meeting: Mutex<mpsc::Sender<Request>>,
    state: Arc<Mutex<State>>,
    capture: Arc<Mutex<Capture>>,
}

impl Media {
    pub fn start(settings: Arc<Settings>, wake: Arc<Wake>) -> Self {
        let (requests, receiver) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let worker_wake = wake.clone();
        std::thread::Builder::new()
            .name("multimedia".into())
            .spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let worker = Worker {
                    state: shared,
                    wake: worker_wake,
                    sessions: None,
                    track_since: Instant::now(),
                    reported: false,
                };
                worker.run(receiver);
            })
            .expect("avvio del thread multimediale");
        let (meeting, receiver) = mpsc::channel();
        let capture = Arc::new(Mutex::new(Capture::default()));
        let shared = capture.clone();
        std::thread::Builder::new()
            .name("riunioni".into())
            .spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                watch_meeting(Blocker::new(settings), receiver, &shared, &wake);
            })
            .expect("avvio del thread delle riunioni");
        Self { requests: Mutex::new(requests), meeting: Mutex::new(meeting), state, capture }
    }

    pub fn state(&self) -> State {
        let capture = self.capture.lock().unwrap().clone();
        State { capture, ..self.state.lock().unwrap().clone() }
    }

    pub fn execute(&self, command: MediaCommand) -> std::result::Result<(), String> {
        const SLOW: &str = "Il lettore multimediale non risponde";
        let (reply, answer) = mpsc::channel();
        let (worker, limit) = match command {
            MediaCommand::BlockMicrophone(_) | MediaCommand::BlockCamera(_) => (&self.meeting, CAMERA_LIMIT),
            _ => (&self.requests, COMMAND_LIMIT),
        };
        worker.lock().unwrap().send((command, reply)).map_err(|_| SLOW)?;
        answer.recv_timeout(limit).map_err(|_| SLOW)?
    }
}

struct Worker {
    state: Arc<Mutex<State>>,
    wake: Arc<Wake>,
    sessions: Option<SessionManager>,
    /// Da quando è in riproduzione il brano attuale.
    track_since: Instant,
    reported: bool,
}

fn watch_meeting(mut blocker: Blocker, requests: mpsc::Receiver<Request>, shared: &Mutex<Capture>, wake: &Wake) {
    loop {
        let new = blocker.state();
        if *shared.lock().unwrap() != new {
            *shared.lock().unwrap() = new;
            wake.wake();
        }
        match requests.recv_timeout(POLL) {
            Ok((command, reply)) => {
                let _ = reply.send(match command {
                    MediaCommand::BlockMicrophone(blocked) => blocker.block_microphone(blocked),
                    MediaCommand::BlockCamera(blocked) => blocker.block_camera(blocked),
                    _ => Ok(()),
                });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl Worker {
    fn run(mut self, requests: mpsc::Receiver<Request>) {
        loop {
            self.update();
            match requests.recv_timeout(POLL) {
                Ok((command, reply)) => {
                    let _ = reply.send(self.execute(command));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn update(&mut self) {
        let old = self.state.lock().unwrap().clone();
        let mut new = State {
            volume: endpoint().and_then(|e| read_volume(&e)).ok(),
            ..Default::default()
        };
        if let Ok(Some(session)) = self.session() {
            match self.read_track(&session, &old) {
                Ok((track, cover)) => (new.track, new.cover) = (Some(track), cover),
                // Lettore occupato: si tiene quello che si sapeva.
                Err(e) if e.code() == E_ABORT => (new.track, new.cover) = (old.track.clone(), old.cover.clone()),
                Err(_) => {} // Chiuso proprio adesso.
            }
        }
        if new != old {
            *self.state.lock().unwrap() = new;
            self.wake.wake();
        }
    }

    /// Il lettore che riceverebbe i tasti multimediali della tastiera.
    fn session(&mut self) -> Result<Option<Session>> {
        if self.sessions.is_none() {
            let request = SessionManager::RequestAsync().and_then(|r| wait(&r, ANSWER_LIMIT).and_then(|()| r.GetResults()));
            if let Err(e) = &request
                && !self.reported
            {
                log!("controlli multimediali non disponibili: {e}");
                self.reported = true;
            }
            self.sessions = Some(request?);
        }
        // Senza lettori aperti la chiamata restituisce un errore "vuoto".
        Ok(self.sessions.as_ref().and_then(|s| s.GetCurrentSession().ok()))
    }

    fn read_track(&mut self, session: &Session, old: &State) -> Result<(MediaInfo, Option<Arc<str>>)> {
        let request = session.TryGetMediaPropertiesAsync()?;
        wait(&request, ANSWER_LIMIT)?;
        let properties = request.GetResults()?;
        let playback = session.GetPlaybackInfo()?;
        let controls = playback.Controls()?;
        let track = MediaInfo {
            title: properties.Title()?.to_string(),
            artist: properties.Artist()?.to_string(),
            playing: playback.PlaybackStatus()? == PlaybackStatus::Playing,
            can_previous: controls.IsPreviousEnabled()?,
            can_next: controls.IsNextEnabled()?,
        };
        let same = old.track.as_ref().is_some_and(|o| (&o.title, &o.artist) == (&track.title, &track.artist));
        if !same {
            self.track_since = Instant::now();
        }
        let limit = if old.cover.is_some() { COVER_SETTLES } else { COVER_ARRIVES };
        let cover = if same && self.track_since.elapsed() > limit {
            old.cover.clone()
        } else {
            let cover = properties.Thumbnail().and_then(|t| read_image(&t));
            if let Err(e) = &cover
                && !same
                && !e.code().is_ok()
            {
                log!("copertina non leggibile: {e}");
            }
            cover.ok()
        };
        Ok((track, cover))
    }

    fn execute(&mut self, command: MediaCommand) -> std::result::Result<(), String> {
        let result = match command {
            MediaCommand::Volume(level) => endpoint().and_then(|e| unsafe {
                e.SetMasterVolumeLevelScalar(f32::from(level.min(100)) / 100.0, std::ptr::null())?;
                // Muovere il cursore riattiva l'audio, come in Windows.
                e.SetMute(level == 0, std::ptr::null())
            }),
            MediaCommand::Mute(muted) => endpoint().and_then(|e| unsafe { e.SetMute(muted, std::ptr::null()) }),
            MediaCommand::BlockMicrophone(_) | MediaCommand::BlockCamera(_) => return Ok(()), // Vedi `watch_meeting`.
            MediaCommand::Previous | MediaCommand::Toggle | MediaCommand::Next => {
                let session = self.session().ok().flatten().ok_or("Nessun brano in riproduzione")?;
                let request = match command {
                    MediaCommand::Previous => session.TrySkipPreviousAsync(),
                    MediaCommand::Next => session.TrySkipNextAsync(),
                    _ => session.TryTogglePlayPauseAsync(),
                };
                match request.and_then(|r| wait(&r, ANSWER_LIMIT).and_then(|()| r.GetResults())) {
                    Ok(false) => return Err("Il lettore non ha accettato il comando".into()),
                    other => other.map(drop),
                }
            }
        };
        result.map_err(|e| format!("Comando multimediale non riuscito: {}", e.message()))
    }
}

/// Attende un'operazione di WinRT, ma non all'infinito (`E_ABORT`).
pub fn wait(operation: &impl Interface, limit: Duration) -> Result<()> {
    let info: IAsyncInfo = operation.cast()?;
    let start = Instant::now();
    while info.Status()? == AsyncStatus::Started {
        if start.elapsed() > limit {
            let _ = info.Cancel();
            return Err(Error::from(E_ABORT));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn read_image(reference: &IRandomAccessStreamReference) -> Result<Arc<str>> {
    use base64::Engine;
    let request = reference.OpenReadAsync()?;
    wait(&request, ANSWER_LIMIT)?;
    let stream = request.GetResults()?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_COVER {
        return Err(Error::empty());
    }
    let buffer = Buffer::Create(size as u32)?;
    let request = stream.ReadAsync(&buffer, size as u32, InputStreamOptions::None)?;
    wait(&request, ANSWER_LIMIT)?;
    let buffer = request.GetResults()?;
    let mut bytes = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut bytes)?;
    let _ = stream.Close();
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes).into())
}

/// Il dispositivo audio predefinito in questo momento (cambia, per esempio, con le cuffie).
fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}

fn read_volume(endpoint: &IAudioEndpointVolume) -> Result<VolumeInfo> {
    unsafe {
        let level = (endpoint.GetMasterVolumeLevelScalar()? * 100.0).round() as u8;
        Ok(VolumeInfo { level, muted: endpoint.GetMute()?.as_bool() })
    }
}
