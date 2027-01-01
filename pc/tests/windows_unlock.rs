//! Prova su un Windows vero, da amministratore: una finta schermata di blocco carica
//! il metodo di accesso installato e verifica che Windows accetti le sue credenziali.
#![cfg(windows)]

use dashboard_pc::desktop::UnlockError;
use dashboard_pc::win::unlock;
use dashboard_unlock::{CLSID, crypto, store};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, NTSTATUS, PROPERTYKEY};
use windows::Win32::Security::Authentication::Identity::{
    LSA_STRING, LsaConnectUntrusted, LsaDeregisterLogonProcess, LsaLogonUser, SECURITY_LOGON_TYPE,
};
use windows::Win32::Security::TOKEN_SOURCE;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemAlloc};
use windows::Win32::UI::Shell::*;
use windows::core::{BOOL, GUID, Interface, PSTR, PWSTR, Result, implement};

mod common;

const USER: &str = "dashprova";
const PASSWORD: &str = "Prova-è€-2027!";

fn text(text: &str) -> PWSTR {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        let memory = CoTaskMemAlloc(wide.len() * 2).cast::<u16>();
        memory.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        PWSTR(memory)
    }
}

#[implement(ICredentialProviderUser)]
struct FakeUser(String);

impl ICredentialProviderUser_Impl for FakeUser_Impl {
    fn GetSid(&self) -> Result<PWSTR> {
        Ok(text(&self.0))
    }
    fn GetProviderID(&self) -> Result<GUID> {
        Ok(Identity_LocalUserProvider)
    }
    fn GetStringValue(&self, _: *const PROPERTYKEY) -> Result<PWSTR> {
        Ok(text(&format!("{}\\{USER}", std::env::var("COMPUTERNAME").unwrap())))
    }
    fn GetValue(&self, _: *const PROPERTYKEY) -> Result<PROPVARIANT> {
        unimplemented!()
    }
}

#[implement(ICredentialProviderUserArray)]
struct FakeUsers(Vec<String>);

impl ICredentialProviderUserArray_Impl for FakeUsers_Impl {
    fn SetProviderFilter(&self, _: *const GUID) -> Result<()> {
        unimplemented!()
    }
    fn GetAccountOptions(&self) -> Result<CREDENTIAL_PROVIDER_ACCOUNT_OPTIONS> {
        unimplemented!()
    }
    fn GetCount(&self) -> Result<u32> {
        Ok(self.0.len() as u32)
    }
    fn GetAt(&self, index: u32) -> Result<ICredentialProviderUser> {
        Ok(FakeUser(self.0[index as usize].clone()).into())
    }
}

#[implement(ICredentialProviderEvents)]
struct FakeEvents(Sender<usize>);

impl ICredentialProviderEvents_Impl for FakeEvents_Impl {
    fn CredentialsChanged(&self, context: usize) -> Result<()> {
        self.0.send(context).unwrap();
        Ok(())
    }
}

struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        unlock::run_as_admin(&["--rimuovi-sblocco".into()]);
        let _ = Command::new("net").args(["user", USER, "/delete"]).output();
    }
}

fn logon(data: &CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION) -> (NTSTATUS, NTSTATUS) {
    unsafe {
        let mut lsa = HANDLE::default();
        LsaConnectUntrusted(&mut lsa).ok().unwrap();
        let mut name = *b"prova";
        let origin = LSA_STRING { Length: 5, MaximumLength: 5, Buffer: PSTR(name.as_mut_ptr()) };
        let source = TOKEN_SOURCE { SourceName: b"prova\0\0\0".map(|b| b as i8), ..Default::default() };
        let (mut profile, mut length, mut id, mut token) = (std::ptr::null_mut(), 0, Default::default(), HANDLE::default());
        let (mut quotas, mut detail) = (std::mem::zeroed(), 0);
        let status = LsaLogonUser(
            lsa, &origin, SECURITY_LOGON_TYPE(2), data.ulAuthenticationPackage, data.rgbSerialization.cast(), data.cbSerialization, None,
            &source, &mut profile, &mut length, &mut id, &mut token, &mut quotas, &mut detail,
        );
        let _ = LsaDeregisterLogonProcess(lsa);
        (status, NTSTATUS(detail))
    }
}

/// Ciò che fa Windows quando il metodo di accesso lo avvisa.
fn lock_screen_logs_on(provider: &ICredentialProvider, changed: &Receiver<usize>) {
    unsafe {
        assert_eq!(changed.recv_timeout(Duration::from_secs(10)).expect("nessun avviso"), 42);
        let (mut count, mut default, mut submit) = (0, 0, BOOL(0));
        provider.GetCredentialCount(&mut count, &mut default, &mut submit).unwrap();
        assert_eq!((count, default, submit.as_bool()), (1, 0, true));
        let credential = provider.GetCredentialAt(0).unwrap();
        assert_eq!(credential.cast::<ICredentialProviderCredential2>().unwrap().GetUserSid().unwrap().to_string().unwrap(), store::user().unwrap());
        let (mut response, mut data) = (Default::default(), Default::default());
        let (mut message, mut icon) = (PWSTR::null(), Default::default());
        credential.GetSerialization(&mut response, &mut data, &mut message, &mut icon).unwrap();
        assert_eq!(response, CPGSR_RETURN_CREDENTIAL_FINISHED);
        assert_eq!(data.clsidCredentialProvider, GUID::from_u128(CLSID));
        let (status, detail) = logon(&data);
        println!("risposta di Windows: {status:?} {detail:?}");
        credential.ReportResult(status, detail, &mut message, &mut icon).unwrap();
        // La password vale un solo tentativo.
        credential.GetSerialization(&mut response, &mut data, &mut message, &mut icon).unwrap();
        assert_eq!(response, CPGSR_NO_CREDENTIAL_NOT_FINISHED);
    }
}

