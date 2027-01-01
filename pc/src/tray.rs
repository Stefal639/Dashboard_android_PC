//! Icona vicino all'orologio e avvio dei vari componenti.

use anyhow::{Context, Result};
use dashboard_pc::adb::{self, UsbStatus};
use dashboard_pc::pairing::Pairing;
use dashboard_pc::server::Server;
use dashboard_pc::settings::Settings;
use dashboard_pc::win::WindowsDesktop;
use dashboard_pc::{PORT, log};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MB_ICONERROR, MB_ICONINFORMATION, MB_SETFOREGROUND, MB_TOPMOST, MSG,
    MessageBoxW, PostQuitMessage, SetTimer, TranslateMessage,
};
use windows::core::{HSTRING, w};

const REFRESH_MS: u32 = 1000;

pub fn run() -> Result<()> {
    let dir = PathBuf::from(std::env::var_os("APPDATA").context("variabile APPDATA mancante")?).join("DashboardPC");
    std::fs::create_dir_all(&dir).with_context(|| format!("creazione di {}", dir.display()))?;
    log::init(&dir.join("log.txt"));
    log!("avvio, versione {}", env!("CARGO_PKG_VERSION"));

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    // Solo 127.0.0.1: dalla rete il programma non è raggiungibile.
    let listener = runtime
        .block_on(TcpListener::bind(("127.0.0.1", PORT)))
        .with_context(|| format!("DashboardPC è già in esecuzione, oppure la porta {PORT} è occupata"))?;

    let server = Arc::new(Server {
        desktop: WindowsDesktop::start(),
        settings: Settings::load(dir.join("config.json"))?,
        pairing: Pairing::default(),
        pc_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into()),
        show_code: Box::new(show_code),
        connected: AtomicUsize::new(0),
        revoked: watch::Sender::new(()),
    });
    let usb = Arc::new(watch::Sender::new(UsbStatus::default()));
    runtime.spawn(server.clone().run(listener));
    runtime.spawn(adb::run(PORT, usb.clone()));

    let status = MenuItem::new("Avvio…", false, None);
    let code = MenuItem::new("Mostra codice di abbinamento", false, None);
    let forget = MenuItem::new("Dimentica i telefoni abbinati", true, None);
    let quit = MenuItem::new("Esci", true, None);
    let menu = Menu::new();
    menu.append_items(&[&status, &PredefinedMenuItem::separator(), &code, &forget, &quit])?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("DashboardPC")
        .with_icon(icon()?)
        .build()
        .context("creazione dell'icona")?;

    let (code_id, forget_id, quit_id) = (code.id().clone(), forget.id().clone(), quit.id().clone());
    let handler_server = server.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == quit_id {
            unsafe { PostQuitMessage(0) };
        } else if event.id == forget_id {
            if let Err(e) = handler_server.forget_devices() {
                let text = format!("Operazione non riuscita: {e:#}");
                std::thread::spawn(move || message_box(&text, true));
            }
        } else if event.id == code_id {
            if let Some(code) = handler_server.pairing.current_code() {
                show_code(code);
            }
        }
    }));

    unsafe { SetTimer(None, 0, REFRESH_MS, None) };
    let mut shown = String::new();
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let text = describe(server.connected.load(Ordering::Relaxed), &usb.borrow());
        if text != shown {
            status.set_text(&text);
            let _ = tray.set_tooltip(Some(format!("DashboardPC – {text}")));
            shown = text;
        }
        let has_code = server.pairing.current_code().is_some();
        if code.is_enabled() != has_code {
            code.set_enabled(has_code);
        }
    }
    log!("uscita");
    runtime.shutdown_background();
    Ok(())
}

fn describe(connected: usize, usb: &UsbStatus) -> String {
    if connected > 0 {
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

/// Quattro quadrati, come una griglia di pulsanti.
fn icon() -> Result<Icon> {
    const SIDE: usize = 32;
    let mut rgba = vec![0u8; SIDE * SIDE * 4];
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % SIDE, i / SIDE);
        let inside = |v: usize| (3..15).contains(&v) || (17..29).contains(&v);
        if inside(x) && inside(y) {
            let accent = x < 16 && y < 16;
            px.copy_from_slice(if accent { &[255, 179, 64, 255] } else { &[77, 163, 255, 255] });
        }
    }
    Ok(Icon::from_rgba(rgba, SIDE as u32, SIDE as u32)?)
}
