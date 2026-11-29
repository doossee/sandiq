//! Keys, pairing code and message encryption (see docs/browser-protocol.md).

use std::path::Path;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::Error;

pub const KEY_INFO: &[u8] = b"sandiq-browser-v1 key";
pub const SAS_INFO: &[u8] = b"sandiq-browser-v1 sas";

pub struct AppKeys {
    secret: StaticSecret,
    pub public: PublicKey,
}

impl AppKeys {
    pub fn generate() -> AppKeys {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut bytes[..]).expect("OS randomness");
        let secret = StaticSecret::from(*bytes);
        let public = PublicKey::from(&secret);
        AppKeys { secret, public }
    }

    /// Loads the app key pair from `path`, creating it (mode 600) if missing.
    pub fn load_or_create(path: &Path) -> Result<AppKeys, Error> {
        if let Ok(bytes) = std::fs::read(path) {
            let bytes = Zeroizing::new(bytes);
            if bytes.len() == 32 {
                let mut arr = Zeroizing::new([0u8; 32]);
                arr.copy_from_slice(&bytes);
                let secret = StaticSecret::from(*arr);
                let public = PublicKey::from(&secret);
                return Ok(AppKeys { secret, public });
            }
        }
        let keys = AppKeys::generate();
        let bytes = Zeroizing::new(keys.secret.to_bytes());
        sandiq_core::store::write_atomic(path, &bytes[..]).map_err(|e| Error::Io(e.to_string()))?;
        Ok(keys)
    }

    pub fn public_b64(&self) -> String {
        B64.encode(self.public.as_bytes())
    }

    /// Session key and 6-digit pairing code for a client public key.
    pub fn derive(&self, client_pub: &[u8; 32]) -> Result<(Zeroizing<[u8; 32]>, String), Error> {
        let shared = self.secret.diffie_hellman(&PublicKey::from(*client_pub));
        if !shared.was_contributory() {
            return Err(Error::BadRequest("weak public key".into()));
        }
        Ok(derive_from_shared(shared.as_bytes(), client_pub, self.public.as_bytes()))
    }
}

pub fn derive_from_shared(shared: &[u8; 32], client_pub: &[u8; 32], app_pub: &[u8; 32]) -> (Zeroizing<[u8; 32]>, String) {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(client_pub);
    salt[32..].copy_from_slice(app_pub);
    let hk = Hkdf::<Sha256>::new(Some(&salt), shared);
    let mut key = Zeroizing::new([0u8; 32]);
    hk.expand(KEY_INFO, &mut key[..]).expect("32 bytes is a valid HKDF length");
    let mut sas = [0u8; 4];
    hk.expand(SAS_INFO, &mut sas).expect("4 bytes is a valid HKDF length");
    let code = format!("{:06}", u32::from_be_bytes(sas) % 1_000_000);
    (key, code)
}

pub fn decode_key(b64: &str) -> Result<[u8; 32], Error> {
    let v = B64.decode(b64.trim()).map_err(|_| Error::BadRequest("base64".into()))?;
    v.try_into().map_err(|_| Error::BadRequest("key length".into()))
}

fn aad(client_id: &str, direction: &str) -> Vec<u8> {
    format!("sandiq-browser-v1|{client_id}|{direction}").into_bytes()
}

/// Encrypts `plaintext`; returns (nonce, ciphertext) in base64.
pub fn seal(key: &[u8; 32], client_id: &str, direction: &str, plaintext: &[u8]) -> (String, String) {
    let cipher = XChaCha20Poly1305::new_from_slice(key).expect("32-byte key");
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).expect("OS randomness");
    let ct = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: &aad(client_id, direction),
            },
        )
        .expect("encryption cannot fail");
    (B64.encode(nonce), B64.encode(ct))
}

pub fn open(key: &[u8; 32], client_id: &str, direction: &str, nonce_b64: &str, data_b64: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    let nonce: [u8; 24] = B64
        .decode(nonce_b64)
        .ok()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| Error::BadRequest("nonce".into()))?;
    let data = B64.decode(data_b64).map_err(|_| Error::BadRequest("data".into()))?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).expect("32-byte key");
    cipher
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &data,
                aad: &aad(client_id, direction),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::BadRequest("decrypt".into()))
}
