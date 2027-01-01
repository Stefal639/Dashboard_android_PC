//! Log minimale su file: il programma non ha una console.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();
const MAX_BYTES: u64 = 1_000_000;

pub fn init(path: &Path) {
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!too_big)
        .truncate(too_big)
        .open(path);
    if let Ok(file) = file {
        let _ = FILE.set(Mutex::new(file));
    }
}

pub fn write(message: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match FILE.get() {
        Some(file) => {
            let _ = writeln!(file.lock().unwrap(), "{secs} {message}");
        }
        None => eprintln!("{secs} {message}"),
    }
}

#[macro_export]
macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
