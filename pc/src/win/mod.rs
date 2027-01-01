//! Accesso a Windows: elenco finestre, icone e comandi.

mod icon;
mod identity;
pub mod start_menu;
mod watcher;

use crate::desktop::{Action, Desktop, IconStore, Snapshot};
use crate::settings::Settings;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetLastActivePopup, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, SC_CLOSE, SC_MINIMIZE, SC_RESTORE, SetForegroundWindow,
    SwitchToThisWindow, WM_SYSCOMMAND,
};

/// Finestre aperte di ogni app preferita, dalla più recente.
type FavoriteWindows = Arc<Mutex<HashMap<String, Vec<isize>>>>;

/// Entro questo tempo un secondo tocco non avvia una seconda copia: programmi
/// come Inventor impiegano parecchio prima di mostrare una finestra.
const LAUNCH_GUARD: Duration = Duration::from_secs(20);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WindowsDesktop {
    state: watch::Receiver<Arc<Snapshot>>,
    icons: Arc<IconStore>,
    favorite_windows: FavoriteWindows,
    launched: Mutex<HashMap<String, Instant>>,
}

impl WindowsDesktop {
    pub fn start(settings: Arc<Settings>) -> Self {
        let (sender, state) = watch::channel(Arc::default());
        let icons = Arc::new(IconStore::default());
        let favorite_windows = FavoriteWindows::default();
        let (store, windows) = (icons.clone(), favorite_windows.clone());
        std::thread::Builder::new()
            .name("finestre".into())
            .spawn(move || watcher::run(sender, store, settings, windows))
            .expect("avvio del thread delle finestre");
        Self { state, icons, favorite_windows, launched: Mutex::default() }
    }
}

impl Desktop for WindowsDesktop {
    fn snapshot(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.state.clone()
    }

    fn icons(&self) -> &IconStore {
        &self.icons
    }

    fn perform(&self, action: Action, window: i64) -> Result<(), String> {
        let hwnd = HWND(window as isize as *mut _);
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return Err("La finestra non esiste più".into());
        }
        match action {
            Action::Activate => activate(hwnd),
            Action::Minimize => system_command(hwnd, SC_MINIMIZE),
            Action::Close => system_command(hwnd, SC_CLOSE),
        }
    }

    fn open(&self, favorite: &str, new_window: bool) -> Result<(), String> {
        let window = self.favorite_windows.lock().unwrap().get(favorite).and_then(|w| w.first().copied());
        {
            let mut launched = self.launched.lock().unwrap();
            if window.is_some() {
                launched.remove(favorite);
            }
            if !new_window {
                if let Some(window) = window {
                    drop(launched);
                    return self.perform(Action::Activate, window as i64);
                }
                if launched.get(favorite).is_some_and(|t| t.elapsed() < LAUNCH_GUARD) {
                    return Err("L'app si sta già avviando".into());
                }
            }
            launched.insert(favorite.to_owned(), Instant::now());
        }
        let result = launch(favorite.to_owned());
        if result.is_err() {
            self.launched.lock().unwrap().remove(favorite);
        }
        result
    }
}

fn launch(id: String) -> Result<(), String> {
    let (sender, result) = mpsc::channel();
    std::thread::spawn(move || {
        with_com(|| {
            // Cede all'app avviata il diritto di mettersi in primo piano.
            send_empty_input();
            let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            let _ = sender.send(start_menu::launch(&id));
        })
    });
    // Windows può restare in attesa dell'utente (per esempio per il consenso
    // all'amministratore): oltre un certo tempo si considera avviata.
    result.recv_timeout(LAUNCH_TIMEOUT).unwrap_or(Ok(()))
}

/// Esegue `f` in un thread nuovo con COM inizializzato e ne attende il risultato.
fn com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(|| with_com(f)).join().expect("thread COM")
}

fn with_com<T>(f: impl FnOnce() -> T) -> T {
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = f();
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

/// Windows concede il primo piano solo a chi ha generato l'ultimo input: un
/// evento del mouse vuoto soddisfa la condizione senza effetti visibili.
fn send_empty_input() {
    let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

fn system_command(hwnd: HWND, command: u32) -> Result<(), String> {
    // Si accoda il messaggio senza aspettare: una finestra bloccata non deve
    // bloccare anche la dashboard.
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) }.map_err(|e| {
        if e.code() == E_ACCESSDENIED {
            "Questa finestra è aperta come amministratore: avvia anche DashboardPC come amministratore".into()
        } else {
            format!("Comando non riuscito: {}", e.message())
        }
    })
}

fn activate(hwnd: HWND) -> Result<(), String> {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            // SC_RESTORE riporta a schermo intero le finestre che lo erano.
            system_command(hwnd, SC_RESTORE)?;
        }
        // Con una finestra di dialogo aperta il focus spetta a lei.
        let popup = GetLastActivePopup(hwnd);
        let target = if IsWindowVisible(popup).as_bool() { popup } else { hwnd };

        send_empty_input();
        let _ = SetForegroundWindow(target);
        if wait_foreground(hwnd) {
            return Ok(());
        }
        SwitchToThisWindow(target, true);
        if wait_foreground(hwnd) {
            return Ok(());
        }
    }
    Err("Windows non ha permesso di passare a questa finestra".into())
}

fn wait_foreground(hwnd: HWND) -> bool {
    for _ in 0..10 {
        let current = unsafe { GetForegroundWindow() };
        if current == hwnd || unsafe { GetAncestor(current, GA_ROOTOWNER) } == hwnd {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}
