//! Server WebSocket a cui si collega il telefono.

use crate::desktop::{Action, Desktop, MediaCommand, Snapshot, UnlockError};
use crate::calendar::{self, Calendars};
use crate::log;
use crate::pairing::{Outcome, Pairing};
use crate::protocol::{BrowserWindow, ClientMessage, MediaAction, ServerMessage, VERSION};
use crate::settings::Settings;
use crate::wifi::WifiInfo;
use anyhow::{bail, Result};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::{interval, timeout, Instant};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const PING_EVERY: Duration = Duration::from_secs(5);
const SILENCE_LIMIT: Duration = Duration::from_secs(16);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
const MAX_MESSAGE: usize = 64 * 1024;

pub struct Server<D> {
    pub desktop: D,
    pub settings: Arc<Settings>,
    pub pairing: Pairing,
    pub pc_name: String,
    /// Mostra all'utente del PC il codice di abbinamento.
    pub show_code: Box<dyn Fn(String) + Send + Sync>,
    /// Telefoni abbinati attualmente collegati.
    pub connected: AtomicUsize,
    /// Cambia quando gli abbinamenti vengono revocati: chiude le connessioni.
    pub revoked: watch::Sender<()>,
    /// Dati per il collegamento Wi-Fi, se attivo.
    pub wifi: watch::Sender<Option<WifiInfo>>,
    pub calendars: Arc<Calendars>,
}

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

type Socket<S> = WebSocketStream<S>;

