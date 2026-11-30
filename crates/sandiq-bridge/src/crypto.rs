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

pub const KEY_INFO: &[u8] = b"sandiq-browser-v2 key";
pub const SAS_INFO: &[u8] = b"sandiq-browser-v2 sas";
pub const COMMIT_INFO: &[u8] = b"sandiq-browser-v2 commit";
pub const AAD_PREFIX: &str = "sandiq-browser-v2";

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

    /// The X25519 secret shared with a client; refuses low-order keys.
    pub fn shared(&self, client_pub: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, Error> {
        let shared = self.secret.diffie_hellman(&PublicKey::from(*client_pub));
        if !shared.was_contributory() {
            return Err(Error::BadRequest("weak public key".into()));
        }
        Ok(Zeroizing::new(*shared.as_bytes()))
    }

    /// Session key for a paired client.
    pub fn session_key(&self, client_pub: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, Error> {
        let shared = self.shared(client_pub)?;
        Ok(session_key(&shared, client_pub, self.public.as_bytes()))
    }
}

fn hkdf_of(shared: &[u8; 32], client_pub: &[u8; 32], app_pub: &[u8; 32]) -> Hkdf<Sha256> {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(client_pub);
    salt[32..].copy_from_slice(app_pub);
    Hkdf::<Sha256>::new(Some(&salt), shared)
}

pub fn session_key(shared: &[u8; 32], client_pub: &[u8; 32], app_pub: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    hkdf_of(shared, client_pub, app_pub)
        .expand(KEY_INFO, &mut key[..])
        .expect("32 bytes is a valid HKDF length");
    key
}

/// The 6-digit code both sides show while pairing. It depends on both keys and
/// on both pairing nonces: the extension commits to its nonce before it sees
/// the app's one, so a process in the middle cannot search for keys that make
/// the two codes equal (one try in a million per pairing).
pub fn pairing_code(
    shared: &[u8; 32],
    client_pub: &[u8; 32],
    app_pub: &[u8; 32],
    client_nonce: &[u8; 32],
    app_nonce: &[u8; 32],
) -> String {
    let mut info = Vec::with_capacity(SAS_INFO.len() + 64);
    info.extend_from_slice(SAS_INFO);
    info.extend_from_slice(client_nonce);
    info.extend_from_slice(app_nonce);
    let mut sas = [0u8; 4];
    hkdf_of(shared, client_pub, app_pub)
        .expand(&info, &mut sas)
        .expect("4 bytes is a valid HKDF length");
    format!("{:06}", u32::from_be_bytes(sas) % 1_000_000)
}

/// The extension's commitment to its pairing nonce: SHA-256(label ‖ client_pub ‖ nonce).
pub fn commitment(client_pub: &[u8; 32], client_nonce: &[u8; 32]) -> [u8; 32] {
    use sha2::Digest;
    let mut h = Sha256::new();
    h.update(COMMIT_INFO);
    h.update(client_pub);
    h.update(client_nonce);
    h.finalize().into()
}

pub fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("OS randomness");
    b
}

pub fn encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

pub fn decode_key(b64: &str) -> Result<[u8; 32], Error> {
    let v = B64.decode(b64.trim()).map_err(|_| Error::BadRequest("base64".into()))?;
    v.try_into().map_err(|_| Error::BadRequest("key length".into()))
}

/// Associated data. `bind` ties a reply to its request: it is the request's
/// nonce for app→extension messages and empty for requests.
fn aad(client_id: &str, direction: &str, bind: &str) -> Vec<u8> {
    format!("{AAD_PREFIX}|{client_id}|{direction}|{bind}").into_bytes()
}

/// Encrypts `plaintext`; returns (nonce, ciphertext) in base64.
pub fn seal(key: &[u8; 32], client_id: &str, direction: &str, bind: &str, plaintext: &[u8]) -> (String, String) {
    let cipher = XChaCha20Poly1305::new_from_slice(key).expect("32-byte key");
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).expect("OS randomness");
    let ct = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: &aad(client_id, direction, bind),
            },
        )
        .expect("encryption cannot fail");
    (B64.encode(nonce), B64.encode(ct))
}

