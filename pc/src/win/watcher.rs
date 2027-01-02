//! Tiene aggiornato l'elenco delle finestre aperte.
//!
//! Un thread dedicato riceve gli eventi di Windows e, per sicurezza, ricontrolla
//! comunque ogni secondo. Le finestre mantengono l'ordine in cui sono comparse,
//! così i pulsanti sul telefono non si spostano sotto il dito.

use super::identity::{self, Identity};
use super::inventor::Inventor;
use super::media::{self, Media};
use super::theme::{SharedTheme, Theme};
use super::{FavoriteWindows, Program, Programs, Wake, icon, start_menu};
use crate::desktop::{Candidate, IconStore, Snapshot, windows_of};
use crate::log;
use crate::panel::{self, ButtonAction, INVENTOR_EXE, Task};
use crate::protocol::{FavoriteInfo, PanelButton, PanelInfo, WindowInfo};
use crate::settings::Settings;
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

const REFRESH_MS: u32 = 1000;
/// Gli eventi arrivano a raffica: si aspetta un attimo e si aggiorna una volta.
const DEBOUNCE_MS: u32 = 60;
const AWAY_AFTER: Duration = Duration::from_secs(10 * 60);

thread_local! {
    static PENDING_TIMER: Cell<usize> = const { Cell::new(0) };
}

/// Dati condivisi con il resto del programma.
pub struct Links {
    pub icons: Arc<IconStore>,
    pub settings: Arc<Settings>,
    pub favorite_windows: FavoriteWindows,
    pub programs: Programs,
    pub inventor: Arc<Inventor>,
    pub media: Arc<Media>,
    pub wake: Arc<Wake>,
    pub theme: SharedTheme,
}

pub fn run(sender: watch::Sender<Arc<Snapshot>>, links: Links) {
    links.wake.register_current_thread();
    unsafe {
        if let Err(e) = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() {
            log!("COM: {e}");
        }
        for (min, max) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let hook =
                SetWinEventHook(min, max, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            if hook.is_invalid() {
                log!("eventi {min:#x}-{max:#x} non disponibili");
            }
        }
        SetTimer(None, 0, REFRESH_MS, None);

        let mut watcher =
            Watcher { order: Vec::new(), apps: HashMap::new(), shortcuts: HashMap::new(), links };
        loop {
            let new = watcher.snapshot();
            sender.send_if_modified(|old| {
                let changed = **old != new;
                if changed {
                    *old = Arc::new(new);
                }
                changed
            });
            if !wait_for_timer() {
                return;
            }
        }
    }
}

/// Smista i messaggi finché non scade un timer o arriva un [`Wake`]; `false` se il thread deve finire.
unsafe fn wait_for_timer() -> bool {
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd.is_invalid() && matches!(message.message, WM_TIMER | WM_APP) {
            let pending = PENDING_TIMER.get();
            if pending != 0 {
                let _ = unsafe { KillTimer(None, pending) };
                PENDING_TIMER.set(0);
            }
            return true;
        }
        unsafe { DispatchMessageW(&message) };
    }
    false
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object == OBJID_WINDOW.0 && child == 0 && !hwnd.is_invalid() && PENDING_TIMER.get() == 0 {
        PENDING_TIMER.set(unsafe { SetTimer(None, 0, DEBOUNCE_MS, None) });
    }
}

struct App {
    name: String,
    icon: Option<String>,
    in_start_menu: bool,
}

/// Ciò che serve sapere di un'app preferita.
struct Shortcut {
    exe: Option<String>,
    icon: Option<String>,
}

struct Watcher {
    order: Vec<isize>,
    apps: HashMap<Identity, App>,
    shortcuts: HashMap<String, Shortcut>,
    links: Links,
}

