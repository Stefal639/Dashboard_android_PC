//! Prova su un Windows vero, con un finto lettore multimediale.
#![cfg(windows)]

use dashboard_pc::desktop::{Desktop, MediaCommand, Snapshot};
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::System::WinRT::{
    ISystemMediaTransportControlsInterop, RO_INIT_SINGLETHREADED, RoInitialize,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, MSG, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, Ref, Result, factory, w};

const COVER: &[u8] = include_bytes!("../icons/icon.png");

/// Un lettore che scrive i pulsanti premuti e li esegue.
fn player() -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("Lettore"), style, 0, 0, 200, 100, None, None, None, None,
        )?;
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = interop.GetForWindow(window)?;
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.ButtonPressed(&TypedEventHandler::new(
            move |controls: Ref<SystemMediaTransportControls>, event: Ref<Pressed>| {
                let button = event.ok()?.Button()?;
                println!("\n{}", if button == Button::Pause { "PAUSA" } else if button == Button::Next { "SUCCESSIVO" } else { "ALTRO" });
                if button == Button::Pause {
                    controls.ok()?.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
                }
                Ok(())
            },
        ))?;

        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(COVER)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let display = controls.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        display.MusicProperties()?.SetTitle(&HSTRING::from("Brano di prova"))?;
        display.MusicProperties()?.SetArtist(&HSTRING::from("Artista"))?;
        display.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
        display.Update()?;
        controls.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
        Ok(())
    }
}

fn wait(desktop: &WindowsDesktop, what: &str, check: impl Fn(&Snapshot) -> bool) {
    let state = desktop.snapshot();
    let start = Instant::now();
    while !check(&state.borrow()) {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", state.borrow());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Non è una prova: è il finto lettore, avviato da quella qui sotto. Come quelli
/// veri è un programma separato.
#[test]
#[ignore]
fn fake_player() {
    player().expect("finto lettore");
}

struct Player(Child);

impl Player {
    fn start(pressed: &Arc<Mutex<Vec<String>>>) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "fake_player", "--nocapture"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let pressed = pressed.clone();
        std::thread::spawn(move || output.lines().map_while(|l| l.ok()).for_each(|l| pressed.lock().unwrap().push(l)));
        Self(child)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

#[test]
fn shows_and_controls_the_current_track() {
    let pressed = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut current = Player::start(&pressed);
    let config = std::env::temp_dir().join("dashboard-prova-inesistente.json");
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(config).unwrap()));
    wait(&desktop, "brano non trovato", |s| {
        s.track.as_ref().is_some_and(|t| t.title == "Brano di prova" && t.artist == "Artista" && t.playing)
    });
    // Circa una volta su 40 Windows perde la copertina di un lettore e non la
    // consegna più, a nessuno: si riprova con una nuova pubblicazione.
    for _ in 0..2 {
        let start = Instant::now();
        while desktop.snapshot().borrow().cover.is_none() && start.elapsed() < Duration::from_secs(6) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if desktop.snapshot().borrow().cover.is_none() {
            println!("copertina persa da Windows: nuovo lettore");
            drop(current);
            wait(&desktop, "lettore ancora presente", |s| s.track.is_none());
            current = Player::start(&pressed);
        }
    }
    wait(&desktop, "copertina non trovata", |s| s.cover.is_some() && s.track.as_ref().is_some_and(|t| t.playing));
    let snapshot = desktop.snapshot().borrow().clone();
    // Windows può ricodificare l'immagine: basta che sia ancora un PNG o un JPEG.
    let cover = snapshot.cover.as_ref().unwrap();
    assert!(cover.starts_with("iVBORw0KGgo") || cover.starts_with("/9j/"), "{}", &cover[..40.min(cover.len())]);
    let track = snapshot.track.as_ref().unwrap();
    assert!(track.can_next && !track.can_previous);

    desktop.media(MediaCommand::Toggle).unwrap();
    wait(&desktop, "non in pausa", |s| s.track.as_ref().is_some_and(|t| !t.playing));
    desktop.media(MediaCommand::Next).unwrap();
    wait(&desktop, "pulsanti", |_| pressed.lock().unwrap().iter().any(|l| l == "SUCCESSIVO"));
    assert!(pressed.lock().unwrap().iter().any(|l| l == "PAUSA"));

    // Le macchine di prova possono non avere una scheda audio.
    let volume = desktop.snapshot().borrow().volume.clone();
    println!("volume: {volume:?}");
    if volume.is_some() {
        desktop.media(MediaCommand::Volume(37)).unwrap();
        wait(&desktop, "volume", |s| s.volume.as_ref().is_some_and(|v| v.level == 37 && !v.muted));
        desktop.media(MediaCommand::Mute(true)).unwrap();
        wait(&desktop, "muto", |s| s.volume.as_ref().is_some_and(|v| v.muted));
    }
}
