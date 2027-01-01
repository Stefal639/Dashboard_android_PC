//! Il canale da cui DashboardPC consegna il messaggio cifrato del telefono.
//!
//! A ogni collegamento si invia la sfida corrente; chi si collega può chiudere subito,
//! se gli serviva solo quella, oppure rispondere con il messaggio e attendere l'esito.

use crate::crypto::{self, CHALLENGE, MESSAGE};
use crate::{PIPE, provider, reply, store};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::core::{Error, HSTRING, Result, w};

const RESULT_LIMIT: Duration = Duration::from_secs(8);

/// Un solo thread per tutta la vita del processo.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("sblocco".into()).spawn(|| {
            loop {
                if let Err(e) = serve() {
                    store::add_trace(&format!("canale {:08x}", e.code().0));
                }
                // Un'altra sessione di Windows può avere il canale.
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    });
}

struct Pipe(HANDLE);

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn create() -> Result<Pipe> {
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // Chi è seduto al PC può usarlo, ma non sostituirsi a noi.
        let access = w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
        ConvertStringSecurityDescriptorToSecurityDescriptorW(access, SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            ..Default::default()
        };
        let pipe = CreateNamedPipeW(
            &HSTRING::from(PIPE),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1024,
            1024,
            0,
            Some(&attributes),
        );
        let error = Error::from_thread();
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        if pipe.is_invalid() { Err(error) } else { Ok(Pipe(pipe)) }
    }
}

fn serve() -> Result<()> {
    let pipe = create()?;
    store::add_trace("canale pronto");
    let mut challenge = new_challenge()?;
    loop {
        unsafe {
            if let Err(e) = ConnectNamedPipe(pipe.0, None)
                && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
            {
                return Err(e);
            }
            if answer(pipe.0, &challenge).unwrap_or(true) {
                challenge = new_challenge()?;
            }
            let _ = DisconnectNamedPipe(pipe.0);
        }
    }
}

fn new_challenge() -> Result<[u8; CHALLENGE]> {
    let mut challenge = [0; CHALLENGE];
    getrandom::fill(&mut challenge).map_err(|_| Error::empty())?;
    Ok(challenge)
}

/// Vero se la sfida è stata consumata.
unsafe fn answer(pipe: HANDLE, challenge: &[u8; CHALLENGE]) -> Result<bool> {
    unsafe {
        WriteFile(pipe, Some(challenge), None, None)?;
        let mut message = [0u8; MESSAGE];
        let mut filled = 0;
        while filled < MESSAGE {
            let mut read = 0;
            if ReadFile(pipe, Some(&mut message[filled..]), Some(&mut read), None).is_err() || read == 0 {
                return Ok(filled > 0);
            }
            filled += read as usize;
        }
        if provider::is_blocked() {
            store::add_trace("in attesa della tastiera");
            WriteFile(pipe, Some(&[reply::REFUSED]), None, None)?;
            FlushFileBuffers(pipe)?;
            return Ok(true);
        }
        let password = store::private_key().and_then(|key| crypto::open(&key, challenge, &message));
        let result = match password {
            Some(password) => {
                store::add_trace("password ricevuta");
                let result = provider::submit(&password).recv_timeout(RESULT_LIMIT).unwrap_or(reply::TIMEOUT);
                provider::finish(result);
                result
            }
            None => reply::INVALID,
        };
        if result != reply::UNLOCKED {
            provider::refresh(); // Torna invisibile.
        }
        store::add_trace(&format!("esito {result}"));
        WriteFile(pipe, Some(&[result]), None, None)?;
        // Altrimenti la chiusura cancellerebbe la risposta non ancora letta.
        FlushFileBuffers(pipe)?;
        Ok(true)
    }
}