impl<D: Desktop> Server<D> {
    pub async fn run(self: Arc<Self>, listener: TcpListener) {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let server = self.clone();
                    let _ = stream.set_nodelay(true);
                    tokio::spawn(async move { server.handle_connection(stream, true).await });
                }
                Err(e) => {
                    log!("accept: {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    pub fn forget_devices(&self) -> Result<()> {
        self.settings.forget_devices()?;
        self.revoked.send_replace(());
        Ok(())
    }

    /// `local` indica una connessione dal cavo, l'unica da cui ci si può abbinare.
    pub async fn handle_connection(self: &Arc<Self>, stream: impl Stream, local: bool) {
        if let Err(e) = self.serve(stream, local).await {
            log!("connessione chiusa: {e}");
        }
    }

    async fn serve(self: &Arc<Self>, stream: impl Stream, local: bool) -> Result<()> {
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let accept =
            tokio_tungstenite::accept_hdr_async_with_config(stream, refuse_browsers, Some(config));
        let mut ws = timeout(HANDSHAKE_LIMIT, accept).await??;

        let mut revoked = self.revoked.subscribe();
        let Some(device) = self.authenticate(&mut ws, local).await? else { return Ok(()) };
        log!("telefono collegato: {device}");
        self.connected.fetch_add(1, Ordering::Relaxed);
        let result = tokio::select! {
            r = self.session(&mut ws, local) => r,
            _ = revoked.changed() => ws.close(None).await.map_err(Into::into),
        };
        self.connected.fetch_sub(1, Ordering::Relaxed);
        log!("telefono scollegato: {device}");
        result
    }

    /// Restituisce il nome del telefono, o `None` se si è scollegato prima.
    async fn authenticate(&self, ws: &mut Socket<impl Stream>, local: bool) -> Result<Option<String>> {
        let Some(hello) = timeout(HANDSHAKE_LIMIT, receive(ws)).await?? else { return Ok(None) };
        let ClientMessage::Hello { version, device, token } = hello else {
            bail!("il primo messaggio non è hello");
        };
        if version != VERSION {
            send(ws, &ServerMessage::Incompatible { version: VERSION }).await?;
            return Ok(None);
        }
        if token.is_some_and(|t| self.settings.is_paired(&t)) {
            return Ok(Some(device));
        }

        if !local {
            send(ws, &ServerMessage::Unpaired).await?;
            return Ok(None);
        }

        self.request_code();
        send(ws, &ServerMessage::PairRequired).await?;
        loop {
            let message = tokio::select! {
                m = receive(ws) => m?,
                // Mantiene viva la connessione mentre l'utente digita.
                _ = tokio::time::sleep(PING_EVERY) => {
                    ws.send(Message::Ping(Default::default())).await?;
                    continue;
                }
            };
            let Some(message) = message else { return Ok(None) };
            let ClientMessage::Pair { code } = message else { bail!("telefono non abbinato") };
            let error = match self.pairing.verify(&code) {
                Outcome::Accepted => {
                    let token = self.settings.add_device(&device)?;
                    send(ws, &ServerMessage::Paired { token }).await?;
                    return Ok(Some(device));
                }
                Outcome::Wrong => "Codice errato, riprova",
                Outcome::Blocked => "Troppi tentativi: attendi 30 secondi e riprova",
                Outcome::Expired => {
                    self.request_code();
                    "Codice scaduto: inserisci quello nuovo mostrato sul PC"
                }
            };
            send(ws, &ServerMessage::PairFailed { message: error.into() }).await?;
        }
    }

    fn request_code(&self) {
        if let Some(code) = self.pairing.begin() {
            (self.show_code)(code);
        }
    }

    async fn session(self: &Arc<Self>, ws: &mut Socket<impl Stream>, local: bool) -> Result<()> {
        send(ws, &ServerMessage::Ready { pc_name: self.pc_name.clone() }).await?;
        let mut updates = self.desktop.snapshot();
        updates.mark_changed();
        let mut wifi = self.wifi.subscribe();
        wifi.mark_changed();
        let mut calendars = self.calendars.info();
        calendars.mark_changed();
        let mut last: Option<Arc<Snapshot>> = None;
        let mut sent_icons = HashSet::new();
        let mut ping = interval(PING_EVERY);
        let mut last_heard = Instant::now();
        let (commands, mut results) = self.start_commands();

        loop {
            tokio::select! {
                changed = updates.changed() => {
                    changed?;
                    let new = updates.borrow_and_update().clone();
                    self.push(ws, last.as_deref(), &new, &mut sent_icons).await?;
                    last = Some(new);
                }
                changed = wifi.changed() => {
                    changed?;
                    let info = wifi.borrow_and_update().clone();
                    let disabled = info.is_none();
                    send(ws, &ServerMessage::Wifi { info }).await?;
                    if disabled && !local {
                        return Ok(()); // Wi-Fi appena disattivato.
                    }
                }
                changed = calendars.changed() => {
                    changed?;
                    let calendar = calendars.borrow_and_update().clone();
                    let now = calendar::now().timestamp_millis();
                    send(ws, &ServerMessage::Calendar { now, zone: calendar::zone().name().into(), calendar }).await?;
                }
                message = ws.next() => {
                    let Some(message) = message else { return Ok(()) };
                    last_heard = Instant::now();
                    match message? {
                        Message::Text(text) => commands(serde_json::from_str(&text)?),
                        Message::Close(_) => return Ok(()),
                        _ => {}
                    }
                }
                Some(answer) = results.recv() => send(ws, &answer).await?,
                _ = ping.tick() => {
                    if last_heard.elapsed() > SILENCE_LIMIT {
                        bail!("il telefono non risponde");
                    }
                    ws.send(Message::Ping(Default::default())).await?;
                }
            }
        }
    }

    /// Dove inviare i comandi e da dove arrivano le risposte. Videocamera, sblocco e schede possono
    /// durare secondi: hanno code proprie, così non fanno aspettare gli altri ma due tocchi
    /// di seguito, come spegni e riaccendi, restano sempre in ordine.
    fn start_commands(self: &Arc<Self>) -> (impl Fn(ClientMessage) + use<D>, UnboundedReceiver<ServerMessage>) {
        let (answers, results) = unbounded_channel();
        let [camera, unlock, tabs, others] = std::array::from_fn(|_| {
            let (queue, queued) = std::sync::mpsc::channel::<ClientMessage>();
            let (server, answers) = (self.clone(), answers.clone());
            spawn_blocking(move || {
                // Finisce quando il telefono si scollega.
                while let Ok(message) = queued.recv() {
                    if let Some(answer) = server.answer(&message) {
                        let _ = answers.send(answer);
                    }
                }
            });
            queue
        });
        let execute = move |message: ClientMessage| {
            let queue = match message {
                ClientMessage::BlockCamera { .. } => &camera,
                ClientMessage::UnlockRequest | ClientMessage::Unlock { .. } => &unlock,
                ClientMessage::Tabs { .. } | ClientMessage::SelectTab { .. } => &tabs,
                _ => &others,
            };
            let _ = queue.send(message);
        };
        (execute, results)
    }

    async fn push(
        &self,
        ws: &mut Socket<impl Stream>,
        old: Option<&Snapshot>,
        new: &Snapshot,
        sent_icons: &mut HashSet<String>,
    ) -> Result<()> {
        if old.is_none_or(|o| (o.locked, o.away) != (new.locked, new.away)) {
            send(ws, &ServerMessage::Status { locked: new.locked, away: new.away }).await?;
        }
        // All'inizio il telefono non ha nulla di tutto questo: si invia solo se c'è.
        let empty = Snapshot::default();
        let before = old.unwrap_or(&empty);
        if before.unlock_key != new.unlock_key {
            send(ws, &ServerMessage::UnlockKey { key: new.unlock_key.clone() }).await?;
        }
        if before.accent != new.accent {
            send(ws, &ServerMessage::Theme { accent: new.accent.clone() }).await?;
        }
        if before.wallpaper != new.wallpaper {
            send(ws, &ServerMessage::Wallpaper { image: new.wallpaper.as_deref().map(str::to_owned) }).await?;
        }
        // Le icone precedono gli elenchi, così il telefono le ha già pronte.
        let favorites = new.favorites.iter().filter_map(|f| f.icon.as_ref());
        for id in favorites.chain(new.windows.iter().filter_map(|w| w.icon.as_ref())) {
            if !sent_icons.contains(id) {
                if let Some(png) = self.desktop.icons().get(id) {
                    send(ws, &ServerMessage::Icon { id: id.clone(), png: png.to_string() }).await?;
                }
                sent_icons.insert(id.clone());
            }
        }
        if old.is_none_or(|o| o.favorites != new.favorites) {
            send(ws, &ServerMessage::Favorites { items: new.favorites.clone() }).await?;
        }
        if old.is_none_or(|o| o.windows != new.windows) {
            send(ws, &ServerMessage::Windows { items: new.windows.clone() }).await?;
        }
        if before.cover != new.cover {
            send(ws, &ServerMessage::Cover { image: new.cover.as_deref().map(str::to_owned) }).await?;
        }
        if before.track != new.track {
            send(ws, &ServerMessage::Media { track: new.track.clone() }).await?;
        }
        if before.volume != new.volume {
            send(ws, &ServerMessage::Volume { volume: new.volume.clone() }).await?;
        }
        if before.capture != new.capture {
            send(ws, &ServerMessage::Capture { capture: new.capture.clone() }).await?;
        }
        if old.is_none_or(|o| o.panel != new.panel) {
            send(ws, &ServerMessage::Panel { panel: new.panel.clone() }).await?;
        }
        Ok(())
    }

    /// Esegue un comando del telefono e restituisce l'eventuale risposta. Può impiegare
    /// secondi: non va chiamato da dove si tiene viva la connessione.
    fn answer(&self, message: &ClientMessage) -> Option<ServerMessage> {
        let snapshot = self.desktop.snapshot().borrow().clone();
        match message {
            ClientMessage::UnlockRequest => {
                let challenge = if snapshot.locked { self.desktop.unlock_challenge() } else { None };
                return Some(ServerMessage::UnlockChallenge { challenge });
            }
            ClientMessage::Unlock { message } => {
                // Dopo un tentativo riuscito lo dirà lo stato del PC.
                let (wrong_password, message) = match self.desktop.unlock(message) {
                    Ok(()) => return None,
                    Err(UnlockError::WrongPassword) => (true, "Password di Windows errata: andrà inserita di nuovo".into()),
                    Err(UnlockError::Other(message)) => (false, message),
                };
                return Some(ServerMessage::UnlockFailed { wrong_password, message });
            }
            // Il telefono lo chiede di continuo: a PC bloccato non è un errore da mostrare.
            ClientMessage::Tabs { .. } if snapshot.locked => return None,
            ClientMessage::Tabs { browser } => {
                let (mut windows, mut problem) = (Vec::new(), None);
                for window in snapshot.windows.iter().filter(|w| w.browser.as_ref() == Some(browser)) {
                    match self.desktop.tabs(window.id) {
                        Ok(tabs) => windows.push(BrowserWindow { id: window.id, tabs }),
                        Err(e) => problem = Some(e),
                    }
                }
                return Some(ServerMessage::Tabs { browser: browser.clone(), windows, problem });
            }
            _ => {}
        }
        let result = if snapshot.locked {
            Err("Il PC è bloccato".to_owned())
        } else {
            match message {
                ClientMessage::Activate { id } => self.perform(&snapshot, Action::Activate, *id),
                ClientMessage::Minimize { id } => self.perform(&snapshot, Action::Minimize, *id),
                ClientMessage::Close { id } => self.perform(&snapshot, Action::Close, *id),
                ClientMessage::Open { id, new_window } => {
                    // Il telefono può avviare solo le app scelte sul PC.
                    if snapshot.favorites.iter().any(|f| f.id == *id) {
                        self.desktop.open(id, *new_window)
                    } else {
                        Err("App non più presente tra le preferite".into())
                    }
                }
                ClientMessage::Press { id } => {
                    // Il pannello può essere cambiato mentre l'utente toccava.
                    if snapshot.panel.iter().flat_map(|p| p.buttons.iter().chain(&p.views)).any(|b| b.id == *id) {
                        self.desktop.press(id)
                    } else {
                        Err("Il programma attivo è cambiato".into())
                    }
                }
                ClientMessage::Media { action } => self.desktop.media(match action {
                    MediaAction::Previous => MediaCommand::Previous,
                    MediaAction::Toggle => MediaCommand::Toggle,
                    MediaAction::Next => MediaCommand::Next,
                }),
                ClientMessage::Volume { level } => self.desktop.media(MediaCommand::Volume(*level)),
                ClientMessage::Mute { muted } => self.desktop.media(MediaCommand::Mute(*muted)),
                ClientMessage::BlockMicrophone { blocked } if snapshot.capture.microphone.is_some() => {
                    self.desktop.media(MediaCommand::BlockMicrophone(*blocked))
                }
                ClientMessage::BlockCamera { blocked } if snapshot.capture.camera.is_some() => {
                    self.desktop.media(MediaCommand::BlockCamera(*blocked))
                }
                ClientMessage::BlockMicrophone { .. } | ClientMessage::BlockCamera { .. } => {
                    Err("La riunione è già terminata".into())
                }
                ClientMessage::SelectTab { id } => {
                    let window = self.desktop.tab_window(id);
                    if snapshot.windows.iter().any(|w| Some(w.id) == window && w.browser.is_some()) {
                        self.desktop.select_tab(id)
                    } else {
                        Err("La finestra non esiste più".into())
                    }
                }
                ClientMessage::ShowDesktop => self.desktop.show_desktop(),
                ClientMessage::Lock => self.desktop.lock(),
                ClientMessage::Hello { .. }
                | ClientMessage::Pair { .. }
                | ClientMessage::UnlockRequest
                | ClientMessage::Tabs { .. }
                | ClientMessage::Unlock { .. } => Ok(()),
            }
        };
        let message = result.err()?;
        log!("comando non riuscito: {message}");
        Some(ServerMessage::Error { message })
    }

    fn perform(&self, snapshot: &Snapshot, action: Action, id: i64) -> Result<(), String> {
        // Windows riusa gli identificativi: si agisce solo su finestre note.
        if !snapshot.windows.iter().any(|w| w.id == id) {
            return Err("La finestra non esiste più".into());
        }
        self.desktop.perform(action, id)
    }
}

/// Una pagina web aperta nel browser del PC può collegarsi a 127.0.0.1, ma
/// invia sempre l'intestazione `Origin`; l'app Android no.
#[allow(clippy::result_large_err)]
fn refuse_browsers(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    if request.headers().contains_key("origin") {
        let mut refusal = ErrorResponse::new(None);
        *refusal.status_mut() = StatusCode::FORBIDDEN;
        return Err(refusal);
    }
    Ok(response)
}

async fn send(ws: &mut Socket<impl Stream>, message: &ServerMessage) -> Result<()> {
    Ok(ws.send(Message::text(serde_json::to_string(message)?)).await?)
}

async fn receive(ws: &mut Socket<impl Stream>) -> Result<Option<ClientMessage>> {
    while let Some(message) = ws.next().await {
        match message? {
            Message::Text(text) => return Ok(Some(serde_json::from_str(&text)?)),
            Message::Close(_) => return Ok(None),
            _ => {}
        }
    }
    Ok(None)
}
