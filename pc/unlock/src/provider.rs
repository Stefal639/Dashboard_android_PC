//! Metodo di accesso per la schermata di blocco. Resta invisibile finché dal telefono non
//! arriva una password: a quel punto la presenta a Windows come se fosse stata digitata.

#![allow(non_snake_case)]

use crate::{CLSID, pipe, reply, store};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, HANDLE, NTSTATUS, S_FALSE,
};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Security::Authentication::Identity::{
    KERB_INTERACTIVE_UNLOCK_LOGON, KerbInteractiveLogon, KerbWorkstationUnlockLogon, LSA_STRING, LSA_UNICODE_STRING,
    LsaConnectUntrusted, LsaDeregisterLogonProcess, LsaLookupAuthenticationPackage,
};
use windows::Win32::Security::Credentials::{
    CRED_PACK_ID_PROVIDER_CREDENTIALS, CRED_PACK_PROTECTED_CREDENTIALS, CredPackAuthenticationBufferW,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Identity_QualifiedUserName;
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows::Win32::UI::Shell::*;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PSTR, PWSTR, Ref, Result, implement};
use zeroize::Zeroizing;

const STATUS_LOGON_FAILURE: NTSTATUS = NTSTATUS(0xC000006Du32 as i32);
const STATUS_WRONG_PASSWORD: NTSTATUS = NTSTATUS(0xC000006Au32 as i32);
/// Se la schermata di blocco si chiude più volte di fila appena caricato questo
/// modulo, ci si fa da parte: PIN e password devono restare sempre utilizzabili.
const MAX_FAILED_STARTS: u32 = 8;
const HEALTHY_AFTER: Duration = Duration::from_secs(4);
const FIELD_LABEL: &str = "Sblocco dal telefono";

struct Events(ICredentialProviderEvents, usize);
// Windows prevede che l'avviso arrivi da un altro thread, come nei suoi esempi.
unsafe impl Send for Events {}

#[derive(Default)]
struct State {
    password: Option<Zeroizing<Vec<u16>>>,
    result: Option<Sender<u8>>,
    events: Option<Events>,
}

static STATE: Mutex<State> = Mutex::new(State { password: None, result: None, events: None });

/// Dopo un rifiuto Windows mostra un avviso e attende OK dalla tastiera: una password
/// consegnata adesso verrebbe usata solo allora, da chiunque lo prema.
static BLOCKED: AtomicBool = AtomicBool::new(false);

