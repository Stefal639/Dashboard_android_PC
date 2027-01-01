fn main() {
    // Le risorse di Tauri servono solo all'eseguibile Windows; su altri sistemi
    // si compila soltanto la parte comune per i test.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::build();
    }
}
