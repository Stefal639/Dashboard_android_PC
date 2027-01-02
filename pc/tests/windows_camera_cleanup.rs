//! Prova su un Windows vero, da amministratore: si ricrea quello che lasciava il blocco della
//! videocamera delle versioni precedenti, su un dispositivo innocuo, e si controlla che sparisca.
#![cfg(windows)]

use dashboard_pc::settings::Settings;
use dashboard_pc::win::camera_cleanup::{is_disabled, needed, remove, restore, service_disabled};
use std::process::Command;
use std::time::{Duration, Instant};

const WEBCAM: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";

fn run(program: &str, arguments: &[&str]) -> String {
    let output = Command::new(program).args(arguments).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    println!("{program} {arguments:?}: {} {text}", output.status);
    text
}

fn create_task(name: &str, commands: &[(&str, String)]) {
    let actions: String = commands
        .iter()
        .map(|(program, arguments)| {
            format!(r"<Exec><Command>C:\Windows\System32\{program}.exe</Command><Arguments>{arguments}</Arguments></Exec>")
        })
        .collect();
    let xml = format!(
        r#"<?xml version="1.0"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><Principals><Principal id="a"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries></Settings><Actions Context="a">{actions}</Actions></Task>"#
    );
    let file = std::env::temp_dir().join(format!("dashboard-task-{}.xml", std::process::id()));
    std::fs::write(&file, xml).unwrap();
    run("schtasks", &["/create", "/f", "/tn", &format!(r"DashboardPC\{name}"), "/xml", &file.display().to_string()]);
    let _ = std::fs::remove_file(file);
}

fn permission() -> String {
    run("reg", &["query", &format!(r"HKCU\{WEBCAM}"), "/v", "Value"])
}

#[test]
fn removes_what_the_camera_block_left() {
    let harmless = [r"ROOT\NDISVIRTUALBUS\0000", r"ROOT\VDRVROOT\0000", r"ROOT\UMBUS\0000"];
    let device = harmless.into_iter().find(|d| is_disabled(d) == Some(false)).expect("nessun dispositivo di prova");
    assert!(!needed());
    create_task("Spegni videocamera", &[("pnputil", format!("/disable-device \"{device}\""))]);
    create_task(
        "Accendi videocamera",
        &[("sc", "config FrameServer start= demand".into()), ("pnputil", format!("/enable-device \"{device}\""))],
    );
    assert!(needed());
    run("sc", &["config", "FrameServer", "start=", "disabled"]);
    run("pnputil", &["/disable-device", device]);
    run("reg", &["add", &format!(r"HKCU\{WEBCAM}"), "/v", "Value", "/d", "Deny", "/f"]);
    assert!(service_disabled() && is_disabled(device) == Some(true) && permission().contains("Deny"));

    let config = std::env::temp_dir().join(format!("dashboard-cleanup-{}.json", std::process::id()));
    // Negato dall'utente nelle impostazioni di Windows: non si tocca.
    restore(&Settings::load(config.clone()).unwrap());
    assert!(permission().contains("Deny"));

    std::fs::write(&config, format!(r#"{{"blocked_camera_keys":[{WEBCAM:?}]}}"#)).unwrap();
    let settings = Settings::load(config.clone()).unwrap();
    restore(&settings);
    assert!(permission().contains("Allow"));
    assert!(settings.blocked_camera_keys().is_empty());
    let start = Instant::now();
    while service_disabled() || is_disabled(device) == Some(true) {
        assert!(start.elapsed() < Duration::from_secs(20), "non riaccesa");
        std::thread::sleep(Duration::from_millis(100));
    }

    // Anche se l'attività non fosse partita, chi toglie i resti riaccende tutto.
    run("sc", &["config", "FrameServer", "start=", "disabled"]);
    run("pnputil", &["/disable-device", device]);
    remove().unwrap();
    assert!(!needed() && !service_disabled());
    assert_eq!(is_disabled(device), Some(false));
    let _ = std::fs::remove_file(config);
}
