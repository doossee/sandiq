//! The calls the iPhone app makes, against a vault from "the Mac".
#![allow(clippy::field_reassign_with_default)]

use std::path::PathBuf;

use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    model::{self, EntryData},
    repo::Auth,
    store::KdfParams,
    Vault,
};
use sandiq_mobile::{passkey, App};
use serde_json::{json, Value};

const PW: &str = "correct horse battery staple tavern";

struct World {
    _tmp: tempfile::TempDir,
    mac: Vault,
    remote: PathBuf,
    home: PathBuf,
    phone: App,
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remote.git");
    git2::Repository::init_bare(&remote).unwrap();
    let settings = Settings {
        remote: Some(RemoteConfig { url: remote.to_string_lossy().into(), branch: "main".into() }),
        ..Settings::default()
    };
    let mut mac = Vault::create(Paths::new(tmp.path().join("mac")), settings, PW, KdfParams::insecure_for_tests()).unwrap();
    let mut d = EntryData::default();
    d.title = "GitHub".into();
    d.username = "me".into();
    d.password = "pw".into();
    d.urls = vec!["https://github.com".into()];
    d.otp = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into();
    mac.modify(|db| model::add_entry(db, None, &d)).unwrap();
    mac.save().unwrap();
    mac.sync(&Auth::none(), None).unwrap();
    let home = tmp.path().join("phone");
    let phone = App::default();
    let s = phone.call("open", json!({ "home": home, "device": "iPhone" })).unwrap();
    assert_eq!(s["initialized"], false);
    phone.call("connect", json!({ "repo": remote, "password": PW })).unwrap();
    World { _tmp: tmp, mac, remote, home, phone }
}

fn call(w: &World, m: &str, a: Value) -> Value {
    w.phone.call(m, a).unwrap_or_else(|e| panic!("{m}: {e}"))
}

fn mac_sync(w: &mut World) {
    w.mac.sync(&Auth::none(), None).unwrap();
}

#[test]
fn edits_travel_between_phone_and_mac() {
    let mut w = world();
    let list = call(&w, "entries", json!({}));
    let id = list[0]["id"].clone();
    let mut e = call(&w, "entry", json!({ "id": id }));
    assert_eq!(e["data"]["password"], "pw");
    assert_eq!(call(&w, "code", json!({ "id": id }))["code"].as_str().unwrap().len(), 6);
    e["data"]["password"] = json!("from phone");
    call(&w, "save", json!({ "id": id, "data": e["data"] }));
    call(&w, "save", json!({ "data": { "title": "New", "otp": "JBSW Y3DP EHPK 3PXP" } }));
    call(&w, "sync", json!({}));
    mac_sync(&mut w);
    let titles: Vec<_> = model::list_entries(w.mac.db(), false).into_iter().map(|s| (s.title, s.has_otp)).collect();
    assert!(titles.contains(&("New".into(), true)), "{titles:?}");
    let gh = w.mac.db().iter_all_entries().find(|e| e.get_title() == Some("GitHub")).unwrap();
    assert_eq!(gh.get_password(), Some("from phone"));
    call(&w, "delete", json!({ "id": id }));
    assert_eq!(call(&w, "entries", json!({})).as_array().unwrap().len(), 1);
    assert_eq!(call(&w, "entries", json!({ "trash": true }))[0]["id"], id);
}

#[test]
fn opens_with_the_key_from_the_keychain() {
    let w = world();
    let key = call(&w, "key", Value::Null);
    call(&w, "lock", Value::Null);
    assert!(w.phone.call("entries", json!({})).is_err());
    // the AutoFill extension is another process
    let ext = App::default();
    ext.call("open", json!({ "home": w.home })).unwrap();
    assert!(ext.call("unlock", json!({ "password": "wrong password here" })).is_err());
    ext.call("unlock", json!({ "key": key })).unwrap();
    let found = |s: &str| ext.call("match", json!({ "services": [s] })).unwrap().as_array().unwrap().len();
    assert_eq!(found("github.com"), 1);
    assert_eq!(found("https://gist.github.com/login"), 1);
    assert_eq!(found("github.com.evil.uz"), 0);
}