pub fn open(
    key: &[u8; 32],
    client_id: &str,
    direction: &str,
    bind: &str,
    nonce_b64: &str,
    data_b64: &str,
) -> Result<Zeroizing<Vec<u8>>, Error> {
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
                aad: &aad(client_id, direction, bind),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::BadRequest("decrypt".into()))
}

#[cfg(test)]
mod tests {
    //! Known answers shared with extension/test/unit/crypto.test.ts: both
    //! implementations must agree byte for byte.
    use super::*;

    const COMMIT: &str = "gWfmJmneErMlHzZToIVW+1Xb5IgTpOSQD9goRxKkr7s=";
    const CODE: &str = "741980";
    const KEY: &str = "U1sbTvk/zEA/7Z4Od/TfrC/e74TM6l4zXjgsxjoqSb4=";
    const REQUEST_NONCE: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYX";
    const REPLY_NONCE: &str = "I8gfR/+aAsmsE5eZEawPshJT+ZdCMENA";
    const REPLY_DATA: &str = "w2WWVL1iMHZNf3J0TWKGXwl91vK+PO3KvlQoPqIYeIF2B/g8UDjEx1yhWIvyGL8XRQ==";
    const CLIENT_ID: &str = "b3dc9776c50221e86e5737e1";

    #[test]
    fn known_answers() {
        let app = StaticSecret::from(std::array::from_fn::<u8, 32, _>(|i| (i + 1) as u8));
        let client = StaticSecret::from(std::array::from_fn::<u8, 32, _>(|i| (0x80 + i) as u8));
        let app_pub = PublicKey::from(&app);
        let client_pub = PublicKey::from(&client);
        let shared = app.diffie_hellman(&client_pub);
        let (cn, an) = ([0x11u8; 32], [0x22u8; 32]);
        assert_eq!(B64.encode(commitment(client_pub.as_bytes(), &cn)), COMMIT);
        assert_eq!(pairing_code(shared.as_bytes(), client_pub.as_bytes(), app_pub.as_bytes(), &cn, &an), CODE);
        let key = session_key(shared.as_bytes(), client_pub.as_bytes(), app_pub.as_bytes());
        assert_eq!(B64.encode(*key), KEY);
        let plain = open(&key, CLIENT_ID, "a2e", REQUEST_NONCE, REPLY_NONCE, REPLY_DATA).unwrap();
        assert_eq!(&plain[..], br#"{"id":7,"locked":false,"ok":true}"#);
        // bound to the request nonce, the direction and the client
        assert!(open(&key, CLIENT_ID, "a2e", "", REPLY_NONCE, REPLY_DATA).is_err());
        assert!(open(&key, CLIENT_ID, "e2a", REQUEST_NONCE, REPLY_NONCE, REPLY_DATA).is_err());
        assert!(open(&key, "other", "a2e", REQUEST_NONCE, REPLY_NONCE, REPLY_DATA).is_err());
    }

    #[test]
    fn codes_change_with_either_nonce() {
        let app = AppKeys::generate();
        let client = StaticSecret::from(random32());
        let cp = PublicKey::from(&client);
        let shared = app.shared(cp.as_bytes()).unwrap();
        let (a, b) = (random32(), random32());
        let base = pairing_code(&shared, cp.as_bytes(), app.public.as_bytes(), &a, &b);
        let mut diff = 0;
        for _ in 0..20 {
            if pairing_code(&shared, cp.as_bytes(), app.public.as_bytes(), &random32(), &b) != base {
                diff += 1;
            }
            if pairing_code(&shared, cp.as_bytes(), app.public.as_bytes(), &a, &random32()) != base {
                diff += 1;
            }
        }
        assert!(diff >= 38);
    }
}