/// Avviata dalla prova qui sotto senza i privilegi di amministratore.
#[test]
#[ignore]
fn reads_as_ordinary_user() {
    let reg = |arguments: &[&str]| Command::new("reg").args(arguments).output().unwrap().status.success();
    let root = r"HKLM\SOFTWARE\DashboardPC\Sblocco";
    let sid = store::user().unwrap_or_default();
    let text = format!(
        "chiave={} segreto={} scrittura={}",
        store::public_key(&sid).is_some(),
        reg(&["query", &format!(r"{root}\Segreto")]),
        reg(&["add", root, "/v", "Utente", "/d", "altro", "/f"]),
    );
    common::report("reads_as_ordinary_user", &text);
}

#[test]
fn logs_on_with_the_password_from_the_phone() {
    assert!(Command::new("net").args(["user", USER, PASSWORD, "/add"]).status().unwrap().success());
    let _cleanup = Installed;
    let query = format!("(Get-LocalUser {USER}).SID.Value");
    let output = Command::new("powershell").args(["-NoProfile", "-Command", &query]).output().unwrap();
    let sid = String::from_utf8(output.stdout).unwrap().trim().to_owned();

    // La versione 0.8.0 lasciava la chiave illeggibile agli utenti comuni: va riparata.
    let old = r#"$k = New-Item 'HKLM:\SOFTWARE\DashboardPC' -Force; $a = Get-Acl $k.PSPath; $a.SetAccessRuleProtection($true, $false);
        $a.AddAccessRule((New-Object Security.AccessControl.RegistryAccessRule 'Administrators','FullControl','ContainerInherit','None','Allow'));
        Set-Acl $k.PSPath $a"#;
    assert!(Command::new("powershell").args(["-NoProfile", "-Command", old]).env_remove("PSModulePath").status().unwrap().success());

    assert_eq!(unlock::run_as_admin(&[]), None);
    assert_ne!(unlock::run_as_admin(&["--installa-sblocco".into(), "non valido".into()]), Some(0));
    // La seconda volta come chi disattiva e riattiva l'opzione.
    for _ in 0..2 {
        assert_eq!(unlock::run_as_admin(&["--installa-sblocco".into(), sid.clone()]), Some(0));
    }
    println!("{}", store::describe(&sid));
    let text = common::run_as_ordinary_user("reads_as_ordinary_user");
    assert_eq!(text, "chiave=true segreto=false scrittura=false.");
    println!("antivirus: {:?}", unlock::defender_report());
    assert!(unlock::key().is_none(), "installato per un altro utente");
    assert!(unlock::challenge().is_none(), "nessuna schermata di blocco");
    let pc = store::public_key(&sid).expect("chiave pubblica");

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let create = || unsafe { CoCreateInstance::<_, ICredentialProvider>(&GUID::from_u128(CLSID), None, CLSCTX_INPROC_SERVER) };
    let provider = create().expect("DLL non caricata");
    unsafe {
        assert!(provider.SetUsageScenario(CPUS_CREDUI, 0).is_err());
        provider.SetUsageScenario(CPUS_LOGON, 0).unwrap();
        let users: ICredentialProviderUserArray = FakeUsers(vec!["S-1-5-18".into(), sid]).into();
        provider.cast::<ICredentialProviderSetUserArray>().unwrap().SetUserArray(&users).unwrap();
        let (sender, changed) = channel();
        let events: ICredentialProviderEvents = FakeEvents(sender).into();
        provider.Advise(&events, 42).unwrap();
        assert_eq!(provider.GetFieldDescriptorCount().unwrap(), 1);
        assert_eq!((*provider.GetFieldDescriptorAt(0).unwrap()).cpft, CPFT_LARGE_TEXT);
        let (mut count, mut default, mut submit) = (9, 0, BOOL(1));
        provider.GetCredentialCount(&mut count, &mut default, &mut submit).unwrap();
        assert_eq!((count, submit.as_bool()), (0, false), "deve restare invisibile");

        let challenge = || {
            (0..50)
                .find_map(|_| unlock::challenge().or_else(|| { std::thread::sleep(Duration::from_millis(100)); None }))
                .expect("canale non pronto")
        };
        let seal = |password: &str| {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let challenge = STANDARD.decode(challenge()).unwrap().try_into().unwrap();
            let (phone, _) = crypto::generate().unwrap();
            STANDARD.encode(crypto::seal(&phone[..], &pc, &challenge, password).unwrap())
        };
        let attempt = |message: String| std::thread::spawn(move || unlock::unlock(&message));

        let wrong = attempt(seal("sbagliata"));
        lock_screen_logs_on(&provider, &changed);
        assert_eq!(wrong.join().unwrap(), Err(UnlockError::WrongPassword));
        changed.recv_timeout(Duration::from_secs(5)).expect("deve tornare invisibile");

        // Finché Windows attende la tastiera, nemmeno la password giusta viene presentata.
        assert!(matches!(attempt(seal(PASSWORD)).join().unwrap(), Err(UnlockError::Other(_))));
        assert!(changed.recv_timeout(Duration::from_millis(500)).is_err(), "non deve ricomparire");
        provider.UnAdvise().unwrap();
        provider.Advise(&events, 42).unwrap();

        let message = seal(PASSWORD);
        let right = attempt(message.clone());
        lock_screen_logs_on(&provider, &changed);
        assert_eq!(right.join().unwrap(), Ok(()));
        // Un messaggio già usato non vale più.
        challenge();
        assert!(matches!(attempt(message).join().unwrap(), Err(UnlockError::Other(_))));
        println!("passi: {}", store::trace());
        provider.UnAdvise().unwrap();
    }
}
