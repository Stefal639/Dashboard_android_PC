//! Sblocca Windows con la password custodita dal telefono.
//!
//! Il telefono la conserva cifrata dietro l'impronta; il PC non la salva mai. Quando
//! serve, la invia cifrata con la chiave pubblica di questo modulo, che la schermata
//! di blocco di Windows carica come metodo di accesso. DashboardPC fa solo da tramite e
//! non può leggerla: la chiave privata è accessibile solo a Windows e agli amministratori.

pub mod crypto;
#[cfg(all(windows, feature = "dll"))]
mod pipe;
#[cfg(all(windows, feature = "dll"))]
mod provider;
#[cfg(windows)]
#[cfg_attr(not(feature = "dll"), allow(dead_code))]
pub mod store;

/// Identificativo del metodo di accesso.
pub const CLSID: u128 = 0x7c1f0d52_3b0e_4c55_9a38_5d1f6f0e2b94;
pub const PIPE: &str = r"\\.\pipe\DashboardPC.Sblocco";

/// Risposte della schermata di blocco, un byte.
pub mod reply {
    pub const UNLOCKED: u8 = 0;
    pub const WRONG_PASSWORD: u8 = 1;
    /// Password giusta ma accesso negato: scaduta, account bloccato…
    pub const REFUSED: u8 = 2;
    /// Messaggio non decifrabile: di solito la sfida è scaduta.
    pub const INVALID: u8 = 3;
    pub const TIMEOUT: u8 = 4;
}
