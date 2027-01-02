//! Accesso a Windows: elenco finestre, icone e comandi.

pub mod autostart;
pub mod browser;
pub mod camera_switch;
mod capture;
mod dispatch;
pub mod elevation;
pub mod http;
mod icon;
mod identity;
mod inventor;
mod keyboard;
mod media;
mod registry;
pub mod start_menu;
mod tabs;
mod theme;
pub mod unlock;
mod watcher;

use crate::desktop::{Action, Desktop, IconStore, MediaCommand, Snapshot, UnlockError};
use crate::panel::{self, ButtonAction, Command, Task};
use crate::log;
use crate::protocol::BrowserTab;
use crate::settings::Settings;
use serde::Serialize;
use inventor::Inventor;
use media::Media;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::Shell::{IShellDispatch4, Shell};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetLastActivePopup, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, PostThreadMessageW, SC_CLOSE, SC_MINIMIZE, SC_RESTORE, SW_MINIMIZE, SW_RESTORE,
    SetForegroundWindow, ShowWindowAsync, SwitchToThisWindow, WM_APP, WM_SYSCOMMAND,
};

/// Finestre aperte di ogni app preferita, dalla più recente.
type FavoriteWindows = Arc<Mutex<HashMap<String, Vec<isize>>>>;

/// Programma aperto a cui si possono associare dei pulsanti.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    pub exe: String,
    pub name: String,
}

type Programs = Arc<Mutex<Vec<Program>>>;

/// Chiede al thread delle finestre di aggiornarsi subito.
#[derive(Default)]
pub struct Wake(AtomicU32);

impl Wake {
    fn register_current_thread(&self) {
        self.0.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    }

