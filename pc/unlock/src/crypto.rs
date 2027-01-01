//! Cifratura della password tra il telefono e la schermata di blocco.
//! Il corrispondente Android è in `UnlockCrypto.kt`.
//!
//! Messaggio: versione (1 byte), chiave pubblica usa e getta del telefono (65), password
//! cifrata con AES-256-GCM. La chiave deriva da ECDH P-256 con HKDF-SHA256 e dalla sfida
//! del PC, diversa a ogni tentativo: un messaggio intercettato non si può riutilizzare.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;
use zeroize::Zeroizing;

pub const CHALLENGE: usize = 32;
pub const PUBLIC_KEY: usize = 65;
pub const PRIVATE_KEY: usize = 32;
/// Lunghezza fissa, per non rivelare quella della password.
const PADDED: usize = 512;
const TAG: usize = 16;
pub const MESSAGE: usize = 1 + PUBLIC_KEY + PADDED + TAG;
const VERSION: u8 = 1;
const LABEL: &[u8] = b"DashboardPC sblocco v1";

/// Chiave privata e pubblica.
pub fn generate() -> Option<(Zeroizing<[u8; PRIVATE_KEY]>, [u8; PUBLIC_KEY])> {
    loop {
        let mut private = Zeroizing::new([0u8; PRIVATE_KEY]);
        getrandom::fill(private.as_mut()).ok()?;
        if let Some(public) = public_key(&private[..]) {
            return Some((private, public));
        }
    }
}

pub fn public_key(private: &[u8]) -> Option<[u8; PUBLIC_KEY]> {
    let key = SecretKey::from_slice(private).ok()?;
    key.public_key().to_encoded_point(false).as_bytes().try_into().ok()
}

fn cipher(ours: &SecretKey, theirs: &PublicKey, challenge: &[u8], pc: &[u8], phone: &[u8]) -> Option<Aes256Gcm> {
    let shared = p256::ecdh::diffie_hellman(ours.to_nonzero_scalar(), theirs.as_affine());
    let mut key = Zeroizing::new([0u8; 32]);
    let info = [LABEL, pc, phone].concat();
    Hkdf::<Sha256>::new(Some(challenge), shared.raw_secret_bytes()).expand(&info, key.as_mut()).ok()?;
    Aes256Gcm::new_from_slice(key.as_ref()).ok()
}

/// La password in chiaro, o `None` se il messaggio non è per questa chiave e questa sfida.
pub fn open(private: &[u8], challenge: &[u8; CHALLENGE], message: &[u8]) -> Option<Zeroizing<String>> {
    if message.len() != MESSAGE || message[0] != VERSION {
        return None;
    }
    let (phone, encrypted) = message[1..].split_at(PUBLIC_KEY);
    let secret = SecretKey::from_slice(private).ok()?;
    let cipher = cipher(&secret, &PublicKey::from_sec1_bytes(phone).ok()?, challenge, &public_key(private)?, phone)?;
    // La chiave vale per un solo messaggio, quindi il nonce può essere fisso.
    let plain = Zeroizing::new(cipher.decrypt(&Nonce::default(), encrypted).ok()?);
    let length = usize::from(u16::from_be_bytes([*plain.first()?, *plain.get(1)?]));
    let password = std::str::from_utf8(plain.get(2..2 + length)?).ok()?;
    (!password.is_empty()).then(|| Zeroizing::new(password.to_owned()))
}

/// Ciò che fa il telefono; qui serve alle prove.
pub fn seal(phone_private: &[u8], pc: &[u8], challenge: &[u8; CHALLENGE], password: &str) -> Option<Vec<u8>> {
    let phone = public_key(phone_private)?;
    let secret = SecretKey::from_slice(phone_private).ok()?;
    let cipher = cipher(&secret, &PublicKey::from_sec1_bytes(pc).ok()?, challenge, pc, &phone)?;
    let mut plain = Zeroizing::new(vec![0u8; PADDED]);
    plain[..2].copy_from_slice(&u16::try_from(password.len()).ok()?.to_be_bytes());
    plain.get_mut(2..2 + password.len())?.copy_from_slice(password.as_bytes());
    let encrypted = cipher.encrypt(&Nonce::default(), plain.as_slice()).ok()?;
    Some([&[VERSION][..], &phone, &encrypted].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    const PC: [u8; 32] = [7; 32];
    const PHONE: [u8; 32] = [9; 32];
    const CHALLENGE: [u8; 32] = [5; 32];

    #[test]
    fn only_the_right_key_and_challenge_open_the_message() {
        let message = seal(&PHONE, &public_key(&PC).unwrap(), &CHALLENGE, "pässwörd €").unwrap();
        assert_eq!(message.len(), MESSAGE);
        assert_eq!(*open(&PC, &CHALLENGE, &message).unwrap(), "pässwörd €");
        assert!(open(&PHONE, &CHALLENGE, &message).is_none());
        assert!(open(&PC, &[6; 32], &message).is_none());
        for i in [0, 1, 30, 100, MESSAGE - 1] {
            let mut changed = message.clone();
            changed[i] ^= 1;
            assert!(open(&PC, &CHALLENGE, &changed).is_none(), "byte {i}");
        }
        assert!(open(&PC, &CHALLENGE, &[]).is_none());
        assert!(seal(&PHONE, &public_key(&PC).unwrap(), &CHALLENGE, &"x".repeat(511)).is_none());
    }

    /// Lo stesso valore è verificato in `UnlockCryptoTest.kt`.
    #[test]
    fn matches_android() {
        let message = seal(&PHONE, &public_key(&PC).unwrap(), &CHALLENGE, "pässwörd €").unwrap();
        let hash: String = Sha256::digest(&message).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hash, "be08682133cd584f3cd56b42efa05110b6901032dda82b830a8c6c7f2ebfc1cc");
    }

    #[test]
    fn generated_keys_are_valid_and_different() {
        let (private, public) = generate().unwrap();
        assert_eq!(public_key(&private[..]), Some(public));
        assert_ne!(generate().unwrap().1, public);
    }
}