#[test]
fn a_passkey_made_by_the_extension_reaches_the_app_and_the_mac() {
    let mut w = world();
    let ext = App::default();
    ext.call("open", json!({ "home": w.home })).unwrap();
    ext.call("unlock", json!({ "password": PW })).unwrap();
    let hash = passkey::encode64(&[7; 32]);
    let made = ext
        .call("passkey_register", json!({ "relying_party": "github.com", "username": "me", "user_handle": "dTE" }))
        .unwrap();
    // it went into the login that was there; an app edit does not lose it
    let id = call(&w, "entries", json!({}))[0]["id"].clone();
    call(&w, "save", json!({ "id": id, "data": { "title": "GitHub", "username": "me", "password": "2", "urls": ["https://github.com"] } }));
    let e = call(&w, "entry", json!({ "id": id }));
    assert_eq!(e["passkey"]["relying_party"], "github.com");
    assert!(e["data"]["fields"].as_array().unwrap().is_empty(), "the private key is not shown as a field");
    let sign = json!({ "relying_party": "github.com", "credential_id": made["credential_id"], "client_data_hash": hash });
    assert_eq!(call(&w, "passkey_assert", sign)["user_handle"], "dTE");
    // another site cannot use it
    let other = json!({ "relying_party": "evil.uz", "credential_id": made["credential_id"], "client_data_hash": hash });
    assert!(w.phone.call("passkey_assert", other).is_err());
    call(&w, "sync", json!({}));
    mac_sync(&mut w);
    let gh = w.mac.db().iter_all_entries().find(|e| e.get_title() == Some("GitHub")).unwrap();
    assert!(gh.fields.contains_key("KPEX_PASSKEY_PRIVATE_KEY_PEM"));
}

#[test]
fn import_from_apple_passwords() {
    let w = world();
    let key = {
        use p256::pkcs8::EncodePrivateKey;
        let k = p256::ecdsa::SigningKey::from_slice(&[7; 32]).unwrap();
        passkey::encode64(k.to_pkcs8_der().unwrap().as_bytes())
    };
    let items = json!([
        { "title": "GitHub", "username": "me", "password": "pw", "urls": ["https://github.com"],
          "passkeys": [{ "credential_id": "AQI", "relying_party": "github.com", "username": "me", "user_handle": "dQ", "key": key }] },
        { "title": "Shop", "username": "me", "password": "s", "urls": ["https://shop.uz"], "otp": "JBSWY3DPEHPK3PXP" },
        { "title": "Only key", "passkeys": [{ "credential_id": "AQM", "relying_party": "only.uz", "username": "u", "user_handle": "dQ", "key": key }] },
        { "title": "RSA", "passkeys": [{ "credential_id": "AQQ", "relying_party": "rsa.uz", "key": "AAAA" }] }
    ]);
    let r = call(&w, "import", items.clone());
    assert_eq!(r, json!({ "added": 1, "duplicates": 1, "changed": 0, "passkeys": 2, "unsupported_passkeys": 1 }));
    assert_eq!(call(&w, "entries", json!({})).as_array().unwrap().len(), 3);
    // again: nothing twice
    let r = call(&w, "import", items);
    assert_eq!((&r["added"], &r["passkeys"]), (&json!(0), &json!(0)));
    let ids = call(&w, "identities", Value::Null);
    assert!(!ids.to_string().contains("PRIVATE"));
    assert_eq!(ids.as_array().unwrap().iter().filter(|i| !i["passkey"].is_null()).count(), 2);
    assert!(w.remote.exists());
}

#[test]
fn a_login_typed_on_a_site_is_saved_once() {
    let w = world();
    let save = |service: &str, user: &str, pw: &str| {
        call(&w, "save_login", json!({ "service": service, "username": user, "password": pw }))["updated"] == true
    };
    assert!(save("https://github.com/login", "me", "new"));
    assert!(!save("https://shop.uz/signup?x=1", "me", "s"));
    assert!(!save("github.com", "second", "s"));
    let found = call(&w, "entries", json!({ "query": "shop" }));
    assert_eq!((&found[0]["title"], &found[0]["urls"]), (&json!("shop.uz"), &json!(["https://shop.uz"])));
    assert_eq!(call(&w, "entries", json!({})).as_array().unwrap().len(), 3);
}

#[test]
fn a_new_vault_on_the_phone() {
    let tmp = tempfile::tempdir().unwrap();
    let phone = App::default();
    phone.call("open", json!({ "home": tmp.path().join("v"), "device": "iPhone" })).unwrap();
    assert!(phone.call("create", json!({ "password": "short" })).is_err());
    let s = phone.call("create", json!({ "password": PW })).unwrap();
    assert_eq!((&s["initialized"], &s["unlocked"]), (&json!(true), &json!(true)));
    assert_eq!(phone.call("sync", json!({})).unwrap()["outcome"]["result"], "no_remote");
}
