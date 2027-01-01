use dashboard_pc::desktop::{Action, Desktop, IconStore, Snapshot};
use dashboard_pc::pairing::Pairing;
use dashboard_pc::protocol::{ClientMessage, FavoriteInfo, ServerMessage, WindowInfo, VERSION};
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
    }
}

async fn start(name: &str) -> Fixture {
    let path = std::env::temp_dir().join(format!("dashboard-{}-{name}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let icons = IconStore::default();
    let icon = icons.insert(b"png");
    let favorite =
        FavoriteInfo { id: "Excel".into(), name: "Excel".into(), icon: Some(icon.clone()), open: false, active: false };
    let snapshot = Snapshot { favorites: vec![favorite], windows: vec![window(1, &icon), window(2, &icon)], ..Default::default() };
    let codes = Arc::new(Mutex::new(Vec::new()));
    let sink = codes.clone();
    let server = Arc::new(Server {
        desktop: FakeDesktop { state: watch::Sender::new(Arc::new(snapshot)), icons, calls: Default::default(), opened: Default::default() },
        settings: Arc::new(Settings::load(path.clone()).unwrap()),
        pairing: Pairing::default(),
        pc_name: "PC".into(),
        show_code: Box::new(move |c| sink.lock().unwrap().push(c)),
        connected: Default::default(),
        revoked: watch::Sender::new(()),
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.clone().run(listener));
    Fixture { server, url, codes, path }
}

struct Phone(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Phone {
    async fn connect(f: &Fixture, token: Option<String>) -> Self {
        let mut phone = Phone(tokio_tungstenite::connect_async(&f.url).await.unwrap().0);
        phone.send(ClientMessage::Hello { version: VERSION, device: "Tel".into(), token }).await;
        phone
    }
    async fn send(&mut self, m: ClientMessage) {
        self.0.send(Message::text(serde_json::to_string(&m).unwrap())).await.unwrap();
    }
    /// `None` quando la connessione si chiude.
    async fn recv(&mut self) -> Option<ServerMessage> {
        loop {
            match tokio::time::timeout(Duration::from_secs(5), self.0.next()).await.expect("nessuna risposta") {
                Some(Ok(Message::Text(t))) => return Some(serde_json::from_str(&t).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }
    async fn skip_initial_state(&mut self) {
        while !matches!(self.recv().await.unwrap(), ServerMessage::Windows { .. }) {}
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
    assert_eq!(phone.recv().await, Some(ServerMessage::Status { locked: false, away: false }));
    // Preferita e finestre condividono l'icona, che viene inviata una volta sola.
    assert!(matches!(phone.recv().await, Some(ServerMessage::Icon { .. })));
    assert!(matches!(phone.recv().await, Some(ServerMessage::Favorites { .. })));
    let Some(ServerMessage::Windows { items }) = phone.recv().await else { panic!() };
    assert_eq!(items.len(), 2);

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
    assert_eq!(*f.server.desktop.opened.lock().unwrap(), [("Excel".to_owned(), true)]);

    f.server.desktop.state.send_replace(Arc::new(Snapshot { locked: true, away: true, ..Default::default() }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Status { locked: true, away: true }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Favorites { items: vec![] }));
    assert_eq!(phone.recv().await, Some(ServerMessage::Windows { items: vec![] }));
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_browsers_and_old_versions() {
    let f = start("refuse").await;
    let mut request = f.url.as_str().into_client_request().unwrap();
    request.headers_mut().insert("origin", "https://example.com".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(request).await.is_err());

    let mut phone = Phone(tokio_tungstenite::connect_async(&f.url).await.unwrap().0);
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
