//! Prova su un Windows vero, da amministratore: le macchine di prova non hanno una
//! videocamera, quindi si spegne e si riaccende un dispositivo innocuo.
#![cfg(windows)]

use dashboard_pc::win::camera_switch::{cameras, covered, describe, install, is_disabled, remove, switch};

const ANSWER: &str = "dashboard-videocamera.txt";

/// Avviata dalla prova qui sotto senza i privilegi di amministratore.
#[test]
#[ignore]
fn switches_as_ordinary_user() {
    let devices = covered();
    let installed = install(&devices).is_ok();
    let off = switch(true);
    let disabled = is_disabled(&devices[0]);
    let on = switch(false);
    let text = format!("installa={installed} covered={} spegni={off:?} spenta={disabled:?} accendi={on:?}; {}.", devices.len(), describe(&devices));
    std::fs::write(std::env::temp_dir().join(ANSWER), text).unwrap();
}

#[test]
fn switches_a_device_off_and_on() {
    println!("videocamere: {:?}", cameras());
    let harmless = [r"ROOT\NDISVIRTUALBUS\0000", r"ROOT\VDRVROOT\0000", r"ROOT\UMBUS\0000"];
    let device = harmless.into_iter().find(|d| is_disabled(d) == Some(false)).expect("nessun dispositivo di prova");
    println!("dispositivo: {device}");

    assert!(covered().is_empty());
    install(&[device.to_owned(), r"USB\VID_0000&PID_0000&MI_00\FINTA&1".to_owned()]).unwrap();
    assert_eq!(covered(), [device, r"USB\VID_0000&PID_0000&MI_00\FINTA&1"]);

    switch(true).unwrap();
    assert_eq!(is_disabled(device), Some(true));
    switch(false).unwrap();
    assert_eq!(is_disabled(device), Some(false));

    // Il programma di solito non gira come amministratore: deve bastare l'autorizzazione.
    let answer = std::env::temp_dir().join(ANSWER);
    let _ = std::fs::remove_file(&answer);
    let program = std::env::current_exe().unwrap();
    let command = format!("\"{}\" --ignored --exact switches_as_ordinary_user", program.display());
    let output = std::process::Command::new("runas").args(["/trustlevel:0x20000", &command]).output().unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    let start = std::time::Instant::now();
    let text = loop {
        match std::fs::read_to_string(&answer) {
            Ok(text) if text.ends_with('.') => break text,
            _ => assert!(start.elapsed().as_secs() < 45, "nessuna risposta senza privilegi"),
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    println!("{text}");
    assert!(text.contains("installa=false covered=2 spegni=Ok(()) spenta=Some(true) accendi=Ok(())"), "{text}");

    remove().unwrap();
    assert!(covered().is_empty());
}
