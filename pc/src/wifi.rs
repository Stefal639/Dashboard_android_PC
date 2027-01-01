//! Collegamento via Wi-Fi, alternativo al cavo.
//!
//! È disattivato finché l'utente non lo abilita. Il traffico è cifrato (TLS) con
//! un certificato creato su questo PC: il telefono ne riceve l'impronta tramite
//! il cavo USB e poi accetta solo quello. Via Wi-Fi non ci si può abbinare.

use crate::desktop::Desktop;
use crate::log;
use crate::server::Server;
use crate::settings::Settings;
use anyhow::{Context, Result};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

pub const PORT: u16 = 38918;
const TLS_LIMIT: Duration = Duration::from_secs(10);
const REFRESH: Duration = Duration::from_secs(15);

/// Ciò che serve al telefono per collegarsi senza cavo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WifiInfo {
    /// Indirizzi da provare in ordine.
    pub hosts: Vec<String>,
    pub port: u16,
    /// SHA-256 del certificato, in esadecimale.
    pub fingerprint: String,
}

/// Chiave privata e certificato, conservati nelle impostazioni.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identity {
    certificate: String,
    key: String,
}

impl Identity {
    fn create() -> Result<Self> {
        use base64::Engine;
        let encode = |data: &[u8]| base64::engine::general_purpose::STANDARD.encode(data);
        let made = rcgen::generate_simple_self_signed(vec!["dashboardpc.local".into()])?;
        Ok(Self { certificate: encode(made.cert.der()), key: encode(&made.signing_key.serialize_der()) })
    }

    fn decode(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        use base64::Engine;
        let decode = |text: &str| base64::engine::general_purpose::STANDARD.decode(text);
        Ok((decode(&self.certificate)?, decode(&self.key)?))
    }
}

/// Apre e chiude il server secondo le impostazioni, pubblicando in `info` i
/// dati per il telefono.
pub async fn run<D: Desktop>(server: Arc<Server<D>>, settings: Arc<Settings>, port: u16) {
    let mut enabled = settings.wifi();
    loop {
        if !*enabled.borrow_and_update() {
            server.wifi.send_replace(None);
            if enabled.changed().await.is_err() {
                return;
            }
            continue;
        }
        tokio::select! {
            result = listen(server.clone(), &settings, port) => {
                if let Err(e) = result {
                    log!("Wi-Fi: {e:#}");
                }
                server.wifi.send_replace(None);
                tokio::time::sleep(REFRESH).await;
            }
            _ = enabled.changed() => log!("Wi-Fi disattivato"),
        }
    }
}

async fn listen<D: Desktop>(server: Arc<Server<D>>, settings: &Settings, port: u16) -> Result<()> {
    let identity = settings.identity(Identity::create)?;
    let (certificate, key) = identity.decode()?;
    let fingerprint = Sha256::digest(&certificate).iter().map(|b| format!("{b:02x}")).collect::<String>();
    // `ring` è segnalato come superato solo perché privo di algoritmi post-quantum;
    // l'alternativa richiederebbe altri compilatori per creare il programma.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(certificate)], PrivatePkcs8KeyDer::from(key).into())?;
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .with_context(|| format!("porta {port} non disponibile"))?;
    let port = listener.local_addr()?.port();
    log!("Wi-Fi attivo sulla porta {port}");

    let mut refresh = tokio::time::interval(REFRESH);
    loop {
        tokio::select! {
            // L'indirizzo può cambiare, per esempio passando a un'altra rete.
            _ = refresh.tick() => publish(&server.wifi, &fingerprint, port, &server.pc_name),
            connection = listener.accept() => {
                let Ok((stream, _)) = connection else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                let (acceptor, server) = (acceptor.clone(), server.clone());
                tokio::spawn(async move {
                    let _ = stream.set_nodelay(true);
                    if let Ok(Ok(stream)) = tokio::time::timeout(TLS_LIMIT, acceptor.accept(stream)).await {
                        server.handle_connection(stream, false).await;
                    }
                });
            }
        }
    }
}

fn publish(info: &watch::Sender<Option<WifiInfo>>, fingerprint: &str, port: u16, pc_name: &str) {
    let mut hosts: Vec<String> = local_address().into_iter().map(|a| a.to_string()).collect();
    hosts.push(format!("{}.local", pc_name.to_lowercase()));
    let new = Some(WifiInfo { hosts, port, fingerprint: fingerprint.to_owned() });
    info.send_if_modified(|old| {
        let changed = *old != new;
        *old = new;
        changed
    });
}

/// L'indirizzo usato per raggiungere la rete. Non viene inviato alcun pacchetto.
fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    socket.local_addr().ok().map(|a| a.ip()).filter(|a| !a.is_loopback())
}
