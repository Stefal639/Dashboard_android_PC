//! Prova su un Windows vero: apre il Blocco note e lo comanda.
#![cfg(windows)]

use dashboard_pc::desktop::{Action, Desktop, Snapshot};
use dashboard_pc::protocol::WindowInfo;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait<T>(desktop: &WindowsDesktop, what: &str, check: impl Fn(&Snapshot) -> Option<T>) -> T {
    let state = desktop.snapshot();
    let start = Instant::now();
    loop {
        if let Some(found) = check(&state.borrow()) {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:#?}", state.borrow());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn controls_a_real_window() {
    // Il file non esiste: impostazioni vuote.
    let config = std::env::temp_dir().join("dashboard-prova-inesistente.json");
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(config).unwrap()));
    let file = std::env::temp_dir().join(format!("dashboard-prova-{}.txt", std::process::id()));
    std::fs::write(&file, "prova").unwrap();
    let name = file.file_stem().unwrap().to_str().unwrap().to_owned();
    let mut child = Command::new("notepad.exe").arg(&file).spawn().unwrap();
    let find = |s: &Snapshot| s.windows.iter().find(|w| w.title.contains(&name)).cloned();
    let when = |check: fn(&WindowInfo) -> bool| move |s: &Snapshot| find(s).filter(|w| check(w));

    let window = wait(&desktop, "finestra non trovata", &find);
    assert!(!window.app.is_empty());
    let icon = window.icon.expect("icona mancante");
    assert!(desktop.icons().get(&icon).unwrap().len() > 400, "icona troppo piccola: segnaposto?");

    desktop.perform(Action::Minimize, window.id).unwrap();
    wait(&desktop, "non minimizzata", when(|w| w.minimized));
    desktop.perform(Action::Activate, window.id).unwrap();
    wait(&desktop, "non attivata", when(|w| w.active && !w.minimized));

    desktop.show_desktop().unwrap();
    wait(&desktop, "desktop non mostrato", |s| (!s.windows.is_empty() && s.windows.iter().all(|w| w.minimized)).then_some(()));
    desktop.show_desktop().unwrap();
    wait(&desktop, "finestre non riportate", when(|w| !w.minimized));

    desktop.perform(Action::Close, window.id).unwrap();
    wait(&desktop, "non chiusa", |s| find(s).is_none().then_some(()));

    let _ = child.kill();
    let _ = std::fs::remove_file(file);
}
