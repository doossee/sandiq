//! Passkeys (WebAuthn, ES256) kept in an entry the way KeePassXC and KeePassium
//! keep them: `KPEX_PASSKEY_*` fields. What an authenticator does for the
//! system: makes a key and signs a sign-in.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use p256::{
    ecdsa::{signature::Signer, Signature, SigningKey},
    pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding},
};
use sandiq_core::{
    model::{CustomField, EntryData},
    Error, Result,
};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const PREFIX: &str = "KPEX_PASSKEY_";
const CREDENTIAL_ID: &str = "KPEX_PASSKEY_CREDENTIAL_ID";
const PRIVATE_KEY: &str = "KPEX_PASSKEY_PRIVATE_KEY_PEM";
const RELYING_PARTY: &str = "KPEX_PASSKEY_RELYING_PARTY";
const USERNAME: &str = "KPEX_PASSKEY_USERNAME";
const USER_HANDLE: &str = "KPEX_PASSKEY_USER_HANDLE";

// authenticator data flags: user present, user verified, may be synced, is
// synced, new credential attached
const FLAGS: u8 = 0x01 | 0x04 | 0x08 | 0x10;
const ATTESTED: u8 = 0x40;

pub struct Passkey {
    pub credential_id: Vec<u8>,
    pub relying_party: String,
    pub username: String,
    pub user_handle: Vec<u8>,
    key: SigningKey,
}

/// base64url with or without padding, or plain base64.
pub fn decode64(s: &str) -> Result<Vec<u8>> {
    let s: String = s
        .trim()
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            c => c,
        })
        .collect();
    URL_SAFE_NO_PAD.decode(s).map_err(|_| Error::Invalid("ключ входа записан с ошибкой".into()))
}

pub fn encode64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(b)
}

impl Passkey {
    pub fn create(relying_party: &str, username: &str, user_handle: &[u8]) -> Result<Passkey> {
        // a random scalar is out of range about once in 2^32: try again
        let key = loop {
            let bytes = Zeroizing::new(random::<32>()?);
            if let Ok(k) = SigningKey::from_slice(&bytes[..]) {
                break k;
            }
        };
        Ok(Passkey {
            credential_id: random::<32>()?.to_vec(),
            relying_party: relying_party.into(),
            username: username.into(),
            user_handle: user_handle.into(),
            key,
        })
    }

    /// A passkey another password manager handed over; the key is PKCS#8 DER.
    pub fn import(credential_id: Vec<u8>, relying_party: &str, username: &str, user_handle: Vec<u8>, der: &[u8]) -> Result<Passkey> {
        let key = SigningKey::from_pkcs8_der(der)
            .map_err(|_| Error::Invalid("этот вид ключа входа Sandiq не поддерживает".into()))?;
        Ok(Passkey { credential_id, relying_party: relying_party.into(), username: username.into(), user_handle, key })
    }

    pub fn read(data: &EntryData) -> Option<Passkey> {
        let get = |name: &str| data.fields.iter().find(|f| f.name == name).map(|f| f.value.as_str());
        Some(Passkey {
            credential_id: decode64(get(CREDENTIAL_ID)?).ok()?,
            relying_party: get(RELYING_PARTY)?.trim().to_string(),
            username: get(USERNAME).unwrap_or(&data.username).to_string(),
            user_handle: decode64(get(USER_HANDLE).unwrap_or_default()).ok()?,
            key: SigningKey::from_pkcs8_pem(get(PRIVATE_KEY)?).ok()?,
        })
    }

