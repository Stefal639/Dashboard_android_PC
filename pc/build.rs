use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Le risorse di Tauri servono solo all'eseguibile Windows; su altri sistemi
    // si compila soltanto la parte comune per i test.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        build_unlock_dll();
        tauri_build::build();
    }
}

/// La DLL per la schermata di blocco viaggia dentro il programma: così chi la
/// installa da amministratore non la legge da un file che altri possono sostituire.
fn build_unlock_dll() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let target = std::env::var("TARGET").unwrap();
    for file in ["unlock/src", "unlock/Cargo.toml", "unlock/Cargo.lock"] {
        println!("cargo:rerun-if-changed={file}");
    }
    // Non in OUT_DIR: i percorsi supererebbero i 260 caratteri ammessi dal linker di Windows.
    let directory = Path::new("unlock/target");
    let status = Command::new(std::env::var_os("CARGO").unwrap())
        .args(["rustc", "--release", "--locked", "--lib", "--crate-type", "cdylib", "--features", "dll"])
        .args(["--manifest-path", "unlock/Cargo.toml", "--target", &target, "--target-dir"])
        .arg(directory)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        // Nella schermata di blocco le librerie di Visual C++ possono mancare.
        .env("RUSTFLAGS", "-Ctarget-feature=+crt-static")
        .status()
        .expect("avvio di cargo per unlock");
    assert!(status.success(), "compilazione di unlock non riuscita");
    let dll = directory.join(&target).join("release/dashboard_unlock.dll");
    std::fs::copy(dll, out.join("unlock.dll")).expect("copia di unlock.dll");
}
