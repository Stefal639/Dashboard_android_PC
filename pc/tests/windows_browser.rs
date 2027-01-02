//! Prova con un Chrome vero e una videocamera finta: la pagina deve perderla e restare aperta.
#![cfg(windows)]

use dashboard_pc::desktop::Desktop;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::{WindowsDesktop, browser};
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PAGE: &str = r#"<meta charset=utf-8><title>attesa</title><video autoplay></video><script>
const attempts = [];
const start = (on, off) => navigator.mediaDevices.getUserMedia({ video: true }).then((stream) => {
  const video = document.querySelector("video");
  video.srcObject = stream;
  video.onplaying = () => (document.title = on + " " + attempts.join(","));
  stream.getTracks()[0].onended = () => {
    document.title = off;
    setTimeout(() => start("VIDEO RIPRESO", "VIDEO FINITO"), 2000);
  };
}, async (e) => {
  const devices = await navigator.mediaDevices.enumerateDevices();
  const cameras = devices.filter((d) => d.kind == "videoinput").length;
  // Come chi preme di nuovo il pulsante della videocamera nella chiamata.
  attempts.push(Math.round(performance.now() / 1000) + "s " + e.name + " " + cameras);
  document.title = "ERRORE " + attempts.join(",");
  setTimeout(() => start(on, off), 2000);
});
start("VIDEO ACCESO", "VIDEO FINITO");
</script>"#;

#[test]
fn takes_the_camera_from_chrome_and_gives_it_back() {
    let directory = std::env::temp_dir().join(format!("dashboard-browser-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let page = directory.join("prova.html");
    std::fs::write(&page, PAGE).unwrap();
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(directory.join("config.json")).unwrap()));
    let mut process = start(&directory, "profilo", &page);
    let wait = |title: &str| {
        let (state, start) = (desktop.snapshot(), Instant::now());
        loop {
            let titles: Vec<String> = state.borrow().windows.iter().map(|w| w.title.clone()).collect();
            if titles.iter().any(|t| t.contains(title)) {
                println!("{titles:?}");
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err(format!("{title}: {titles:?}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let result = wait("VIDEO ACCESO").and_then(|()| {
        // Più volte: Chrome perde l'elenco delle videocamere solo in alcuni casi.
        for _ in 0..3 {
            if browser::release_camera() != 1 {
                return Err("nessun processo terminato".to_owned());
            }
            wait("VIDEO FINITO")?;
            std::thread::sleep(Duration::from_secs(3));
            browser::return_camera();
            wait("VIDEO RIPRESO")?;
        }
        Ok(())
    });
    let classes: std::collections::BTreeSet<String> = browser::listeners().into_iter().map(|w| w.2).collect();
    println!("finestre che ricevono l'avviso: {classes:?}");
    let _ = process.kill();
    assert_eq!(result, Ok(()));
}

fn start(directory: &Path, profile: &str, page: &Path) -> Child {
    let chrome = Path::new(&std::env::var("ProgramFiles").unwrap()).join(r"Google\Chrome\Application\chrome.exe");
    Command::new(chrome)
        .args(["--no-first-run", "--no-default-browser-check", "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"])
        .arg(format!("--user-data-dir={}", directory.join(profile).display()))
        .arg(page)
        .spawn()
        .unwrap()
}