    pub fn write(&self, data: &mut EntryData) -> Result<()> {
        let pem = self
            .key
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|e| Error::Invalid(e.to_string()))?;
        data.fields.retain(|f| !f.name.starts_with(PREFIX));
        for (name, value, protected) in [
            (CREDENTIAL_ID, encode64(&self.credential_id), true),
            (PRIVATE_KEY, pem.to_string(), true),
            (RELYING_PARTY, self.relying_party.clone(), false),
            (USERNAME, self.username.clone(), false),
            (USER_HANDLE, encode64(&self.user_handle), true),
        ] {
            data.fields.push(CustomField { name: name.into(), value, protected });
        }
        Ok(())
    }

    /// Authenticator data without a new credential. The counter stays 0: the
    /// key is on several devices, so there is nothing to count.
    fn auth_data(&self, flags: u8) -> Vec<u8> {
        let mut out = Sha256::digest(self.relying_party.as_bytes()).to_vec();
        out.push(flags);
        out.extend([0; 4]);
        out
    }

    /// Signs in: (authenticator data, DER signature).
    pub fn assert(&self, client_data_hash: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let data = self.auth_data(FLAGS);
        let signed = [data.as_slice(), client_data_hash].concat();
        let sig: Signature = self.key.sign(&signed);
        (data, sig.to_der().as_bytes().to_vec())
    }

    /// The attestation object ("none") a new passkey is registered with.
    pub fn attestation(&self) -> Vec<u8> {
        let mut data = self.auth_data(FLAGS | ATTESTED);
        data.extend([0; 16]); // no authenticator model
        data.extend((self.credential_id.len() as u16).to_be_bytes());
        data.extend(&self.credential_id);
        let point = self.key.verifying_key().to_sec1_point(false);
        // COSE key: {1: 2 (EC2), 3: -7 (ES256), -1: 1 (P-256), -2: x, -3: y}
        data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
        data.extend(point.x().expect("uncompressed").iter());
        data.extend([0x22, 0x58, 0x20]);
        data.extend(point.y().expect("uncompressed").iter());
        // {"fmt": "none", "attStmt": {}, "authData": bytes}
        let mut out = vec![0xa3];
        out.extend(b"\x63fmt\x64none\x67attStmt\xa0\x68authData\x59");
        out.extend((data.len() as u16).to_be_bytes());
        out.extend(data);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Verifier, VerifyingKey};

    /// What a site does with the attestation object: takes the public key out.
    fn registered_key(att: &[u8]) -> VerifyingKey {
        let xy = &att[att.len() - 67..];
        let point = [&[4u8], &xy[..32], &xy[35..]].concat();
        VerifyingKey::from_sec1_bytes(&point).unwrap()
    }

    #[test]
    fn a_site_accepts_the_sign_in() {
        let p = Passkey::create("example.uz", "me", b"user-1").unwrap();
        let mut data = EntryData::default();
        p.write(&mut data).unwrap();
        let stored = Passkey::read(&data).unwrap();
        assert_eq!(stored.credential_id, p.credential_id);
        assert_eq!(stored.user_handle, b"user-1");
        let hash = Sha256::digest(b"client data");
        let (auth, sig) = stored.assert(&hash);
        assert_eq!(auth.len(), 37);
        assert_eq!(&auth[..32], Sha256::digest(b"example.uz").as_slice());
        assert_eq!(auth[32], 0x1d);
        let signed = [auth.as_slice(), &hash].concat();
        let key = registered_key(&p.attestation());
        key.verify(&signed, &Signature::from_der(&sig).unwrap()).unwrap();
        assert!(key.verify(b"else", &Signature::from_der(&sig).unwrap()).is_err());
    }

    #[test]
    fn attestation_layout() {
        let p = Passkey::create("example.uz", "me", b"u").unwrap();
        let att = p.attestation();
        assert!(att.starts_with(b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x59"));
        let len = u16::from_be_bytes([att[29], att[30]]) as usize;
        let data = &att[31..];
        assert_eq!(data.len(), len);
        assert_eq!(data[32], 0x5d);
        assert_eq!(&data[53..55], &[0, 32]);
        assert_eq!(&data[55..87], p.credential_id);
    }

    #[test]
    fn imported_key_and_padding() {
        let p = Passkey::create("a.uz", "me", b"u").unwrap();
        let der = p.key.to_pkcs8_der().unwrap();
        let q = Passkey::import(vec![1, 2], "a.uz", "me", vec![3], der.as_bytes()).unwrap();
        assert_eq!(q.key.verifying_key(), p.key.verifying_key());
        assert!(Passkey::import(vec![1], "a.uz", "me", vec![], b"rsa?").is_err());
        assert_eq!(decode64("_-8=").unwrap(), decode64("/+8").unwrap());
    }
}
