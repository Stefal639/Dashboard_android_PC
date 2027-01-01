//! Prova con un Chrome vero e una videocamera finta: la pagina deve perderla e restare aperta.
#![cfg(windows)]

use dashboard_pc::desktop::Desktop;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::{WindowsDesktop, browser};
use std::process::Command;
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
fn takes_the_camera_from_chrome() {
    let directory = std::env::temp_dir().join(format!("dashboard-browser-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let page = directory.join("prova.html");
    std::fs::write(&page, PAGE).unwrap();
    let desktop = WindowsDesktop::start(Arc::new(Settings::load(directory.join("config.json")).unwrap()));
    let chrome = std::path::Path::new(&std::env::var("ProgramFiles").unwrap()).join(r"Google\Chrome\Application\chrome.exe");
    let mut process = Command::new(chrome)
        .args(["--no-first-run", "--no-default-browser-check", "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"])
        .arg(format!("--user-data-dir={}", directory.join("profilo").display()))
        .arg(&page)
        .spawn()
        .unwrap();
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
        let released = browser::release_camera();
        println!("processi terminati: {released}");
        wait("VIDEO FINITO")?;
        // Riaccesa la videocamera, la stessa pagina deve poterla usare di nuovo.
        wait("VIDEO RIPRESO").map(|()| released)
    });
    let _ = process.kill();
    assert_eq!(result, Ok(1));
}
