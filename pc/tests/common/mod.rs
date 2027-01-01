//! DashboardPC di solito gira senza privilegi, le prove invece come amministratore.

use std::time::{Duration, Instant};

fn answer(test: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("dashboard-{test}.txt"))
}

/// Esegue una prova `#[ignore]` di questo stesso file come utente comune, e ne riceve l'esito.
pub fn run_as_ordinary_user(test: &str) -> String {
    let path = answer(test);
    let _ = std::fs::remove_file(&path);
    let program = std::env::current_exe().unwrap();
    let command = format!("\"{}\" --ignored --exact {test}", program.display());
    let output = std::process::Command::new("runas").args(["/trustlevel:0x20000", &command]).output().unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    let start = Instant::now();
    loop {
        match std::fs::read_to_string(&path) {
            Ok(text) if text.ends_with('.') => {
                println!("senza privilegi: {text}");
                return text;
            }
            _ => assert!(start.elapsed().as_secs() < 60, "nessuna risposta senza privilegi"),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Da chiamare alla fine di quella prova.
pub fn report(test: &str, text: &str) {
    std::fs::write(answer(test), format!("{text}.")).unwrap();
}