    fn wake(&self) {
        let thread = self.0.load(Ordering::Relaxed);
        if thread != 0 {
            let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Entro questo tempo un secondo tocco non avvia una seconda copia: programmi
/// come Inventor impiegano parecchio prima di mostrare una finestra.
const LAUNCH_GUARD: Duration = Duration::from_secs(20);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(5);

pub struct WindowsDesktop {
    state: watch::Receiver<Arc<Snapshot>>,
    icons: Arc<IconStore>,
    favorite_windows: FavoriteWindows,
    launched: Mutex<HashMap<String, Instant>>,
    programs: Programs,
    inventor: Arc<Inventor>,
    media: Arc<Media>,
    settings: Arc<Settings>,
    wake: Arc<Wake>,
    hidden: Mutex<Hidden>,
}

/// Finestre tolte di mezzo da "mostra desktop", da quella in fondo.
#[derive(Default)]
struct Hidden {
    minimized: Vec<isize>,
    /// Quelle aperte come amministratore, che solo Windows può nascondere.
    by_shell: Vec<isize>,
}

const MINIMIZE_LIMIT: Duration = Duration::from_millis(600);

impl WindowsDesktop {
    pub fn start(settings: Arc<Settings>) -> Self {
        let (sender, state) = watch::channel(Arc::default());
        let icons = Arc::new(IconStore::default());
        let favorite_windows = FavoriteWindows::default();
        let programs = Programs::default();
        let wake = Arc::new(Wake::default());
        let inventor = Arc::new(Inventor::start(settings.clone(), wake.clone()));
        let media = Arc::new(Media::start(settings.clone(), wake.clone()));
        let links = watcher::Links {
            icons: icons.clone(),
            settings: settings.clone(),
            favorite_windows: favorite_windows.clone(),
            programs: programs.clone(),
            inventor: inventor.clone(),
            media: media.clone(),
            wake: wake.clone(),
            theme: theme::start(wake.clone()),
        };
        std::thread::Builder::new()
            .name("finestre".into())
            .spawn(move || watcher::run(sender, links))
            .expect("avvio del thread delle finestre");
        Self { state, icons, favorite_windows, launched: Mutex::default(), programs, inventor, media, settings, wake, hidden: Mutex::default() }
    }

    /// Da chiamare dopo una modifica alle impostazioni.
    pub fn refresh(&self) {
        self.wake.wake();
    }

    pub fn programs(&self) -> Vec<Program> {
        self.programs.lock().unwrap().clone()
    }

    pub fn inventor_commands(&self) -> Result<Vec<Command>, String> {
        self.inventor.commands()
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

    fn press(&self, button: &str) -> Result<(), String> {
        if let Some(view) = panel::find_view(button) {
            return self.inventor.execute(view.task.clone());
        }
        let profiles = self.settings.profiles();
        match &panel::find_button(&profiles, button).ok_or("Pulsante non più presente")?.action {
            ButtonAction::Keys { keys } => keyboard::send(&crate::keys::parse(keys)?),
            ButtonAction::Inventor(command) => self.inventor.execute(Task::Command(command.clone())),
        }
    }

    fn tabs(&self, window: i64) -> Result<Vec<BrowserTab>, String> {
        tabs::list(window)
    }

    fn tab_window(&self, tab: &str) -> Option<i64> {
        tabs::window_of(tab)
    }

    fn select_tab(&self, tab: &str) -> Result<(), String> {
        if !tabs::select(tab)? {
            return Err("La scheda è stata chiusa".into());
        }
        self.perform(Action::Activate, tabs::window_of(tab).unwrap_or_default())
    }

    fn media(&self, command: MediaCommand) -> Result<(), String> {
        self.media.execute(command)
    }

    fn show_desktop(&self) -> Result<(), String> {
        // Si agisce su ogni finestra invece di simulare Win+D: così si può verificare
        // che sia successo davvero e farlo anche con un programma in primo piano che
        // intercetta i tasti.
        let mut hidden = self.hidden.lock().unwrap();
        let open = open_windows();
        let previous = std::mem::take(&mut *hidden);
        let anything_hidden = !previous.minimized.is_empty() || !previous.by_shell.is_empty();
        if anything_hidden && open.iter().all(|w| previous.by_shell.contains(w)) {
            if !previous.by_shell.is_empty() {
                toggle_desktop()?;
            }
            for window in previous.minimized {
                let hwnd = HWND(window as *mut _);
                // Chiuse o già riaperte nel frattempo.
                if watcher::is_task_window(hwnd) && unsafe { IsIconic(hwnd) }.as_bool() {
                    let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
                }
            }
            return Ok(());
        }
        for &window in &open {
            let _ = unsafe { ShowWindowAsync(HWND(window as *mut _), SW_MINIMIZE) };
        }
        let start = Instant::now();
        let mut left = open_windows();
        while !left.is_empty() && start.elapsed() < MINIMIZE_LIMIT {
            std::thread::sleep(Duration::from_millis(30));
            left = open_windows();
        }
        hidden.minimized = open.into_iter().filter(|w| !left.contains(w)).collect();
        if !left.is_empty() {
            log!("mostra desktop: {} finestre non si riducono a icona, ci pensa Windows", left.len());
            hidden.by_shell = left;
            toggle_desktop()?;
        }
        Ok(())
    }

    fn unlock_challenge(&self) -> Option<String> {
        unlock::challenge()
    }

    fn unlock(&self, message: &str) -> Result<(), UnlockError> {
        unlock::unlock(message)
    }

    fn lock(&self) -> Result<(), String> {
        unsafe { LockWorkStation() }.map_err(|e| format!("Blocco non riuscito: {}", e.message()))
    }
}

/// Le finestre non ridotte a icona, da quella in fondo a quella in primo piano.
fn open_windows() -> Vec<isize> {
    let windows = watcher::task_windows().into_iter().rev();
    windows.filter(|&w| !unsafe { IsIconic(HWND(w as *mut _)) }.as_bool()).collect()
}

fn toggle_desktop() -> Result<(), String> {
    com_thread(|| unsafe {
        let shell: IShellDispatch4 = CoCreateInstance(&Shell, None, CLSCTX_ALL)?;
        shell.ToggleDesktop()
    })
    .map_err(|e: windows::core::Error| format!("Impossibile mostrare il desktop: {}", e.message()))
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
