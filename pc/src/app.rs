//! Avvio dei componenti, icona vicino all'orologio e finestra di configurazione.

use anyhow::{Context, Result};
use base64::Engine;
use dashboard_pc::adb::{self, UsbStatus};
use dashboard_pc::calendar::{CalendarStatus, Calendars};
use dashboard_pc::pairing::Pairing;
use dashboard_pc::panel::{self, Command, INVENTOR_EXE, Profile};
use dashboard_pc::server::Server;
use dashboard_pc::settings::{Favorite, Settings};
use dashboard_pc::win::{Program, WindowsDesktop, autostart, camera_switch, http, unlock};
use dashboard_pc::win::start_menu::{self, StartApp};
use dashboard_pc::{PORT, log, wifi};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
};
use windows::core::{HSTRING, w};

const SETTINGS_WINDOW: &str = "settings";

struct Backend {
    server: Arc<Server<WindowsDesktop>>,
    usb: Arc<watch::Sender<UsbStatus>>,
    _runtime: Runtime,
}

impl Backend {
    fn status(&self) -> String {
        describe(self.connected(), &self.usb.borrow())
    }

    fn connected(&self) -> bool {
        self.server.connected.load(Ordering::Relaxed) > 0
    }
}

pub fn run() -> Result<()> {
    tauri::Builder::default()
        // Avviare di nuovo il programma apre la configurazione di quello già attivo.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_settings(app)))
        .invoke_handler(tauri::generate_handler![
            get_state,
            list_apps,
            app_icon,
            set_favorites,
            get_profiles,
            set_profiles,
            new_profile,
            open_programs,
            inventor_commands,
            set_autostart,
            set_wifi,
            set_camera_switch,
            set_unlock,
            show_log,
            get_calendars,
            add_calendar,
            remove_calendar,
            forget_devices,
        ])
        .setup(|app| {
            if let Err(e) = setup(app.handle()) {
                crate::fail(&e);
            }
            Ok(())
        })
        .build(tauri::generate_context!())?
        .run(|_, event| {
            // Chiudere la finestra di configurazione non deve chiudere il programma.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
    Ok(())
}

fn setup(app: &AppHandle) -> Result<()> {
    let dir = data_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creazione di {}", dir.display()))?;
    log::init(&log_path()?);
    log!("avvio, versione {}", env!("CARGO_PKG_VERSION"));
    std::thread::spawn(|| {
        unlock::log_state();
        if let Some(report) = unlock::defender_report() {
            log!("antivirus di Windows: {report}");
        }
        let (connected, authorized) = (camera_switch::cameras(), camera_switch::covered());
        log!("videocamere: collegate {connected:?}, da spegnere {}", camera_switch::describe(&authorized));
    });

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    // Solo 127.0.0.1: per la rete c'è il collegamento cifrato di `wifi`, se attivato.
    let listener = runtime
        .block_on(TcpListener::bind(("127.0.0.1", PORT)))
        .with_context(|| format!("la porta {PORT} è occupata da un altro programma"))?;

    let settings = Arc::new(Settings::load(dir.join("config.json"))?);
    let first_run = settings.favorites().is_empty();
    let calendars = Arc::new(Calendars::new(settings.clone(), http::get));
    let server = Arc::new(Server {
        desktop: WindowsDesktop::start(settings.clone()),
        settings,
        pairing: Pairing::default(),
        pc_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into()),
        show_code: Box::new(show_code),
        connected: AtomicUsize::new(0),
        revoked: watch::Sender::new(()),
        wifi: watch::Sender::new(None),
        calendars: calendars.clone(),
    });
    let usb = Arc::new(watch::Sender::new(UsbStatus::default()));
    runtime.spawn(server.clone().run(listener));
    runtime.spawn(calendars.run());
    runtime.spawn(adb::run(PORT, usb.clone()));
    runtime.spawn(wifi::run(server.clone(), server.settings.clone(), wifi::PORT));
    app.manage(Backend { server, usb, _runtime: runtime });

    create_tray(app)?;
    if first_run && !std::env::args().any(|a| a == autostart::ARGUMENT) {
        open_settings(app);
    }
    Ok(())
}

fn create_tray(app: &AppHandle) -> Result<()> {
    let status = MenuItem::with_id(app, "status", "Avvio…", false, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Configura…", true, None::<&str>)?;
    let code = MenuItem::with_id(app, "code", "Mostra codice di abbinamento", false, None::<&str>)?;
    let forget = MenuItem::with_id(app, "forget", "Dimentica i telefoni abbinati", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Esci", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&status, &separator, &settings, &code, &forget, &quit])?;
    let tray = TrayIconBuilder::new()
        .icon(app.default_window_icon().context("icona mancante")?.clone())
        .tooltip("DashboardPC")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open_settings(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| {
            let server = &app.state::<Backend>().server;
            match event.id().as_ref() {
                "settings" => open_settings(app),
                "quit" => {
                    log!("uscita");
                    app.exit(0);
                }
                "forget" => {
                    if let Err(e) = server.forget_devices() {
                        let text = format!("Operazione non riuscita: {e:#}");
                        std::thread::spawn(move || message_box(&text, true));
                    }
                }
                "code" => {
                    if let Some(code) = server.pairing.current_code() {
                        show_code(code);
                    }
                }
                _ => {}
            }
        })
        .build(app)?;

    let app = app.clone();
    std::thread::spawn(move || {
        let backend = app.state::<Backend>();
        let (mut shown, mut code_enabled) = (String::new(), false);
        loop {
            let text = backend.status();
            if text != shown {
                let _ = status.set_text(&text);
                let _ = tray.set_tooltip(Some(format!("DashboardPC – {text}")));
                shown = text;
            }
            let has_code = backend.server.pairing.current_code().is_some();
            if has_code != code_enabled {
                let _ = code.set_enabled(has_code);
                code_enabled = has_code;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    Ok(())
}

/// Su Windows creare una finestra dentro un gestore di eventi blocca il
/// programma: lo si fa sempre da un altro thread.
fn open_settings(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(window) = app.get_webview_window(SETTINGS_WINDOW) {
            let _ = window.unminimize();
            let _ = window.set_focus();
            return;
        }
        let builder = WebviewWindowBuilder::new(&app, SETTINGS_WINDOW, WebviewUrl::default());
        #[cfg(feature = "e2e")]
        let builder = builder.additional_browser_args("--remote-debugging-port=9333 --remote-allow-origins=*");
        let window = builder
            .title("DashboardPC")
            .inner_size(940.0, 640.0)
            .min_inner_size(680.0, 440.0)
            // Altrimenti su Windows il trascinamento dentro la pagina non funziona.
            .disable_drag_drop_handler()
            .build();
        match window {
            Ok(window) => {
                let _ = window.set_focus();
            }
            Err(e) => {
                log!("finestra di configurazione: {e}");
                message_box(&format!("Impossibile aprire la configurazione: {e}"), true);
            }
        }
    });
}

#[derive(Serialize)]
struct StateView {
    pc_name: String,
    status: String,
    connected: bool,
    code: Option<String>,
    favorites: Vec<Favorite>,
    autostart: bool,
    wifi: bool,
    /// Se la videocamera si può spegnere del tutto.
    camera_switch: bool,
    /// Se il PC si può sbloccare con l'impronta del telefono.
    unlock: bool,
    /// Indirizzo del PC nella rete, quando il Wi-Fi è attivo.
    wifi_address: Option<String>,
}

#[tauri::command(async)]
fn get_state(backend: State<Backend>) -> StateView {
    StateView {
        pc_name: backend.server.pc_name.clone(),
        status: backend.status(),
        connected: backend.connected(),
        code: backend.server.pairing.current_code(),
        favorites: backend.server.settings.favorites(),
        autostart: autostart::is_enabled(),
        camera_switch: !camera_switch::covered().is_empty(),
        unlock: unlock::key().is_some(),
        wifi: *backend.server.settings.wifi().borrow(),
        wifi_address: backend.server.wifi.borrow().as_ref().and_then(|w| w.hosts.first().cloned()),
    }
}

#[tauri::command(async)]
fn list_apps() -> Vec<StartApp> {
    start_menu::list()
}

#[tauri::command(async)]
fn app_icon(id: String) -> Option<String> {
    start_menu::icon_png(id).map(|png| base64::engine::general_purpose::STANDARD.encode(png))
}

#[tauri::command]
fn set_favorites(backend: State<Backend>, favorites: Vec<Favorite>) -> Result<(), String> {
    backend.server.settings.set_favorites(favorites).map_err(text)?;
    backend.server.desktop.refresh();
    Ok(())
}

#[tauri::command]
fn get_profiles(backend: State<Backend>) -> Vec<Profile> {
    backend.server.settings.profiles()
}

#[tauri::command]
fn set_profiles(backend: State<Backend>, profiles: Vec<Profile>) -> Result<(), String> {
    backend.server.settings.set_profiles(profiles).map_err(text)?;
    backend.server.desktop.refresh();
    Ok(())
}

/// Il profilo con cui cominciare, o a cui tornare con "Ripristina".
#[tauri::command]
fn new_profile(name: String, exe: String) -> Profile {
    if exe == INVENTOR_EXE { panel::inventor_profile() } else { panel::keyboard_profile(&name, &exe) }
}

#[tauri::command]
fn open_programs(backend: State<Backend>) -> Vec<Program> {
    backend.server.desktop.programs()
}

#[tauri::command(async)]
fn inventor_commands(backend: State<Backend>) -> Result<Vec<Command>, String> {
    backend.server.desktop.inventor_commands()
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<(), String> {
    autostart::set(enabled)
}

#[tauri::command]
fn set_wifi(backend: State<Backend>, enabled: bool) -> Result<(), String> {
    backend.server.settings.set_wifi(enabled).map_err(text)
}

#[tauri::command(async)]
fn set_camera_switch(enabled: bool) -> Result<(), String> {
    camera_switch::request(enabled)
}

#[tauri::command(async)]
fn set_unlock(backend: State<Backend>, enabled: bool) -> Result<(), String> {
    unlock::request(enabled)?;
    backend.server.desktop.refresh();
    Ok(())
}

/// Apre la cartella del registro, da allegare quando qualcosa non va.
#[tauri::command]
fn show_log() -> Result<(), String> {
    let path = log_path().map_err(text)?;
    let select = format!("/select,\"{}\"", path.display());
    std::process::Command::new("explorer.exe").raw_arg(select).spawn().map(drop).map_err(|e| e.to_string())
}

fn log_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("log.txt"))
}

fn data_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("APPDATA").context("variabile APPDATA mancante")?).join("DashboardPC"))
}

#[tauri::command]
fn get_calendars(backend: State<Backend>) -> Vec<CalendarStatus> {
    backend.server.calendars.status()
}

#[tauri::command(async)]
fn add_calendar(backend: State<Backend>, address: String) -> Result<(), String> {
    backend.server.calendars.add(&address)
}

#[tauri::command]
fn remove_calendar(backend: State<Backend>, index: usize) -> Result<(), String> {
    backend.server.calendars.remove(index)
}

#[tauri::command]
fn forget_devices(backend: State<Backend>) -> Result<(), String> {
    backend.server.forget_devices().map_err(text)
}

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

fn describe(connected: bool, usb: &UsbStatus) -> String {
    if connected {
        return "Telefono collegato".into();
    }
    match usb {
        UsbStatus::Searching => "Ricerca del telefono…".into(),
        UsbStatus::AdbMissing => "adb non trovato (vedi istruzioni)".into(),
        UsbStatus::NoDevice => "Nessun telefono via USB".into(),
        UsbStatus::Unauthorized => "Autorizza il debug USB sul telefono".into(),
        UsbStatus::Forwarded => "USB pronto: apri l'app sul telefono".into(),
        UsbStatus::Failed(e) => format!("Errore USB: {}", e.chars().take(60).collect::<String>()),
    }
}

fn show_code(code: String) {
    std::thread::spawn(move || {
        let text = format!(
            "Un telefono chiede di collegarsi alla dashboard.\n\nCodice: {} {}\n\n\
             Se non sei stato tu, ignora questo messaggio.",
            &code[..3],
            &code[3..]
        );
        message_box(&text, false);
    });
}

pub fn message_box(text: &str, error: bool) {
    let icon = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("DashboardPC"), icon | MB_TOPMOST | MB_SETFOREGROUND) };
}
