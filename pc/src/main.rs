#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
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