pub fn is_blocked() -> bool {
    BLOCKED.load(Ordering::SeqCst)
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Presenta la password a Windows; l'esito arriva dal canale restituito.
pub fn submit(password: &str) -> Receiver<u8> {
    let (sender, receiver) = channel();
    let mut state = state();
    state.password = Some(Zeroizing::new(password.encode_utf16().chain([0]).collect()));
    state.result = Some(sender);
    drop(state);
    refresh();
    receiver
}

/// Windows ricontrolla se c'è una password da presentare.
pub fn refresh() {
    let events = state().events.as_ref().map(|e| (e.0.clone(), e.1));
    if let Some((events, context)) = events {
        let _ = unsafe { events.CredentialsChanged(context) };
    }
}

/// Chiude il tentativo. Se Windows ha preso la password senza accettarla, non se ne
/// presentano altre finché la schermata di blocco non riparte.
pub fn finish(result: u8) {
    let mut state = state();
    let taken = state.password.take().is_none();
    state.result = None;
    if taken && result != reply::UNLOCKED {
        BLOCKED.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct User {
    sid: String,
    /// Come `PC\mario` o `MicrosoftAccount\mario@example.com`.
    name: String,
    local: bool,
}

#[implement(ICredentialProvider, ICredentialProviderSetUserArray)]
struct Provider {
    scenario: Cell<CREDENTIAL_PROVIDER_USAGE_SCENARIO>,
    user: RefCell<Option<User>>,
}

impl ICredentialProvider_Impl for Provider_Impl {
    fn SetUsageScenario(&self, scenario: CREDENTIAL_PROVIDER_USAGE_SCENARIO, _: u32) -> Result<()> {
        // Non per le richieste di amministratore o il cambio password.
        if scenario != CPUS_LOGON && scenario != CPUS_UNLOCK_WORKSTATION {
            return Err(E_NOTIMPL.into());
        }
        store::add_trace(&format!("avvio {}", scenario.0));
        self.scenario.set(scenario);
        Ok(())
    }

    fn SetSerialization(&self, _: *const CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Advise(&self, events: Ref<ICredentialProviderEvents>, context: usize) -> Result<()> {
        state().events = Some(Events(events.ok()?.clone(), context));
        BLOCKED.store(false, Ordering::SeqCst);
        pin();
        pipe::start();
        Ok(())
    }

    fn UnAdvise(&self) -> Result<()> {
        let old = state().events.take();
        drop(old);
        store::set_starts(0);
        Ok(())
    }

    fn GetFieldDescriptorCount(&self) -> Result<u32> {
        Ok(1)
    }

    fn GetFieldDescriptorAt(&self, index: u32) -> Result<*mut CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            let field = allocate(size_of::<CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR>())?.cast::<CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR>();
            field.write(CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR {
                dwFieldID: 0,
                cpft: CPFT_LARGE_TEXT,
                pszLabel: text(FIELD_LABEL)?,
                guidFieldType: GUID::zeroed(),
            });
            Ok(field)
        }
    }

    fn GetCredentialCount(&self, count: *mut u32, default: *mut u32, submit: *mut BOOL) -> Result<()> {
        let ready = state().password.is_some() && self.user.borrow().is_some();
        unsafe {
            count.write(ready.into());
            default.write(if ready { 0 } else { u32::MAX }); // CREDENTIAL_PROVIDER_NO_DEFAULT
            submit.write(ready.into());
        }
        Ok(())
    }

    fn GetCredentialAt(&self, index: u32) -> Result<ICredentialProviderCredential> {
        let user = self.user.borrow().clone().filter(|_| index == 0).ok_or(E_INVALIDARG)?;
        let credential: ICredentialProviderCredential2 = Credential { user, scenario: self.scenario.get() }.into();
        credential.cast()
    }
}

impl ICredentialProviderSetUserArray_Impl for Provider_Impl {
    fn SetUserArray(&self, users: Ref<ICredentialProviderUserArray>) -> Result<()> {
        let wanted = store::user();
        let users = users.ok()?;
        let mut found = None;
        unsafe {
            for i in 0..users.GetCount()? {
                let user = users.GetAt(i)?;
                let sid = take(user.GetSid()?);
                if Some(&sid) == wanted.as_ref() {
                    let name = take(user.GetStringValue(&PKEY_Identity_QualifiedUserName)?);
                    found = Some(User { sid, name, local: user.GetProviderID()? == Identity_LocalUserProvider });
                }
            }
        }
        store::add_trace(if found.is_some() { "utente trovato" } else { "utente assente" });
        *self.user.borrow_mut() = found;
        Ok(())
    }
}

#[implement(ICredentialProviderCredential2)]
struct Credential {
    user: User,
    scenario: CREDENTIAL_PROVIDER_USAGE_SCENARIO,
}

impl ICredentialProviderCredential_Impl for Credential_Impl {
    fn Advise(&self, _: Ref<ICredentialProviderCredentialEvents>) -> Result<()> {
        Ok(())
    }

    fn UnAdvise(&self) -> Result<()> {
        Ok(())
    }

    fn SetSelected(&self) -> Result<BOOL> {
        Ok(state().password.is_some().into())
    }

    fn SetDeselected(&self) -> Result<()> {
        Ok(())
    }

    fn GetFieldState(&self, field: u32, state: *mut CREDENTIAL_PROVIDER_FIELD_STATE, interactive: *mut CREDENTIAL_PROVIDER_FIELD_INTERACTIVE_STATE) -> Result<()> {
        if field != 0 {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            state.write(CPFS_DISPLAY_IN_BOTH);
            interactive.write(CPFIS_NONE);
        }
        Ok(())
    }

    fn GetStringValue(&self, field: u32) -> Result<PWSTR> {
        if field == 0 { unsafe { text(FIELD_LABEL) } } else { Err(E_INVALIDARG.into()) }
    }

    fn GetBitmapValue(&self, _: u32) -> Result<HBITMAP> {
        Err(E_NOTIMPL.into())
    }

    fn GetCheckboxValue(&self, _: u32, _: *mut BOOL, _: *mut PWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSubmitButtonValue(&self, _: u32) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn GetComboBoxValueCount(&self, _: u32, _: *mut u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetComboBoxValueAt(&self, _: u32, _: u32) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn SetStringValue(&self, _: u32, _: &PCWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetCheckboxValue(&self, _: u32, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetComboBoxSelectedValue(&self, _: u32, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CommandLinkClicked(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSerialization(
        &self,
        response: *mut CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE,
        serialization: *mut CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION,
        status: *mut PWSTR,
        icon: *mut CREDENTIAL_PROVIDER_STATUS_ICON,
    ) -> Result<()> {
        unsafe {
            response.write(CPGSR_NO_CREDENTIAL_NOT_FINISHED);
            if !status.is_null() {
                status.write(PWSTR::null());
            }
            if !icon.is_null() {
                icon.write(CPSI_NONE);
            }
            // Una password vale un solo tentativo.
            let Some(password) = state().password.take() else { return Ok(()) };
            let (buffer, size) = if self.user.local {
                pack_local(&self.user.name, &password, self.scenario)?
            } else {
                pack_online(&self.user.name, &password)?
            };
            serialization.write(CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION {
                ulAuthenticationPackage: negotiate()?,
                clsidCredentialProvider: GUID::from_u128(CLSID),
                cbSerialization: size,
                rgbSerialization: buffer,
            });
            response.write(CPGSR_RETURN_CREDENTIAL_FINISHED);
        }
        store::add_trace("credenziali consegnate");
        Ok(())
    }

    fn ReportResult(&self, status: NTSTATUS, substatus: NTSTATUS, text: *mut PWSTR, icon: *mut CREDENTIAL_PROVIDER_STATUS_ICON) -> Result<()> {
        unsafe {
            if !text.is_null() {
                text.write(PWSTR::null());
            }
            if !icon.is_null() {
                icon.write(CPSI_NONE);
            }
        }
        store::add_trace(&format!("risposta {:08x} {:08x}", status.0, substatus.0));
        let result = if status.is_ok() {
            reply::UNLOCKED
        } else if status == STATUS_LOGON_FAILURE || status == STATUS_WRONG_PASSWORD {
            reply::WRONG_PASSWORD
        } else {
            reply::REFUSED
        };
        if let Some(sender) = state().result.take() {
            let _ = sender.send(result);
        }
        Ok(())
    }
}

impl ICredentialProviderCredential2_Impl for Credential_Impl {
    fn GetUserSid(&self) -> Result<PWSTR> {
        unsafe { text(&self.user.sid) }
    }
}

unsafe fn allocate(size: usize) -> Result<*mut u8> {
    let memory = unsafe { CoTaskMemAlloc(size) };
    if memory.is_null() { Err(E_OUTOFMEMORY.into()) } else { Ok(memory.cast()) }
}

/// Copia un testo nella memoria che Windows libererà.
unsafe fn text(text: &str) -> Result<PWSTR> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = allocate(wide.len() * 2)?.cast::<u16>();
        memory.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        Ok(PWSTR(memory))
    }
}

unsafe fn take(text: PWSTR) -> String {
    unsafe {
        let result = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        result
    }
}

/// Account del PC o del dominio: un solo blocco di memoria, con posizioni relative.
unsafe fn pack_local(name: &str, password: &[u16], scenario: CREDENTIAL_PROVIDER_USAGE_SCENARIO) -> Result<(*mut u8, u32)> {
    let (domain, user) = name.split_once('\\').unwrap_or((".", name));
    let (domain, user): (Vec<u16>, Vec<u16>) = (domain.encode_utf16().collect(), user.encode_utf16().collect());
    let password = password.strip_suffix(&[0]).unwrap_or(password);
    let header = size_of::<KERB_INTERACTIVE_UNLOCK_LOGON>();
    let size = header + (domain.len() + user.len() + password.len()) * 2;
    unsafe {
        let buffer = allocate(size)?;
        let mut offset = header;
        let mut add = |text: &[u16]| {
            buffer.add(offset).copy_from_nonoverlapping(text.as_ptr().cast(), text.len() * 2);
            let length = (text.len() * 2) as u16;
            let string = LSA_UNICODE_STRING { Length: length, MaximumLength: length, Buffer: PWSTR(offset as *mut u16) };
            offset += text.len() * 2;
            string
        };
        let mut logon = KERB_INTERACTIVE_UNLOCK_LOGON::default();
        logon.Logon.MessageType = if scenario == CPUS_UNLOCK_WORKSTATION { KerbWorkstationUnlockLogon } else { KerbInteractiveLogon };
        logon.Logon.LogonDomainName = add(&domain);
        logon.Logon.UserName = add(&user);
        logon.Logon.Password = add(password);
        buffer.cast::<KERB_INTERACTIVE_UNLOCK_LOGON>().write_unaligned(logon);
        Ok((buffer, size as u32))
    }
}

/// Account Microsoft o aziendale.
unsafe fn pack_online(name: &str, password: &[u16]) -> Result<(*mut u8, u32)> {
    let flags = CRED_PACK_PROTECTED_CREDENTIALS | CRED_PACK_ID_PROVIDER_CREDENTIALS;
    let (name, password) = (HSTRING::from(name), PCWSTR(password.as_ptr()));
    unsafe {
        let mut size = 0;
        let _ = CredPackAuthenticationBufferW(flags, &name, password, None, &mut size);
        let buffer = allocate(size as usize)?;
        CredPackAuthenticationBufferW(flags, &name, password, Some(buffer), &mut size)
            .inspect_err(|_| CoTaskMemFree(Some(buffer.cast())))?;
        Ok((buffer, size))
    }
}

fn negotiate() -> Result<u32> {
    unsafe {
        let mut lsa = HANDLE::default();
        LsaConnectUntrusted(&mut lsa).ok()?;
        let mut name = *b"Negotiate\0";
        let name = LSA_STRING { Length: 9, MaximumLength: 10, Buffer: PSTR(name.as_mut_ptr()) };
        let mut package = 0;
        let result = LsaLookupAuthenticationPackage(lsa, &name, &mut package);
        let _ = LsaDeregisterLogonProcess(lsa);
        result.ok()?;
        Ok(package)
    }
}

/// Il thread del canale non deve trovarsi senza codice se Windows scarica la DLL.
fn pin() {
    let mut module = Default::default();
    let flags = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
    let _ = unsafe { GetModuleHandleExW(flags, PCWSTR(pin as *const () as *const u16), &mut module) };
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let provider: ICredentialProvider = Provider { scenario: Cell::new(CPUS_INVALID), user: RefCell::new(None) }.into();
        unsafe { provider.query(iid, object) }.ok()
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Conta l'avvio e, se il processo resta in piedi, lo dichiara riuscito.
fn healthy() -> bool {
    static ONCE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONCE.get_or_init(|| {
        let starts = store::starts();
        if starts >= MAX_FAILED_STARTS {
            return false;
        }
        store::set_starts(starts + 1);
        pin();
        let _ = std::thread::Builder::new().spawn(|| {
            std::thread::sleep(HEALTHY_AFTER);
            store::set_starts(0);
        });
        true
    })
}

/// # Safety
/// Chiamata da COM, che garantisce i puntatori.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
    if class.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    unsafe {
        object.write(std::ptr::null_mut());
        if *class != GUID::from_u128(CLSID) || !healthy() {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(iid, object)
    }
}

/// Resta caricata fino alla chiusura della schermata di blocco.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
