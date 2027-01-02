//! Prova con un Chrome vero: legge le schede e passa da una all'altra.
#![cfg(windows)]

use dashboard_pc::desktop::{Action, Desktop, Snapshot};
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait<T>(desktop: &WindowsDesktop, what: &str, check: impl Fn(&Snapshot) -> Option<T>) -> T {
    let (state, start) = (desktop.snapshot(), Instant::now());
    loop {
        if let Some(found) = check(&state.borrow()) {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{what}: {:#?}", state.borrow().windows);
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn lists_and_switches_chrome_tabs() {
    let directory = std::env::temp_dir().join(format!("dashboard-schede-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    // La pagina contiene a sua volta delle "schede", che non vanno elencate.
    let pages = ["Scheda uno", "Scheda due è qui", "Scheda tre"].map(|title| {
        let page = directory.join(format!("{}.html", title.replace(' ', "-").replace('è', "e")));
        let inner = "<div role=tablist><div role=tab tabindex=0>Falsa</div></div>";
        std::fs::write(&page, format!("<meta charset=utf-8><title>{title}</title>{inner}")).unwrap();
        page
    });
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(directory.join("config.json")).unwrap()));
    let chrome = std::path::Path::new(&std::env::var("ProgramFiles").unwrap()).join(r"Google\Chrome\Application\chrome.exe");
    let mut process = Command::new(chrome)
        .args(["--no-first-run", "--no-default-browser-check"])
        .arg(format!("--user-data-dir={}", directory.join("profilo").display()))
        .args(pages)
        .spawn()
        .unwrap();
    let window = wait(&desktop, "Chrome", |s| s.windows.iter().find(|w| w.title.contains("Scheda uno")).cloned());
    assert_eq!(window.browser.as_deref(), Some("chrome.exe"));

    let titles = |expected: usize| {
        let start = Instant::now();
        loop {
            let timer = Instant::now();
            let tabs = desktop.tabs(window.id);
            println!("{tabs:?} in {:?}", timer.elapsed());
            let tabs = tabs.unwrap_or_default();
            if tabs.len() == 3 && tabs[expected].active && tabs.iter().filter(|t| t.active).count() == 1 {
                return tabs;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "schede");
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    let tabs = titles(0);
    let names: Vec<&str> = tabs.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(names, ["Scheda uno", "Scheda due è qui", "Scheda tre"]);

    desktop.select_tab(&tabs[1].id).unwrap();
    wait(&desktop, "seconda scheda", |s| s.windows.iter().find(|w| w.title.contains("Scheda due") && w.active).map(|_| ()));
    assert_eq!(titles(1)[1].id, tabs[1].id);

    // Anche con la finestra ridotta a icona.
    desktop.perform(Action::Minimize, window.id).unwrap();
    wait(&desktop, "ridotta a icona", |s| s.windows.iter().find(|w| w.id == window.id && w.minimized).map(|_| ()));
    titles(1);
    desktop.select_tab(&tabs[2].id).unwrap();
    wait(&desktop, "terza scheda", |s| s.windows.iter().find(|w| w.title.contains("Scheda tre") && w.active && !w.minimized).map(|_| ()));
    assert!(desktop.select_tab(&format!("{}/1.2.3", window.id)).is_err());
    let _ = process.kill();
}
