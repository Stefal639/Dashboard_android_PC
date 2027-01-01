//! Sblocco del PC con l'impronta registrata sul telefono (vedi `unlock/src/lib.rs`).
//! Da qui passano solo messaggi cifrati: il programma non vede mai la password.

use super::elevation;
use crate::desktop::UnlockError;
use crate::log;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dashboard_unlock::{PIPE, crypto, reply, store};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{Error, HRESULT, PWSTR, Result};

const INSTALL: &str = "--installa-sblocco";
const REMOVE: &str = "--rimuovi-sblocco";
static DLL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/unlock.dll"));
/// Più di quanto la schermata di blocco attenda Windows.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// Un antivirus interviene entro pochi istanti.
const STAYS_FOR: Duration = Duration::from_secs(3);

/// Da chiamare all'avvio: `Some` se il programma è stato aperto solo per questo.
pub fn run_as_admin(arguments: &[String]) -> Option<i32> {
    let result = match arguments {
        [command, sid] if command == INSTALL => store::install(DLL, sid),
        [command] if command == REMOVE => store::remove(),
        _ => return None,
    };
    Some(result.map_or_else(|e| e.code().0, |()| 0))
}

/// Attiva o disattiva lo sblocco, con il consenso dell'utente.
pub fn request(enabled: bool) -> std::result::Result<(), String> {
    let arguments = if enabled { format!("{INSTALL} {}", user()?) } else { REMOVE.to_owned() };
    let code = elevation::run(&arguments)?;
    log_state();
    if code != 0 {
        let reason = Error::from_hresult(HRESULT(code as i32)).message();
        return Err(format!("Windows non ha permesso di completare l'operazione: {reason} ({code:#x})"));
    }
    let start = Instant::now();
    while enabled && start.elapsed() < STAYS_FOR {
        if key().is_none() {
            log_state();
            let detected = defender_report();
            log!("rilevamenti dell'antivirus: {detected:?}");
            return Err(match detected {
                Some(_) => "L'antivirus di Windows ha rimosso il componente di sblocco: lo trovi in Sicurezza di Windows → Cronologia protezione".into(),
                None => "Il componente di sblocco è stato rimosso subito dopo l'installazione, di solito da un antivirus: controlla la sua cronologia".into(),
            });
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

/// Annota nel registro che cosa è installato, per capire se qualcosa lo ha tolto.
pub fn log_state() {
    match user() {
        Ok(sid) => log!("sblocco installato: {}", store::describe(&sid)),
        Err(e) => log!("{e}"),
    }
}

/// Le voci dell'antivirus di Windows che riguardano questo programma, se ce ne sono.
pub fn defender_report() -> Option<String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("wevtutil.exe")
        .args(["qe", "Microsoft-Windows-Windows Defender/Operational", "/c:20", "/rd:true", "/f:text"])
        .arg("/q:*[System[(EventID=1116 or EventID=1117 or EventID=1121 or EventID=1123)]]")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text.split("Event[").filter(|e| e.contains("DashboardPC")).flat_map(str::lines).map(str::trim).collect();
    let report: String = lines.join(" | ").chars().take(1500).collect();
    (!report.is_empty()).then_some(report)
}

/// La chiave con cui il telefono cifra la password, se lo sblocco è attivo.
pub fn key() -> Option<String> {
    store::public_key(&user().ok()?).map(|k| STANDARD.encode(k))
}

/// L'identificativo dell'utente che usa il programma.
pub fn user() -> std::result::Result<String, String> {
    static USER: OnceLock<std::result::Result<String, String>> = OnceLock::new();
    USER.get_or_init(|| read_user().map_err(|e| format!("Utente non riconosciuto: {}", e.message()))).clone()
}

fn read_user() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // Allineato come richiede TOKEN_USER.
        let mut buffer = [0u64; 64];
        let (data, mut size) = (Some(buffer.as_mut_ptr().cast()), 0);
        let result = GetTokenInformation(token, TokenUser, data, size_of_val(&buffer) as u32, &mut size);
        let _ = CloseHandle(token);
        result?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let sid = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        sid.map_err(|_| windows::core::Error::empty())
    }
}

/// Si collega alla schermata di blocco; senza messaggio chiede solo la sfida.
fn exchange(message: Option<Vec<u8>>) -> std::io::Result<(Vec<u8>, Option<u8>)> {
    let (sender, result) = mpsc::channel();
    // Il canale non ha limiti di tempo propri.
    std::thread::spawn(move || {
        let _ = sender.send((|| {
            // 0: chi risponde non può agire a nostro nome.
            let mut pipe = OpenOptions::new().read(true).write(true).security_qos_flags(0).open(PIPE)?;
            let mut challenge = vec![0; crypto::CHALLENGE];
            pipe.read_exact(&mut challenge)?;
            let Some(message) = message else { return Ok((challenge, None)) };
            pipe.write_all(&message)?;
            let mut answer = [0];
            // Una volta sbloccato il PC, la schermata può chiudersi senza rispondere.
            let answer = pipe.read_exact(&mut answer).map_or(reply::UNLOCKED, |()| answer[0]);
            Ok((challenge, Some(answer)))
        })());
    });
    result.recv_timeout(ANSWER_LIMIT).unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
}

/// La sfida per il prossimo messaggio; `None` se la schermata di blocco non è ancora pronta.
pub fn challenge() -> Option<String> {
    exchange(None).ok().map(|(challenge, _)| STANDARD.encode(challenge))
}

/// Consegna il messaggio cifrato del telefono e attende l'esito.
pub fn unlock(message: &str) -> std::result::Result<(), UnlockError> {
    let other = |text: &str| Err(UnlockError::Other(text.into()));
    let Some(message) = STANDARD.decode(message).ok().filter(|m| m.len() == crypto::MESSAGE) else {
        return other("Messaggio di sblocco non valido");
    };
    let result = exchange(Some(message));
    log!("sblocco: {:?}; passi: {}", result.as_ref().map(|r| r.1), store::trace());
    match result {
        Ok((_, Some(reply::UNLOCKED))) => Ok(()),
        Ok((_, Some(reply::WRONG_PASSWORD))) => Err(UnlockError::WrongPassword),
        Ok((_, Some(reply::REFUSED))) => other("Windows non ha accettato l'accesso: questa volta sblocca il PC dalla tastiera"),
        Ok((_, Some(reply::INVALID))) => other("Sblocco non riuscito, riprova"),
        _ => other("La schermata di blocco non ha risposto, riprova"),
    }
}
