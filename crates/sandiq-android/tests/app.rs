//! What a site checks in the answers the Android app hands to a browser.

use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use sandiq_android::{call, call_bytes};
use sandiq_mobile::{
    passkey::{decode64, encode64},
    App,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PW: &str = "correct horse battery staple tavern";

fn phone() -> (tempfile::TempDir, App) {
    let tmp = tempfile::tempdir().unwrap();
    let app = App::default();
    app.call("open", json!({ "home": tmp.path().join("v"), "device": "Android" })).unwrap();
    app.call("create", json!({ "password": PW })).unwrap();
    (tmp, app)
}

fn bytes(v: &Value) -> Vec<u8> {
    decode64(v.as_str().unwrap()).unwrap()
}

fn register(app: &App, exclude: &[&str]) -> Value {
    let request = json!({
        "challenge": "Y2hhbGxlbmdl", "rp": { "id": "example.uz", "name": "Example" },
        "user": { "id": "dTE", "name": "me", "displayName": "Me" },
        "pubKeyCredParams": [{ "type": "public-key", "alg": -257 }, { "type": "public-key", "alg": -7 }],
        "excludeCredentials": exclude.iter().map(|id| json!({ "type": "public-key", "id": id })).collect::<Vec<_>>(),
    });
    call(app, "passkey_create_json", json!({ "request": request.to_string(), "origin": "https://example.uz" }))
}

#[test]
fn a_site_accepts_the_passkey() {
    let (_tmp, app) = phone();
    let made = register(&app, &[])["ok"].clone();
    let r = &made["response"];
    let data: Value = serde_json::from_slice(&bytes(&r["clientDataJSON"])).unwrap();
    assert_eq!((&data["type"], &data["origin"]), (&json!("webauthn.create"), &json!("https://example.uz")));
    let auth = bytes(&r["authenticatorData"]);
    assert_eq!(&auth[..32], Sha256::digest(b"example.uz").as_slice());
    let der = bytes(&r["publicKey"]);
    assert_eq!(der.len(), 91);
    let key = VerifyingKey::from_sec1_bytes(&der[26..]).unwrap();

    let id = made["id"].as_str().unwrap();
    let request = json!({ "challenge": "bmV4dA", "rpId": "example.uz" }).to_string();
    let check = |args: Value, hash: Option<Vec<u8>>| {
        let got = call(&app, "passkey_get_json", args)["ok"].clone();
        let r = &got["response"];
        assert_eq!(r["userHandle"], "dTE");
        let hash = hash.unwrap_or_else(|| Sha256::digest(bytes(&r["clientDataJSON"])).to_vec());
        let signed = [bytes(&r["authenticatorData"]), hash].concat();
        key.verify(&signed, &Signature::from_der(&bytes(&r["signature"])).unwrap()).unwrap();
    };
    check(json!({ "request": request, "origin": "android:apk-key-hash:x", "credential_id": id }), None);
    // a browser gives the hash of its own client data
    let hash = vec![9u8; 32];
    check(json!({ "request": request, "origin": "https://example.uz", "credential_id": id, "client_data_hash": encode64(&hash) }), Some(hash));

    let other = json!({ "challenge": "bmV4dA", "rpId": "evil.uz" }).to_string();
    assert!(call(&app, "passkey_get_json", json!({ "request": other, "origin": "https://evil.uz", "credential_id": id }))["ok"].is_null());
}

#[test]
fn no_second_passkey_where_the_site_says_so() {
    let (_tmp, app) = phone();
    let id = register(&app, &[])["ok"]["id"].as_str().unwrap().to_string();
    assert_eq!(register(&app, &[&id])["kind"], "exists");
    assert!(register(&app, &["AQI"])["ok"].is_object());
}

#[test]
fn an_app_gets_only_its_own_logins() {
    let (_tmp, app) = phone();
    let save = json!({ "service": "androidapp://uz.bank", "title": "Банк", "username": "me", "password": "p" });
    assert_eq!(call(&app, "save_login", save.clone())["ok"]["updated"], false);
    assert_eq!(call(&app, "save_login", save)["ok"]["updated"], true);
    let found = |s: &str| call(&app, "match", json!({ "services": [s] }))["ok"].as_array().unwrap().len();
    assert_eq!(found("androidapp://uz.bank"), 1);
    assert_eq!(found("androidapp://uz.bank.evil"), 0);
    assert_eq!(found("https://uz.bank"), 0);
    assert_eq!(call(&app, "identities", Value::Null)["ok"][0]["apps"], json!(["uz.bank"]));
}

#[test]
fn bad_input_is_an_error_not_a_crash() {
    let (_tmp, app) = phone();
    for (m, a) in [(&b"entries"[..], &b"{"[..]), (b"\xff", b"{}"), (b"nothing", b""), (b"passkey_create_json", b"{}")] {
        let v: Value = serde_json::from_slice(&call_bytes(&app, m, a)).unwrap();
        assert!(v["error"].is_string(), "{v}");
    }
}