impl Watcher {
    fn snapshot(&mut self) -> Snapshot {
        let locked = is_locked();
        let away = locked || idle_time() > AWAY_AFTER;
        let Theme { accent, wallpaper } = self.links.theme.lock().unwrap().clone();
        let unlock_key = super::unlock::key();
        if locked {
            self.links.inventor.set_foreground(false);
            // A PC bloccato i titoli delle finestre non devono restare visibili.
            return Snapshot { accent, wallpaper, unlock_key, locked, away, ..Default::default() };
        }

        let current = task_windows();
        self.order.retain(|h| current.contains(h));
        for &h in current.iter().rev() {
            if !self.order.contains(&h) {
                self.order.push(h);
            }
        }

        let foreground = unsafe { GetForegroundWindow() };
        let active = if self.order.contains(&(foreground.0 as isize)) {
            foreground
        } else {
            unsafe { GetAncestor(foreground, GA_ROOTOWNER) }
        };
        let identities: HashMap<isize, Identity> =
            current.iter().map(|&h| (h, identity::of_window(hwnd(h)))).collect();
        for (&h, identity) in &identities {
            self.learn(hwnd(h), identity);
        }
        let windows = self
            .order
            .iter()
            .map(|&h| {
                let app = &self.apps[&identities[&h]];
                WindowInfo {
                    id: h as i64,
                    title: title(hwnd(h)),
                    app: app.name.clone(),
                    icon: app.icon.clone(),
                    active: hwnd(h) == active,
                    minimized: unsafe { IsIconic(hwnd(h)) }.as_bool(),
                    browser: browser(&identities[&h]),
                }
            })
            .collect();

        // `current` va dalla finestra più in alto alla più in basso: toccando una
        // preferita si torna così alla sua finestra usata per ultima.
        let candidates: Vec<Candidate> = current
            .iter()
            .map(|&h| {
                let identity = &identities[&h];
                Candidate {
                    window: h,
                    aumid: identity.aumid.as_deref(),
                    exe: identity.exe.as_deref(),
                    in_start_menu: self.apps[identity].in_start_menu,
                }
            })
            .collect();
        let mut favorite_windows = HashMap::new();
        let favorites = self
            .links
            .settings
            .favorites()
            .into_iter()
            .map(|favorite| {
                let shortcut = shortcut(&mut self.shortcuts, &self.links.icons, &favorite.id);
                let windows = windows_of(&favorite.id, shortcut.exe.as_deref(), &candidates);
                let info = FavoriteInfo {
                    icon: shortcut.icon.clone(),
                    open: !windows.is_empty(),
                    active: windows.contains(&(active.0 as isize)),
                    browser: windows.first().and_then(|w| browser(&identities[w])),
                    id: favorite.id.clone(),
                    name: favorite.name,
                };
                favorite_windows.insert(favorite.id, windows);
                info
            })
            .collect();
        *self.links.favorite_windows.lock().unwrap() = favorite_windows;
        *self.links.programs.lock().unwrap() = self.programs(&identities);
        let panel = identities.get(&(active.0 as isize)).and_then(exe_name).and_then(|exe| self.panel(&exe));
        let media::State { track, cover, volume, capture } = self.links.media.state();
        // In riunione si può stare a lungo senza toccare il mouse.
        let away = away && capture == Default::default();
        Snapshot { favorites, windows, panel, track, cover, volume, capture, accent, wallpaper, unlock_key, locked, away }
    }

    /// I programmi aperti per cui si possono creare pulsanti.
    fn programs(&self, identities: &HashMap<isize, Identity>) -> Vec<Program> {
        let mut programs: Vec<Program> = Vec::new();
        for window in &self.order {
            let identity = &identities[window];
            // Contenitore comune a tutte le app dello Store: non ne identifica una.
            let exe = exe_name(identity).filter(|e| e != "applicationframehost.exe");
            if let Some(exe) = exe.filter(|e| programs.iter().all(|p| p.exe != *e)) {
                programs.push(Program { name: self.apps[identity].name.clone(), exe });
            }
        }
        programs
    }

