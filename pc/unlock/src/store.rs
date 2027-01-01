//! Ciò che resta sul PC, nel registro: a quale utente serve lo sblocco e le chiavi.
//! Mai la password. Si scrive solo da amministratore.

use crate::{CLSID, crypto};
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_BINARY, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, REG_ROUTINE_FLAGS, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::{Error, GUID, HSTRING, PCWSTR, Result, w};

const PARENT: &str = r"SOFTWARE\DashboardPC";
const ROOT: &str = r"SOFTWARE\DashboardPC\Sblocco";
const SECRET: &str = r"SOFTWARE\DashboardPC\Sblocco\Segreto";
/// Scrivono Windows e gli amministratori; gli altri leggono, perché DashboardPC gira senza privilegi.
const PUBLIC_ACCESS: PCWSTR = w!("D:P(A;CI;KA;;;SY)(A;CI;KA;;;BA)(A;CI;KR;;;BU)");
/// Oltre a Windows, solo gli amministratori.
const SECRET_ACCESS: PCWSTR = w!("D:P(A;CI;KA;;;SY)(A;CI;KA;;;BA)");

fn provider_key() -> String {
    format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{}", clsid())
}

fn class_key() -> String {
    format!(r"SOFTWARE\Classes\CLSID\{}", clsid())
}

fn clsid() -> String {
    format!("{{{:?}}}", GUID::from_u128(CLSID))
}

fn read(path: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; 4096];
    let mut size = buffer.len() as u32;
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let data = Some(buffer.as_mut_ptr().cast());
    let result = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &path, &name, flags, None::<*mut REG_VALUE_TYPE>, data, Some(&mut size))
    };
    (result == ERROR_SUCCESS).then(|| {
        buffer.truncate(size as usize);
        buffer
    })
}

fn read_text(path: &str, name: &str) -> Option<String> {
    let bytes = read(path, name, RRF_RT_REG_SZ)?;
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(wide.split(|&c| c == 0).next().unwrap_or_default()))
}

fn write(path: &str, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Result<()> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, &path, &name, kind.0, Some(data.as_ptr().cast()), data.len() as u32) }.ok()
}

fn write_text(path: &str, name: &str, text: &str) -> Result<()> {
    let bytes: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    write(path, name, REG_SZ, &bytes)
}

/// Il modulo registrato, anche se il file non c'è più.
fn module() -> Option<PathBuf> {
    read_text(&format!(r"{}\InprocServer32", class_key()), "").map(PathBuf::from)
}

/// Che cosa c'è davvero sul PC, per il registro del programma.
pub fn describe(sid: &str) -> String {
    let module = module();
    format!(
        "metodo registrato: {}; modulo: {} (file presente: {}); utente giusto: {}; chiave: {}; avvii: {}; passi: {}",
        read_text(&provider_key(), "").is_some(),
        module.as_ref().map_or("nessuno".into(), |m| m.display().to_string()),
        module.is_some_and(|m| m.exists()),
        user().is_some_and(|u| u == sid),
        read(ROOT, "Chiave", RRF_RT_REG_BINARY).is_some(),
        starts(),
        trace(),
    )
}

/// La chiave pubblica per il telefono, se lo sblocco è attivo per questo utente.
pub fn public_key(sid: &str) -> Option<Vec<u8>> {
    read_text(&provider_key(), "")?;
    module().filter(|m| m.exists())?;
    (user()? == sid).then(|| read(ROOT, "Chiave", RRF_RT_REG_BINARY)).flatten()
}

pub fn user() -> Option<String> {
    read_text(ROOT, "Utente")
}

pub(crate) fn private_key() -> Option<zeroize::Zeroizing<Vec<u8>>> {
    read(SECRET, "Chiave", RRF_RT_REG_BINARY).map(Into::into)
}

/// Gli ultimi passi compiuti dalla schermata di blocco, per capire cosa non va.
pub fn trace() -> String {
    read_text(ROOT, "Traccia").unwrap_or_default()
}

pub(crate) fn add_trace(step: &str) {
    let previous = if step.starts_with("avvio") { String::new() } else { trace() };
    if previous.len() < 1000 {
        let _ = write_text(ROOT, "Traccia", &format!("{previous}{step}; "));
    }
}

/// Avvii consecutivi non andati a buon fine.
pub(crate) fn starts() -> u32 {
    read(ROOT, "Avvii", RRF_RT_REG_DWORD).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
}

pub(crate) fn set_starts(count: u32) {
    let _ = write(ROOT, "Avvii", REG_DWORD, &count.to_le_bytes());
}

/// La cartella Programmi: la schermata di blocco ha tutti i privilegi, quindi il
/// suo codice deve stare dove solo un amministratore può modificarlo.
fn folder() -> Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)?;
        let result = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(result.map_err(|_| Error::empty())?).join("DashboardPC"))
    }
}

/// Crea una chiave con i permessi indicati. Va fatto per ognuna, dalla più esterna:
/// quelle intermedie prenderebbero altrimenti i permessi dell'ultima.
fn create_key(path: &str, access: PCWSTR) -> Result<()> {
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(access, SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            ..Default::default()
        };
        let mut key = HKEY::default();
        let (path, attributes) = (HSTRING::from(path), Some(&raw const attributes));
        let result = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE, &path, None, None, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, attributes, &mut key, None,
        );
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        result.ok()?;
        RegCloseKey(key).ok()
    }
}

/// Attiva lo sblocco per un utente, con chiavi nuove: il telefono richiederà la password.
pub fn install(dll: &[u8], sid: &str) -> Result<()> {
    let mut parsed = PSID::default();
    unsafe {
        ConvertStringSidToSidW(&HSTRING::from(sid), &mut parsed)?;
        let _ = LocalFree(Some(HLOCAL(parsed.0)));
    }
    remove()?;
    let (private, public) = crypto::generate().ok_or_else(Error::empty)?;
    // Un nome diverso ogni volta: la versione precedente può essere ancora in uso.
    let unique: String = public[1..9].iter().map(|b| format!("{b:02x}")).collect();
    let path = folder()?.join(format!("sblocco-{unique}.dll"));
    std::fs::create_dir_all(folder()?)?;
    std::fs::write(&path, dll)?;

    create_key(PARENT, PUBLIC_ACCESS)?;
    create_key(ROOT, PUBLIC_ACCESS)?;
    create_key(SECRET, SECRET_ACCESS)?;
    write(SECRET, "Chiave", REG_BINARY, &private[..])?;
    write(ROOT, "Chiave", REG_BINARY, &public)?;
    write_text(ROOT, "Utente", sid)?;
    write_text(&class_key(), "", "DashboardPC")?;
    let server = format!(r"{}\InprocServer32", class_key());
    write_text(&server, "", &path.to_string_lossy())?;
    write_text(&server, "ThreadingModel", "Apartment")?;
    // Per ultimo: da qui in poi Windows lo carica.
    write_text(&provider_key(), "", "DashboardPC")
}

/// Toglie tutto. Un file ancora in uso resta, ma nessuno lo carica più.
pub fn remove() -> Result<()> {
    for key in [provider_key(), class_key(), PARENT.into()] {
        let result = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(key)) };
        if result != WIN32_ERROR(2) {
            result.ok()?;
        }
    }
    if let Ok(files) = folder().and_then(|f| Ok(std::fs::read_dir(f)?)) {
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with("sblocco-") && name.ends_with(".dll") {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
    let _ = folder().map(std::fs::remove_dir);
    Ok(())
}
