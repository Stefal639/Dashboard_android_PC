//! Prova su un Windows vero, con un finto lettore multimediale.
#![cfg(windows)]

use dashboard_pc::desktop::{Desktop, MediaCommand, Snapshot};
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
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
    CreateWindowExW, DispatchMessageW, GetMessageW, MSG, SetTimer, WM_TIMER, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, Ref, Result, factory, w};

const COVER: &[u8] = include_bytes!("../icons/icon.png");

/// Un lettore che annota i pulsanti premuti e li esegue.
fn player(pressed: Arc<Mutex<Vec<Button>>>) -> Result<()> {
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
                pressed.lock().unwrap().push(button);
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
        if std::env::var_os("RIPETI").is_some() {
            SetTimer(None, 0, 2000, None);
        }
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if message.message == WM_TIMER {
                display.Update()?;
            }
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

#[test]
fn shows_and_controls_the_current_track() {
    let pressed = Arc::new(Mutex::new(Vec::new()));
    let seen = pressed.clone();
    std::thread::spawn(move || player(seen).expect("finto lettore"));

    let config = std::env::temp_dir().join("dashboard-prova-inesistente.json");
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(config).unwrap()));
    wait(&desktop, "brano non trovato", |s| {
        s.track.as_ref().is_some_and(|t| t.title == "Brano di prova" && t.artist == "Artista" && t.playing)
    });
    wait(&desktop, "copertina non trovata", |s| s.cover.is_some());
    let snapshot = desktop.snapshot().borrow().clone();
    // Windows può ricodificare l'immagine: basta che sia ancora un PNG o un JPEG.
    let cover = snapshot.cover.as_ref().unwrap();
    assert!(cover.starts_with("iVBORw0KGgo") || cover.starts_with("/9j/"), "{}", &cover[..40.min(cover.len())]);
    let track = snapshot.track.as_ref().unwrap();
    assert!(track.can_next && !track.can_previous);

    desktop.media(MediaCommand::Toggle).unwrap();
    wait(&desktop, "non in pausa", |s| s.track.as_ref().is_some_and(|t| !t.playing));
    desktop.media(MediaCommand::Next).unwrap();
    wait(&desktop, "pulsanti", |_| pressed.lock().unwrap().contains(&Button::Next));
    assert!(pressed.lock().unwrap().contains(&Button::Pause));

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
