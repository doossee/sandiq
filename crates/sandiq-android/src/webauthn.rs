//! What Android's Credential Manager wants from a passkey provider: the request
//! and the answer are the JSON of the WebAuthn API.

use sandiq_core::Error;
use sandiq_mobile::{
    answer, failed_kind,
    passkey::{decode64, encode64},
    App,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::failed;

#[derive(Deserialize)]
struct Args {
    /// The WebAuthn request as the site or app wrote it.
    request: String,
    /// `https://…` from a trusted browser, `android:apk-key-hash:…` for an app.
    origin: String,
    /// Browsers make the client data themselves and give only its hash.
    client_data_hash: Option<String>,
    /// Sign-in: the passkey the person chose.
    #[serde(default)]
    credential_id: String,
}

/// (client data JSON, its hash to sign)
fn client_data(kind: &str, a: &Args, request: &Value) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let challenge = request["challenge"].as_str().ok_or_else(|| Error::Invalid("нет challenge".into()))?;
    let data = json!({ "type": kind, "challenge": challenge, "origin": a.origin, "crossOrigin": false })
        .to_string()
        .into_bytes();
    let hash = match &a.client_data_hash {
        Some(h) => decode64(h)?,
        None => Sha256::digest(&data).to_vec(),
    };
    if hash.len() != 32 {
        return Err(Error::Invalid("client_data_hash".into()));
    }
    Ok((data, hash))
}

fn parse(args: Value) -> Result<(Args, Value), Error> {
    let a: Args = serde_json::from_value(args).map_err(|e| Error::Invalid(e.to_string()))?;
    let request = serde_json::from_str(&a.request).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok((a, request))
}

pub fn get(app: &App, args: Value) -> Value {
    let run = || {
        let (a, request) = parse(args)?;
        let site = request["rpId"].as_str().ok_or_else(|| Error::Invalid("нет rpId".into()))?;
        let (data, hash) = client_data("webauthn.get", &a, &request)?;
        let signed = app.call(
            "passkey_assert",
            json!({ "relying_party": site, "credential_id": a.credential_id, "client_data_hash": encode64(&hash) }),
        )?;
        Ok(json!({
            "id": a.credential_id, "rawId": a.credential_id, "type": "public-key", "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
            "response": {
                "clientDataJSON": encode64(&data),
                "authenticatorData": signed["authenticator_data"],
                "signature": signed["signature"],
                "userHandle": signed["user_handle"],
            },
        }))
    };
    answer(run())
}

pub fn create(app: &App, args: Value) -> Value {
    let (a, request) = match parse(args) {
        Ok(p) => p,
        Err(e) => return answer(Err(e)),
    };
    let Some(site) = request["rp"]["id"].as_str() else { return failed("нет rp.id", "other") };
    // an empty list means the defaults, and ES256 is one of them
    let algorithms = request["pubKeyCredParams"].as_array().cloned().unwrap_or_default();
    if !algorithms.is_empty() && !algorithms.iter().any(|p| p["alg"] == -7) {
        return failed("сайт не принимает ключи ES256", "unsupported");
    }
    let run = || {
        let (data, _) = client_data("webauthn.create", &a, &request)?;
        let known = app.call("passkeys", json!({ "services": [site] }))?;
        let excluded = request["excludeCredentials"].as_array().cloned().unwrap_or_default();
        let taken = excluded.iter().filter_map(|c| decode64(c["id"].as_str()?).ok()).any(|id| {
            let id = encode64(&id);
            known.as_array().is_some_and(|k| k.iter().any(|p| p["credential_id"] == id.as_str()))
        });
        if taken {
            return Ok::<_, Error>(None);
        }
        let made = app.call(
            "passkey_register",
            json!({ "relying_party": site, "username": request["user"]["name"].as_str().unwrap_or_default(),
                "user_handle": request["user"]["id"].as_str().unwrap_or_default() }),
        )?;
        let attestation = decode64(made["attestation"].as_str().unwrap_or_default())?;
        let (auth, key) = split(&attestation).ok_or_else(|| Error::Invalid("attestation".into()))?;
        Ok(Some(json!({
            "id": made["credential_id"], "rawId": made["credential_id"], "type": "public-key", "authenticatorAttachment": "platform",
            "clientExtensionResults": { "credProps": { "rk": true } },
            "response": {
                "clientDataJSON": encode64(&data),
                "attestationObject": encode64(&attestation),
                "authenticatorData": encode64(auth),
                "publicKey": encode64(&key),
                "publicKeyAlgorithm": -7,
                "transports": ["internal", "hybrid"],
            },
        })))
    };
    match run() {
        Ok(None) => failed("для этого сайта passkey уже есть в Sandiq", "exists"),
        Ok(Some(v)) => answer(Ok(v)),
        Err(e) => failed(&e.to_string(), failed_kind(&e)),
    }
}

/// The authenticator data and the public key (DER) out of the attestation
/// object [`sandiq_mobile::passkey::Passkey::attestation`] writes.
fn split(attestation: &[u8]) -> Option<(&[u8], Vec<u8>)> {
    const HEAD: usize = 31;
    // SubjectPublicKeyInfo of an uncompressed P-256 point, up to the point
    const SPKI: &[u8] = b"\x30\x59\x30\x13\x06\x07\x2a\x86\x48\xce\x3d\x02\x01\x06\x08\x2a\x86\x48\xce\x3d\x03\x01\x07\x03\x42\x00\x04";
    let auth = attestation.get(HEAD..)?;
    let xy = auth.get(auth.len().checked_sub(67)?..)?;
    Some((auth, [SPKI, &xy[..32], &xy[35..]].concat()))
}
