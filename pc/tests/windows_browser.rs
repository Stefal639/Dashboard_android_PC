//! Prova con un Chrome vero e una videocamera finta: la pagina deve perderla e restare aperta.
#![cfg(windows)]

use dashboard_pc::desktop::Desktop;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::{WindowsDesktop, browser};
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Come Meet: quando perde la videocamera prova subito a riaprirla, poi attende che
/// l'elenco cambi. Non riprova di continuo.
const PAGE: &str = r#"<meta charset=utf-8><title>attesa</title><video autoplay></video><script>
let live = false, times = 0;
const notes = [];
const start = (why) => navigator.mediaDevices.getUserMedia({ video: true }).then((stream) => {
  if (live) return stream.getTracks()[0].stop();
  live = true;
  const video = document.querySelector("video");
  video.srcObject = stream;
  document.title = "VIDEO " + times++ + " ACCESO " + why + " " + notes.join(",");
  stream.getTracks()[0].onended = () => {
    live = false;
    document.title = "VIDEO " + times + " FINITO";
    for (const delay of [0, 300, 1200, 2500]) setTimeout(() => live || start("da solo"), delay);
  };
}, (e) => notes.push(e.name));
navigator.mediaDevices.ondevicechange = () => live || start("elenco");
start("inizio");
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
    let on = |times: usize| wait(&format!("VIDEO {times} ACCESO"));
    let result = on(0).and_then(|()| {
        for times in 1..=5 {
            browser::hide_camera();
            wait(&format!("VIDEO {times} FINITO"))?;
            // Finché è bloccata la pagina non deve riuscire a riaprirla, nemmeno per un attimo:
            // il conteggio nel titolo aumenterebbe.
            std::thread::sleep(Duration::from_secs(4));
            wait(&format!("VIDEO {times} FINITO"))?;
            browser::return_camera();
            on(times)?;
            std::thread::sleep(Duration::from_secs(5));
        }
        // Un blocco subito dopo lo sblocco ha l'ultima parola.
        let returning = std::thread::spawn(browser::return_camera);
        std::thread::sleep(Duration::from_millis(2000));
        browser::hide_camera();
        returning.join().unwrap();
        std::thread::sleep(Duration::from_secs(9));
        let titles: Vec<String> = desktop.snapshot().borrow().windows.iter().map(|w| w.title.clone()).collect();
        if titles.iter().any(|t| t.contains("FINITO")) { Ok(()) } else { Err(format!("dopo il blocco: {titles:?}")) }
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
