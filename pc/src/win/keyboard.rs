//! Invio di scorciatoie da tastiera al programma in primo piano.

use crate::keys::{Chord, Key};
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VkKeyScanW,
};

pub fn send(chords: &[Chord]) -> Result<(), String> {
    for (i, chord) in chords.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(40));
        }
        let mut keys = chord.modifiers.clone();
        match chord.key {
            Key::Virtual(key) => keys.push(key),
            Key::Char(c) => {
                let mut buffer = [0u16; 2];
                let scan = unsafe { VkKeyScanW(c.encode_utf16(&mut buffer)[0]) };
                if scan == -1 {
                    return Err(format!("La tastiera in uso non ha il tasto «{c}»"));
                }
                // Il byte alto dice quali modificatori servono per quel carattere.
                for (bit, modifier) in [(1, 0x10), (2, 0x11), (4, 0x12)] {
                    if (scan >> 8) & bit != 0 && !keys.contains(&modifier) {
                        keys.push(modifier);
                    }
                }
                keys.push((scan & 0xFF) as u16);
            }
        }
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|&k| input(k, false))
            .chain(keys.iter().rev().map(|&k| input(k, true)))
            .collect();
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            return Err("Windows ha bloccato la scorciatoia: se il programma è aperto come amministratore, avvia così anche DashboardPC".into());
        }
    }
    Ok(())
}

fn input(key: u16, up: bool) -> INPUT {
    // Frecce, Ins, Canc, Home, Fine, Pag su/giù e tasto Windows.
    let extended = matches!(key, 0x21..=0x28 | 0x2D | 0x2E | 0x5B);
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                wScan: unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}
