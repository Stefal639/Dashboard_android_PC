use dashboard_pc::desktop::{Action, Desktop, IconStore, MediaCommand, Snapshot, UnlockError};
use dashboard_pc::calendar::{Calendars, FetchError};
use dashboard_pc::pairing::Pairing;
use dashboard_pc::protocol::{BrowserTab, BrowserWindow, Capture, CaptureState, ClientMessage, FavoriteInfo, MediaAction, MediaInfo, PanelButton, PanelInfo, ServerMessage, WindowInfo, VERSION};
use dashboard_pc::server::Server;
use dashboard_pc::settings::{Favorite, Settings};
use futures_util::{SinkExt, StreamExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

struct FakeDesktop {
    state: watch::Sender<Arc<Snapshot>>,
    icons: IconStore,
    calls: Mutex<Vec<(Action, i64)>>,
    opened: Mutex<Vec<(String, bool)>>,
    media: Mutex<Vec<MediaCommand>>,
}

impl Desktop for FakeDesktop {
    fn snapshot(&self) -> watch::Receiver<Arc<Snapshot>> {
        self.state.subscribe()
    }
    fn icons(&self) -> &IconStore {
        &self.icons
    }
    fn perform(&self, action: Action, window: i64) -> Result<(), String> {
        self.calls.lock().unwrap().push((action, window));
        if action == Action::Close { Err("no".into()) } else { Ok(()) }
    }
    fn open(&self, favorite: &str, new_window: bool) -> Result<(), String> {
        self.opened.lock().unwrap().push((favorite.into(), new_window));
        Ok(())
    }
    fn press(&self, button: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push((button.into(), false));
        Ok(())
    }
    fn tabs(&self, window: i64) -> Result<Vec<BrowserTab>, String> {
        Ok(vec![BrowserTab { id: format!("{window}/7"), title: "Posta".into(), active: true }])
    }
    fn tab_window(&self, tab: &str) -> Option<i64> {
        tab.split_once('/')?.0.parse().ok()
    }
    fn select_tab(&self, tab: &str) -> Result<(), String> {
        self.opened.lock().unwrap().push((tab.into(), false));
        Ok(())
    }
    fn media(&self, command: MediaCommand) -> Result<(), String> {
        self.media.lock().unwrap().push(command);
        Ok(())
    }
    fn show_desktop(&self) -> Result<(), String> {
        self.opened.lock().unwrap().push(("desktop".into(), false));
        Ok(())
    }
    fn unlock_challenge(&self) -> Option<String> {
        Some("sfida".into())
    }
    fn unlock(&self, message: &str) -> Result<(), UnlockError> {
        self.opened.lock().unwrap().push((message.into(), false));
        match message {
            "giusta" => Ok(()),
            "lenta" => {
                std::thread::sleep(Duration::from_millis(1500));
                Err(UnlockError::Other("tardi".into()))
            }
            "sbagliata" => Err(UnlockError::WrongPassword),
            _ => Err(UnlockError::Other("no".into())),
        }
    }
    fn lock(&self) -> Result<(), String> {
        self.opened.lock().unwrap().push(("lock".into(), false));
        Ok(())
    }
}

struct Fixture {
    server: Arc<Server<FakeDesktop>>,
    url: String,
    codes: Arc<Mutex<Vec<String>>>,
    path: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn window(id: i64, icon: &str) -> WindowInfo {
    WindowInfo {
        id,
        title: format!("Finestra {id}"),
        app: "App".into(),
        icon: Some(icon.into()),
        active: false,
        minimized: false,
        browser: (id == 2).then(|| "chrome.exe".into()),
    }
}

const CALENDAR: &str = "https://calendar.google.com/calendar/ical/io%40example.com/private-abc/basic.ics";

fn fake_google(url: &str) -> Result<Vec<u8>, FetchError> {
    if url != CALENDAR {
        return Err(FetchError::Status(404));
    }
    let today = chrono::Local::now().format("%Y%m%d");
    Ok(format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Lavoro\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART;VALUE=DATE:{today}\r\nSUMMARY:Fiera\r\nEND:VEVENT\r\nEND:VCALENDAR").into())
}

async fn start(name: &str) -> Fixture {
    let path = std::env::temp_dir().join(format!("dashboard-{}-{name}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let icons = IconStore::default();
    let icon = icons.insert(b"png");
    let favorite =
        FavoriteInfo { id: "Excel".into(), name: "Excel".into(), icon: Some(icon.clone()), open: false, active: false, browser: None };
    let button = PanelButton { id: "a/b/0".into(), label: "Linea".into(), icon: "M0 0".into() };
    let panel = PanelInfo { title: "Inventor".into(), hint: None, buttons: vec![button], views: vec![] };
    let snapshot = Snapshot { panel: Some(panel), favorites: vec![favorite], windows: vec![window(1, &icon), window(2, &icon)], ..Default::default() };
    let codes = Arc::new(Mutex::new(Vec::new()));
    let sink = codes.clone();
    let settings = Arc::new(Settings::load(path.clone()).unwrap());
    let server = Arc::new(Server {
        calendars: Arc::new(Calendars::new(settings.clone(), fake_google)),
        desktop: FakeDesktop { state: watch::Sender::new(Arc::new(snapshot)), icons, calls: Default::default(), opened: Default::default(), media: Default::default() },
        settings,
        pairing: Pairing::default(),
        pc_name: "PC".into(),
        show_code: Box::new(move |c| sink.lock().unwrap().push(c)),
        connected: Default::default(),
        revoked: watch::Sender::new(()),
        wifi: watch::Sender::new(None),
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.clone().run(listener));
    Fixture { server, url, codes, path }
}

struct Phone(WebSocketStream<MaybeTlsStream<TcpStream>>, bool);

impl Phone {
    async fn connect(f: &Fixture, token: Option<String>) -> Self {
        let mut phone = Phone(tokio_tungstenite::connect_async(&f.url).await.unwrap().0, false);
        phone.send(ClientMessage::Hello { version: VERSION, device: "Tel".into(), token }).await;
        phone
    }
    async fn send(&mut self, m: ClientMessage) {
        self.0.send(Message::text(serde_json::to_string(&m).unwrap())).await.unwrap();
    }
    /// Ignora Wi-Fi e calendari, che arrivano in un momento qualsiasi.
    fn without_wifi(self) -> Self {
        Phone(self.0, true)
    }
    /// `None` quando la connessione si chiude.
    async fn recv(&mut self) -> Option<ServerMessage> {
        loop {
            let message = self.recv_any().await;
            if !(self.1 && matches!(message, Some(ServerMessage::Wifi { .. } | ServerMessage::Calendar { .. }))) {
                return message;
            }
        }
    }
    async fn recv_any(&mut self) -> Option<ServerMessage> {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), self.0.next()).await.expect("nessuna risposta") {
                Some(Ok(Message::Text(t))) => return Some(serde_json::from_str(&t).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }
    async fn skip_initial_state(&mut self) {
        let (mut panel, mut wifi, mut calendar) = (false, false, false);
        while !(panel && wifi && calendar) {
            match self.recv().await.unwrap() {
                ServerMessage::Panel { .. } => panel = true,
                ServerMessage::Wifi { .. } => wifi = true,
                ServerMessage::Calendar { .. } => calendar = true,
                _ => {}
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pairs_then_reconnects_with_token() {
    let f = start("pair").await;
    let mut phone = Phone::connect(&f, None).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::PairRequired));
    phone.send(ClientMessage::Pair { code: "x".into() }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::PairFailed { .. })));
    let code = f.codes.lock().unwrap()[0].clone();
    phone.send(ClientMessage::Pair { code }).await;
    let Some(ServerMessage::Paired { token }) = phone.recv().await else { panic!() };
    assert!(!std::fs::read_to_string(&f.path).unwrap().contains(&token), "token salvato in chiaro");

    let mut phone = Phone::connect(&f, Some(token)).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::Ready { pc_name: "PC".into() }));
    let mut phone = phone.without_wifi();
    assert_eq!(phone.recv().await, Some(ServerMessage::Status { locked: false, away: false }));
    // Preferita e finestre condividono l'icona, che viene inviata una volta sola.
    assert!(matches!(phone.recv().await, Some(ServerMessage::Icon { .. })));
    assert!(matches!(phone.recv().await, Some(ServerMessage::Favorites { .. })));
    let Some(ServerMessage::Windows { items }) = phone.recv().await else { panic!() };
    assert_eq!(items.len(), 2);
    assert!(matches!(phone.recv().await, Some(ServerMessage::Panel { panel: Some(_) })));

    f.server.forget_devices().unwrap();
    assert_eq!(phone.recv().await, None, "la revoca deve chiudere la connessione");
}

#[tokio::test(flavor = "multi_thread")]
async fn unpaired_phone_cannot_send_commands() {
    let f = start("unpaired").await;
    let mut phone = Phone::connect(&f, Some("falso".into())).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::PairRequired));
    phone.send(ClientMessage::Activate { id: 1 }).await;
    assert_eq!(phone.recv().await, None);
    assert!(f.server.desktop.calls.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forwards_commands_and_updates() {
    let f = start("commands").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;

    phone.send(ClientMessage::Activate { id: 2 }).await;
    phone.send(ClientMessage::Activate { id: 99 }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    phone.send(ClientMessage::Close { id: 1 }).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::Error { message: "no".into() }));
    assert_eq!(*f.server.desktop.calls.lock().unwrap(), [(Action::Activate, 2), (Action::Close, 1)]);

    phone.send(ClientMessage::Open { id: "Excel".into(), new_window: true }).await;
    phone.send(ClientMessage::Open { id: "cmd.exe".into(), new_window: false }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    phone.send(ClientMessage::Press { id: "a/b/0".into() }).await;
    phone.send(ClientMessage::Press { id: "a/b/1".into() }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    let calls = [("Excel".to_owned(), true), ("a/b/0".to_owned(), false)];
    assert_eq!(*f.server.desktop.opened.lock().unwrap(), calls);

    f.server.desktop.state.send_replace(Arc::new(Snapshot { locked: true, away: true, ..Default::default() }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Status { locked: true, away: true }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Favorites { items: vec![] }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Windows { items: vec![] }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Panel { panel: None }));
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_browsers_and_old_versions() {
    let f = start("refuse").await;
    let mut request = f.url.as_str().into_client_request().unwrap();
    request.headers_mut().insert("origin", "https://example.com".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(request).await.is_err());

    let mut phone = Phone(tokio_tungstenite::connect_async(&f.url).await.unwrap().0, false);
    phone.send(ClientMessage::Hello { version: 999, device: "Tel".into(), token: None }).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::Incompatible { version: VERSION }));
}

#[test]
fn favorites_survive_restart_without_duplicates() {
    let path = std::env::temp_dir().join(format!("dashboard-{}-fav.json", std::process::id()));
    // Un file della versione precedente non ha ancora le preferite.
    std::fs::write(&path, r#"{"devices":[]}"#).unwrap();
    let favorite = |id: &str| Favorite { id: id.into(), name: id.to_uppercase() };
    let settings = Settings::load(path.clone()).unwrap();
    assert!(settings.favorites().is_empty());
    settings.set_favorites(vec![favorite("b"), favorite("a"), favorite("b")]).unwrap();
    assert_eq!(Settings::load(path.clone()).unwrap().favorites(), [favorite("b"), favorite("a")]);
    std::fs::remove_file(path).unwrap();
}

#[allow(deprecated)] // Vedi src/wifi.rs.
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Accetta solo il certificato con l'impronta attesa, come fa l'app Android.
#[derive(Debug)]
struct Pinned(String);

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        use sha2::{Digest, Sha256};
        let found: String = Sha256::digest(certificate).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(found, self.0);
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, certificate, signature, &algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &rustls::pki_types::CertificateDer<'_>,
        signature: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, &algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        provider().signature_verification_algorithms.supported_schemes()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wifi_is_encrypted_and_only_for_paired_phones() {
    let f = start("wifi").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    tokio::spawn(dashboard_pc::wifi::run(f.server.clone(), f.server.settings.clone(), 0));
    let mut info = f.server.wifi.subscribe();
    assert!(info.borrow().is_none(), "di norma è spento");
    f.server.settings.set_wifi(true).unwrap();
    let wifi = info.wait_for(Option::is_some).await.unwrap().clone().unwrap();

    let connect = async |token: Option<String>| {
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned(wifi.fingerprint.clone())))
            .with_no_client_auth();
        let tcp = TcpStream::connect(("127.0.0.1", wifi.port)).await.unwrap();
        let name = "dashboardpc.local".try_into().unwrap();
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await.unwrap();
        let (mut ws, _) = tokio_tungstenite::client_async("wss://dashboardpc.local", tls).await.unwrap();
        let hello = ClientMessage::Hello { version: VERSION, device: "Tel".into(), token };
        ws.send(Message::text(serde_json::to_string(&hello).unwrap())).await.unwrap();
        let Message::Text(reply) = ws.next().await.unwrap().unwrap() else { panic!() };
        (serde_json::from_str::<ServerMessage>(&reply).unwrap(), ws)
    };
    assert_eq!(connect(None).await.0, ServerMessage::Unpaired);
    assert!(f.codes.lock().unwrap().is_empty(), "via Wi-Fi non si deve poter chiedere un codice");
    let (reply, mut phone) = connect(Some(token)).await;
    assert!(matches!(reply, ServerMessage::Ready { .. }));

    f.server.settings.set_wifi(false).unwrap();
    info.wait_for(Option::is_none).await.unwrap();
    let closed = async { while let Some(Ok(_)) = phone.next().await {} };
    tokio::time::timeout(Duration::from_secs(5), closed).await.expect("il telefono resta collegato");
    assert!(TcpStream::connect(("127.0.0.1", wifi.port)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_track_and_cover_only_when_they_change() {
    let f = start("media").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;
    let change = |playing: bool, cover: &str| {
        f.server.desktop.state.send_modify(|s| {
            let mut new = (**s).clone();
            new.track = Some(MediaInfo {
                title: "Brano".into(),
                artist: "Artista".into(),
                playing,
                can_previous: false,
                can_next: true,
            });
            new.cover = Some(cover.into());
            *s = Arc::new(new);
        })
    };
    change(true, "AAAA");
    assert_eq!(phone.recv().await, Some(ServerMessage::Cover { image: Some("AAAA".into()) }));
    assert!(matches!(phone.recv().await, Some(ServerMessage::Media { track: Some(t) }) if t.playing));
    change(false, "AAAA");
    assert!(matches!(phone.recv().await, Some(ServerMessage::Media { track: Some(t) }) if !t.playing));

    phone.send(ClientMessage::Media { action: MediaAction::Next }).await;
    phone.send(ClientMessage::Volume { level: 30 }).await;
    phone.send(ClientMessage::Close { id: 999 }).await; // La risposta segna che i precedenti sono arrivati.
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    assert_eq!(*f.server.desktop.media.lock().unwrap(), [MediaCommand::Next, MediaCommand::Volume(30)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn camera_can_be_blocked_only_while_offered() {
    let f = start("capture").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;
    phone.send(ClientMessage::BlockCamera { blocked: true }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));

    let capture = Capture { microphone: None, camera: Some(CaptureState { in_use: true, blocked: false }) };
    f.server.desktop.state.send_modify(|s| *s = Arc::new(Snapshot { capture: capture.clone(), ..(**s).clone() }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Capture { capture }));
    // Tocchi ravvicinati: l'ultimo deve avere l'ultima parola.
    let taps = [true, false, true, false];
    for blocked in taps {
        phone.send(ClientMessage::BlockCamera { blocked }).await;
    }
    phone.send(ClientMessage::ShowDesktop).await;
    phone.send(ClientMessage::Lock).await;
    phone.send(ClientMessage::BlockMicrophone { blocked: true }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    // La videocamera ha una coda sua: la risposta agli altri comandi può arrivare prima.
    let start = std::time::Instant::now();
    while f.server.desktop.media.lock().unwrap().len() < taps.len() && start.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*f.server.desktop.media.lock().unwrap(), taps.map(MediaCommand::BlockCamera));
    assert_eq!(*f.server.desktop.opened.lock().unwrap(), [("desktop".to_owned(), false), ("lock".to_owned(), false)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_tabs_only_of_browsers() {
    let f = start("tabs").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;
    phone.send(ClientMessage::Tabs { browser: "chrome.exe".into() }).await;
    let tab = BrowserTab { id: "2/7".into(), title: "Posta".into(), active: true };
    let windows = vec![BrowserWindow { id: 2, tabs: vec![tab] }];
    assert_eq!(phone.recv().await, Some(ServerMessage::Tabs { browser: "chrome.exe".into(), windows, problem: None }));
    phone.send(ClientMessage::SelectTab { id: "2/7".into() }).await;
    for id in ["1/7", "9/7", "boh"] {
        phone.send(ClientMessage::SelectTab { id: id.into() }).await;
        assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    }
    assert_eq!(*f.server.desktop.opened.lock().unwrap(), [("2/7".to_owned(), false)]);

    f.server.desktop.state.send_modify(|s| *s = Arc::new(Snapshot { locked: true, ..(**s).clone() }));
    assert!(matches!(phone.recv().await, Some(ServerMessage::Status { locked: true, .. })));
    phone.send(ClientMessage::Tabs { browser: "chrome.exe".into() }).await;
    phone.send(ClientMessage::SelectTab { id: "2/7".into() }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn relays_unlocking_only_while_locked() {
    let f = start("unlock").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;
    phone.send(ClientMessage::UnlockRequest).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::UnlockChallenge { challenge: None }));

    f.server.desktop.state.send_modify(|s| *s = Arc::new(Snapshot { unlock_key: Some("chiave".into()), locked: true, ..(**s).clone() }));
    assert!(matches!(phone.recv().await, Some(ServerMessage::Status { locked: true, .. })));
    assert_eq!(phone.recv().await, Some(ServerMessage::UnlockKey { key: Some("chiave".into()) }));
    phone.send(ClientMessage::UnlockRequest).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::UnlockChallenge { challenge: Some("sfida".into()) }));
    phone.send(ClientMessage::Unlock { message: "giusta".into() }).await;
    phone.send(ClientMessage::Unlock { message: "sbagliata".into() }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::UnlockFailed { wrong_password: true, .. })));
    phone.send(ClientMessage::Unlock { message: "altro".into() }).await;
    assert_eq!(phone.recv().await, Some(ServerMessage::UnlockFailed { wrong_password: false, message: "no".into() }));

    // Un'operazione lunga non deve fermare il resto, altrimenti il telefono si scollega.
    phone.send(ClientMessage::Unlock { message: "lenta".into() }).await;
    phone.send(ClientMessage::Close { id: 999 }).await;
    assert!(matches!(phone.recv().await, Some(ServerMessage::Error { .. })));
    assert_eq!(phone.recv().await, Some(ServerMessage::UnlockFailed { wrong_password: false, message: "tardi".into() }));
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_events_of_added_calendars() {
    let f = start("calendar").await;
    let token = f.server.settings.add_device("Tel").unwrap();
    let mut phone = Phone::connect(&f, Some(token)).await;
    phone.skip_initial_state().await;

    let calendars = &f.server.calendars;
    assert!(calendars.add("https://calendar.google.com/calendar/u/0/r").unwrap_err().contains("Indirizzo segreto"));
    assert!(calendars.add(&CALENDAR.replace("abc", "errato")).unwrap_err().contains("copialo di nuovo"));
    calendars.add(&format!(" {CALENDAR}\n")).unwrap();
    assert!(calendars.add(CALENDAR).is_err(), "doppione");
    let Some(ServerMessage::Calendar { now, calendar, .. }) = phone.recv().await else { panic!() };
    assert!(calendar.configured && now > 0);
    assert_eq!(calendar.events.iter().map(|e| (e.title.as_str(), e.all_day)).collect::<Vec<_>>(), [("Fiera", true)]);
    assert_eq!(calendars.status()[0].name, "Lavoro");
    assert!(!calendars.refresh());

    calendars.remove(0).unwrap();
    let Some(ServerMessage::Calendar { calendar, .. }) = phone.recv().await else { panic!() };
    assert!(!calendar.configured && calendar.events.is_empty());
}
