//! Prova su un Windows vero, da amministratore: le macchine di prova non hanno una
//! videocamera, quindi si spegne e si riaccende un dispositivo innocuo.
#![cfg(windows)]

use dashboard_pc::win::camera_switch::{cameras, covered, describe, install, is_disabled, remove, service_disabled, switch};

mod common;

/// Avviata dalla prova qui sotto senza i privilegi di amministratore.
#[test]
#[ignore]
fn switches_as_ordinary_user() {
    let devices = covered();
    let installed = install(&devices).is_ok();
    let off = switch(true);
    let stopped = service_disabled();
    let (disabled, service) = (is_disabled(&devices[0]), describe(&devices));
    let on = switch(false);
    let text = format!("installa={installed} covered={} spegni={off:?} spenta={disabled:?} accendi={on:?}; servizio fermo={stopped} poi={}; {service}; {}", devices.len(), service_disabled(), describe(&devices));
    common::report("switches_as_ordinary_user", &text);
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
    let sc = |arguments: &[&str]| {
        let output = std::process::Command::new("sc").args(arguments).output().unwrap();
        println!("{}", String::from_utf8_lossy(&output.stdout));
        output.status.success()
    };
    println!("servizio avviato: {}", sc(&["start", "FrameServer"]));
    std::thread::sleep(std::time::Duration::from_secs(2));
    sc(&["query", "FrameServer"]);
    let text = common::run_as_ordinary_user("switches_as_ordinary_user");
    // Avviato prima dalla prova, per vederlo fermare davvero.
    assert!(text.contains("servizio fermo=true poi=false"), "{text}");
    assert!(text.contains("installa=false covered=2 spegni=Ok(()) spenta=Some(true) accendi=Ok(())"), "{text}");

    remove().unwrap();
    assert!(covered().is_empty());
}
