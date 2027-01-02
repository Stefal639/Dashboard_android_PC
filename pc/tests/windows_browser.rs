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

/// Come Meet: usa la videocamera, poi resta in ascolto dei cambiamenti.
const LISTENER: &str = r#"<meta charset=utf-8><title>attesa</title><script>
navigator.mediaDevices.ondevicechange = () => {};
navigator.mediaDevices.getUserMedia({ video: true }).then((stream) => {
  stream.getTracks()[0].stop();
  document.title = "PRONTA";
});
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
    if result.is_err() {
        print_window_classes();
    }
    let _ = process.kill();
    assert_eq!(result, Ok(()));
    wait_processes(false);

    // Chi ha un elenco vecchio deve rileggerlo quando la videocamera torna.
    let page = directory.join("ascolto.html");
    std::fs::write(&page, LISTENER).unwrap();
    let mut process = start(&directory, "ascolto", &page);
    let result = wait("PRONTA");
    browser::release_camera();
    wait_processes(false);
    std::thread::sleep(Duration::from_secs(3));
    let quiet = browser::capture_processes().is_empty();
    let announced = browser::announce_camera();
    println!("browser avvisati: {announced}, prima fermi: {quiet}");
    if announced == 0 {
        print_window_classes();
    }
    let again = (0..80).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !browser::capture_processes().is_empty()
    });
    let _ = process.kill();
    assert_eq!((result, quiet, announced, again), (Ok(()), true, 1, true));
}

/// Se Chrome cambia il nome della finestra che ascolta, qui si vede quello nuovo.
fn print_window_classes() {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW};
    unsafe extern "system" fn print(window: HWND, _: LPARAM) -> windows::core::BOOL {
        let mut class = [0u16; 128];
        let length = unsafe { GetClassNameW(window, &mut class) } as usize;
        println!("finestra: {}", String::from_utf16_lossy(&class[..length]));
        true.into()
    }
    let _ = unsafe { EnumWindows(Some(print), LPARAM(0)) };
}

fn wait_processes(present: bool) {
    let start = Instant::now();
    while browser::capture_processes().is_empty() == present {
        assert!(start.elapsed() < Duration::from_secs(10), "processi della videocamera: {:?}", browser::capture_processes());
        std::thread::sleep(Duration::from_millis(100));
    }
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