    fn panel(&self, exe: &str) -> Option<PanelInfo> {
        let is_inventor = exe == INVENTOR_EXE;
        let inventor = &self.links.inventor;
        inventor.set_foreground(is_inventor);
        let profile = self.links.settings.profiles().into_iter().find(|p| p.exe == exe)?;
        let mut hint = None;
        let context = if is_inventor {
            let state = inventor.state();
            hint = state.problem;
            state.context.and_then(|id| profile.contexts.iter().find(|c| c.id == id))
        } else {
            profile.contexts.first()
        };
        let Some(context) = context else {
            let hint = hint.or_else(|| Some("Nessun pulsante per questo ambiente".into()));
            return Some(PanelInfo { title: profile.name, hint, buttons: Vec::new(), views: Vec::new() });
        };
        let buttons = context
            .buttons
            .iter()
            .enumerate()
            .filter(|(_, b)| !matches!(&b.action, ButtonAction::Inventor(c) if !inventor.is_available(c)))
            .map(|(i, b)| PanelButton {
                id: panel::button_id(&profile, context, i),
                label: b.label.clone(),
                icon: panel::icon_path(&b.icon).or(panel::icon_path("star")).unwrap_or_default().into(),
            })
            .collect();
        let title = if context.name.is_empty() {
            profile.name.clone()
        } else {
            format!("{} – {}", profile.name, context.name)
        };
        let views = panel::views()
            .iter()
            .filter(|v| is_inventor && v.contexts.contains(&context.id.as_str()))
            .filter(|v| !matches!(&v.task, Task::Command(c) if !inventor.is_available(c)))
            .map(|v| PanelButton {
                id: v.id.into(),
                label: v.label.into(),
                icon: panel::icon_path(v.icon).unwrap_or_default().into(),
            })
            .collect();
        Some(PanelInfo { title, hint, buttons, views })
    }

    /// Ricava nome e icona dell'app la prima volta che la si incontra.
    fn learn(&mut self, hwnd: HWND, identity: &Identity) {
        if self.apps.contains_key(identity) {
            return;
        }
        let app = App {
            name: identity.display_name(),
            icon: identity
                .shell_item()
                .and_then(|item| icon::from_shell_item(&item))
                .or_else(|| icon::from_window(hwnd))
                .map(|png| self.links.icons.insert(&png)),
            in_start_menu: identity.start_menu_item().is_some(),
        };
        self.apps.insert(identity.clone(), app);
    }
}

fn browser(identity: &Identity) -> Option<String> {
    crate::tabs::browser_of(&exe_name(identity)?, identity.aumid.as_deref()).map(str::to_owned)
}

fn exe_name(identity: &Identity) -> Option<String> {
    let path = std::path::Path::new(identity.exe.as_deref()?);
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut c_void)
}

fn shortcut<'a>(known: &'a mut HashMap<String, Shortcut>, icons: &IconStore, id: &str) -> &'a Shortcut {
    known.entry(id.to_owned()).or_insert_with(|| {
        let item = start_menu::item(id);
        Shortcut {
            exe: item.as_ref().and_then(start_menu::target_exe),
            icon: item.as_ref().and_then(icon::from_shell_item).map(|png| icons.insert(&png)),
        }
    })
}

/// Le finestre che comparirebbero nella barra delle applicazioni.
/// Dalla prima all'ultima, nell'ordine in cui si sovrappongono.
pub fn task_windows() -> Vec<isize> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        if is_task_window(hwnd) {
            unsafe { &mut *(list.0 as *mut Vec<isize>) }.push(hwnd.0 as isize);
        }
        true.into()
    }
    let mut list: Vec<isize> = Vec::new();
    if let Err(e) = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut list as isize)) } {
        log!("EnumWindows: {e}");
    }
    list
}

pub fn is_task_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if !style.contains(WS_EX_APPWINDOW) {
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if owned || style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) {
                return false;
            }
        }
        // "Cloaked": app dello Store sospese o finestre di altri desktop virtuali.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
        if cloaked != 0 || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid != std::process::id() && !matches!(class_name(hwnd).as_str(), "Progman" | "WorkerW")
    }
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len])
}

fn title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len])
}

fn idle_time() -> Duration {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return Duration::ZERO;
        }
        Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime).into())
    }
}

fn is_locked() -> bool {
    const LOCKED: i32 = 0; // WTS_SESSIONSTATE_LOCK
    let mut buffer = windows::core::PWSTR::null();
    let mut bytes = 0;
    unsafe {
        let query =
            WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut buffer, &mut bytes);
        if query.is_err() || buffer.is_null() {
            return false;
        }
        let locked = bytes as usize >= size_of::<WTSINFOEXW>() && {
            let info = buffer.0.cast::<WTSINFOEXW>().read_unaligned();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == LOCKED
        };
        WTSFreeMemory(buffer.0.cast());
        locked
    }
}
