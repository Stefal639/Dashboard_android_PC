//! Parte PC della dashboard. Tutto ciò che non dipende da Windows sta in
//! moduli separati, così si può compilare e provare anche su altri sistemi.

pub mod adb;
pub mod calendar;
pub mod desktop;
pub mod ics;
pub mod keys;
pub mod log;
pub mod pairing;
pub mod panel;
pub mod protocol;
pub mod server;
pub mod settings;
pub mod tabs;
pub mod wifi;
#[cfg(windows)]
pub mod win;

/// Porta locale, uguale sul PC e sul telefono (inoltrata da `adb reverse`).
pub const PORT: u16 = 38917;
