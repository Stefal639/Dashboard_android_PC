//! Prova su un Windows vero: un'app finta risulta usare la videocamera.
#![cfg(windows)]

use dashboard_pc::desktop::{Desktop, MediaCommand, Snapshot};
use dashboard_pc::protocol::CaptureState;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const WEBCAM: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";

fn reg(arguments: &[&str]) -> String {
    let output = Command::new("reg").args(arguments).output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Adesso, nel formato di Windows: unità da 100 ns dal 1601.
fn now() -> String {
    let unix = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    ((unix + 11_644_473_600) * 10_000_000).to_string()
}

fn set_usage(start: &str, stop: &str) {
    let app = format!(r"{WEBCAM}\NonPackaged\C:#Prova#riunione.exe");
    for (name, value) in [("LastUsedTimeStart", start), ("LastUsedTimeStop", stop)] {
        reg(&["add", &app, "/v", name, "/t", "REG_QWORD", "/d", value, "/f"]);
    }
}

fn denied() -> bool {
    reg(&["query", &format!(r"{WEBCAM}\NonPackaged"), "/v", "Value"]).contains("Deny")
}

fn wait(desktop: &WindowsDesktop, what: &str, check: impl Fn(&Snapshot) -> bool) {
    let state = desktop.snapshot();
    let start = Instant::now();
    while !check(&state.borrow()) {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", state.borrow().capture);
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn detects_and_blocks_the_camera() {
    let config = std::env::temp_dir().join(format!("dashboard-capture-{}.json", std::process::id()));
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(config.clone()).unwrap()));
    let camera = |in_use, blocked| move |s: &Snapshot| s.capture.camera == Some(CaptureState { in_use, blocked });

    // Una voce rimasta aperta da prima dell'avvio di Windows non conta.
    set_usage("1000", "0");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(desktop.snapshot().borrow().capture.camera, None);

    set_usage(&now(), "0");
    wait(&desktop, "uso non rilevato", camera(true, false));

    // L'app finta non molla la videocamera: l'utente va avvisato.
    let error = desktop.media(MediaCommand::BlockCamera(true)).unwrap_err();
    assert!(error.contains("ancora usando la videocamera"), "{error}");
    assert!(denied());
    wait(&desktop, "blocco", camera(true, true));

    // Spenta ma bloccata: il pulsante resta, per poterla sbloccare.
    set_usage(&now(), &now());
    wait(&desktop, "spenta", camera(false, true));
    desktop.media(MediaCommand::BlockCamera(false)).unwrap();
    assert!(!denied());
    // Il pulsante resta per un po', finché l'app non la riprende.
    wait(&desktop, "fine", camera(false, false));

    // Bloccata due volte di fila: un solo sblocco deve ridare il permesso.
    let _ = desktop.media(MediaCommand::BlockCamera(true));
    let _ = desktop.media(MediaCommand::BlockCamera(true));
    assert!(denied());
    desktop.media(MediaCommand::BlockCamera(false)).unwrap();
    assert!(!denied());
    let _ = std::fs::remove_file(config);
}
