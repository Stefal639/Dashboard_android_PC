#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod tray;

#[cfg(windows)]
fn main() {
    if let Err(e) = tray::run() {
        dashboard_pc::log!("errore fatale: {e:#}");
        tray::message_box(&format!("{e:#}"), true);
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("DashboardPC funziona solo su Windows.");
    std::process::exit(1);
}
