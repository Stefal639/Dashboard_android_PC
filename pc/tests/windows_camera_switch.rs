//! Prova su un Windows vero, da amministratore: le macchine di prova non hanno una
//! videocamera, quindi si spegne e si riaccende un dispositivo innocuo.
#![cfg(windows)]

use dashboard_pc::win::camera_switch::{cameras, covered, install, is_disabled, remove, switch};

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

    remove().unwrap();
    assert!(covered().is_empty());
}
