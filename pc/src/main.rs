#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    // Aperto come amministratore solo per un'operazione chiesta dalle opzioni.
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    use dashboard_pc::win::{camera_cleanup, elevation, unlock};
    if let Some(code) = camera_cleanup::run_as_admin(&arguments).or_else(|| unlock::run_as_admin(&arguments)) {
        std::process::exit(code);
    }
    if elevation::restart_as_user(&arguments) {
        return;
    }
    if let Err(e) = app::run() {
        fail(&e);
    }
}

/// Il programma non ha una console: l'errore va mostrato in una finestra.
#[cfg(windows)]
fn fail(e: &anyhow::Error) -> ! {
    dashboard_pc::log!("errore fatale: {e:#}");
    app::message_box(&format!("{e:#}"), true);
    std::process::exit(1);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("DashboardPC funziona solo su Windows.");
    std::process::exit(1);
}
