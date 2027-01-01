//! Accesso a Windows: elenco finestre, icone e comandi.

mod icon;
mod identity;
mod watcher;

use crate::desktop::{Action, Desktop, IconStore, Snapshot};
use std::sync::Arc;
use tokio::sync::watch;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetLastActivePopup, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, SC_CLOSE, SC_MINIMIZE, SC_RESTORE, SetForegroundWindow,
    SwitchToThisWindow, WM_SYSCOMMAND,
};

pub struct WindowsDesktop {
    state: watch::Receiver<Arc<Snapshot>>,
    icons: Arc<IconStore>,
}

impl WindowsDesktop {
    pub fn start() -> Self {
        let (sender, state) = watch::channel(Arc::default());
        let icons = Arc::new(IconStore::default());
        let store = icons.clone();
        std::thread::Builder::new()
            .name("finestre".into())
            .spawn(move || watcher::run(sender, store))
            .expect("avvio del thread delle finestre");
        Self { state, icons }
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

        // Windows concede il primo piano solo a chi ha generato l'ultimo input:
        // un evento del mouse vuoto soddisfa la condizione senza effetti visibili.
        let input = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[input], size_of::<INPUT>() as i32);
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
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}
