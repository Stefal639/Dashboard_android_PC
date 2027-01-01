//! Collegamento USB: chiede ad `adb` di inoltrare la porta del telefono al PC.
//!
//! Si parla direttamente con il server adb locale (porta 5037); il programma
//! `adb.exe` serve solo per avviare quel server quando non è in esecuzione.

use crate::log;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};

const ADB_SERVER: &str = "127.0.0.1:5037";
const POLL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Default)]
pub enum UsbStatus {
    #[default]
    Searching,
    AdbMissing,
    NoDevice,
    /// Il telefono è collegato ma non ha ancora autorizzato questo PC.
    Unauthorized,
    Forwarded,
    Failed(String),
}

/// Ciclo infinito che mantiene attivo l'inoltro per ogni telefono collegato.
pub async fn run(port: u16, status: Arc<watch::Sender<UsbStatus>>) {
    loop {
        let new = check(port).await;
        status.send_if_modified(|old| {
            let changed = *old != new;
            if changed {
                log!("USB: {new:?}");
                *old = new;
            }
            changed
        });
        sleep(POLL).await;
    }
}

async fn check(port: u16) -> UsbStatus {
    let devices = match devices(ADB_SERVER).await {
        Ok(devices) => devices,
        Err(_) => {
            let Some(adb) = find_adb() else { return UsbStatus::AdbMissing };
            if let Err(e) = start_server(adb).await {
                return UsbStatus::Failed(e);
            }
            match devices(ADB_SERVER).await {
                Ok(devices) => devices,
                Err(e) => return UsbStatus::Failed(e.to_string()),
            }
        }
    };
    let mut status = UsbStatus::NoDevice;
    for (serial, state) in devices {
        match state.as_str() {
            // L'operazione è idempotente: ripeterla copre anche un telefono
            // scollegato e ricollegato tra un controllo e l'altro.
            "device" => match reverse(ADB_SERVER, &serial, port).await {
                Ok(()) => status = UsbStatus::Forwarded,
                Err(e) if status != UsbStatus::Forwarded => status = UsbStatus::Failed(e.to_string()),
                Err(_) => {}
            },
            "unauthorized" if status == UsbStatus::NoDevice => status = UsbStatus::Unauthorized,
            _ => {}
        }
    }
    status
}

async fn devices(server: &str) -> std::io::Result<Vec<(String, String)>> {
    with_timeout(async {
        let mut s = TcpStream::connect(server).await?;
        request(&mut s, "host:devices").await?;
        let list = read_block(&mut s).await?;
        Ok(list
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(serial, state)| (serial.to_owned(), state.to_owned()))
            .collect())
    })
    .await
}

async fn reverse(server: &str, serial: &str, port: u16) -> std::io::Result<()> {
    with_timeout(async {
        let mut s = TcpStream::connect(server).await?;
        request(&mut s, &format!("host:transport:{serial}")).await?;
        request(&mut s, &format!("reverse:forward:tcp:{port};tcp:{port}")).await?;
        // Il primo OKAY apre il servizio, il secondo ne comunica l'esito.
        read_status(&mut s).await
    })
    .await
}

async fn with_timeout<T>(f: impl Future<Output = std::io::Result<T>>) -> std::io::Result<T> {
    timeout(Duration::from_secs(5), f).await?
}

async fn request(s: &mut TcpStream, service: &str) -> std::io::Result<()> {
    s.write_all(format!("{:04x}{service}", service.len()).as_bytes()).await?;
    read_status(s).await
}

async fn read_status(s: &mut TcpStream) -> std::io::Result<()> {
    let mut status = [0u8; 4];
    s.read_exact(&mut status).await?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => Err(std::io::Error::other(read_block(s).await?)),
        _ => Err(std::io::Error::other("risposta inattesa da adb")),
    }
}

async fn read_block(s: &mut TcpStream) -> std::io::Result<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).await?;
    let len = std::str::from_utf8(&len)
        .ok()
        .and_then(|l| usize::from_str_radix(l, 16).ok())
        .ok_or_else(|| std::io::Error::other("risposta inattesa da adb"))?;
    let mut data = vec![0; len];
    s.read_exact(&mut data).await?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

fn find_adb() -> Option<PathBuf> {
    let name = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        dirs.push(dir.join("platform-tools"));
        dirs.push(dir);
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(local.join(r"Android\Sdk\platform-tools"));
        dirs.push(local.join(r"Microsoft\WinGet\Links"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

async fn start_server(adb: PathBuf) -> Result<(), String> {
    let run = move || {
        let mut cmd = std::process::Command::new(adb);
        cmd.arg("start-server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.status()
    };
    match tokio::task::spawn_blocking(run).await {
        Ok(Ok(s)) if s.success() => Ok(()),
        Ok(Ok(s)) => Err(format!("adb start-server: {s}")),
        Ok(Err(e)) => Err(format!("adb: {e}")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Finto server adb: per ogni connessione legge le richieste e risponde.
    async fn fake(script: Vec<(&'static str, &'static str)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            for (expected, reply) in script {
                assert_eq!(read_block(&mut s).await.unwrap(), expected);
                s.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        addr
    }

    #[tokio::test]
    async fn lists_devices() {
        let server = fake(vec![("host:devices", "OKAY001dABC\tdevice\nXYZ1\tunauthorized\n")]).await;
        let list = devices(&server).await.unwrap();
        assert_eq!(list[0], ("ABC".into(), "device".into()));
        assert_eq!(list[1], ("XYZ1".into(), "unauthorized".into()));
    }

    #[tokio::test]
    async fn forwards_port() {
        let server =
            fake(vec![("host:transport:ABC", "OKAY"), ("reverse:forward:tcp:7;tcp:7", "OKAYOKAY")]).await;
        reverse(&server, "ABC", 7).await.unwrap();
    }

    #[tokio::test]
    async fn reports_adb_errors() {
        let server = fake(vec![("host:transport:ABC", "FAIL0004boom")]).await;
        assert_eq!(reverse(&server, "ABC", 7).await.unwrap_err().to_string(), "boom");
    }
}
