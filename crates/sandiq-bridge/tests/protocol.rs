//! The browser protocol from the extension's side (simulated in Rust).
//! Covers acceptance criterion 7 at the protocol level: fills on github.com,
//! google.com, app.example.uz; refuses example.uz.evil.com and foreign frames.

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use sandiq_bridge::{crypto, Backend, Bridge};
use sandiq_core::{
    config::{Paths, Settings},
    model::{self, EntryData},
    store::KdfParams,
    Vault,
};
use x25519_dalek::{PublicKey, StaticSecret};

struct TestBackend {
    vault: Mutex<Option<Vault>>,
    approve: AtomicBool,
    codes: Mutex<Vec<String>>,
    unlock_requests: AtomicUsize,
    changes: AtomicUsize,
}

impl Backend for TestBackend {
    fn is_locked(&self) -> bool {
        self.vault.lock().unwrap().is_none()
    }
    fn request_unlock(&self) {
        self.unlock_requests.fetch_add(1, Ordering::SeqCst);
    }
    fn confirm_pairing(&self, _name: &str, code: &str) -> bool {
        self.codes.lock().unwrap().push(code.to_string());
        self.approve.load(Ordering::SeqCst)
    }
    fn with_vault(&self, f: &mut dyn FnMut(&mut Vault)) -> bool {
        match self.vault.lock().unwrap().as_mut() {
            Some(v) => {
                f(v);
                true
            }
            None => false,
        }
    }
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }
}

fn entry(title: &str, user: &str, pw: &str, url: &str, otp: &str) -> EntryData {
    let mut d = EntryData::default();
    d.title = title.into();
    d.username = user.into();
    d.password = pw.into();
    d.urls = vec![url.into()];
    d.otp = otp.into();
    d
}

struct Setup {
    _tmp: tempfile::TempDir,
    backend: Arc<TestBackend>,
    bridge: Bridge,
}

fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("v"));
    let mut vault = Vault::create(
        paths.clone(),
        Settings::default(),
        "correct horse battery staple tavern",
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    vault
        .modify(|db| {
            model::add_entry(db, None, &entry("GitHub", "octo", "gh-pass", "https://github.com", "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"))?;
            model::add_entry(db, None, &entry("Google", "me@gmail.com", "g-pass", "https://accounts.google.com", ""))?;
            model::add_entry(db, None, &entry("Example", "admin", "example-pass", "example.uz", ""))?;
            model::add_entry(db, None, &entry("Old router", "admin", "router-pass", "http://192.168.1.1", ""))
        })
        .unwrap();
    vault.save().unwrap();
    let backend = Arc::new(TestBackend {
        vault: Mutex::new(Some(vault)),
        approve: AtomicBool::new(true),
        codes: Mutex::new(Vec::new()),
        unlock_requests: AtomicUsize::new(0),
        changes: AtomicUsize::new(0),
    });
    let bridge = Bridge::new(&tmp.path().join("browser"), backend.clone()).unwrap();
    Setup {
        _tmp: tmp,
        backend,
        bridge,
    }
}

/// The extension side.
struct Client {
    secret: StaticSecret,
    public: PublicKey,
    app_pub: [u8; 32],
    client_id: String,
    key: [u8; 32],
    next_id: u64,
}

impl Client {
    fn new(bridge: &Bridge) -> Client {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).unwrap();
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        let hello = bridge.handle(&json!({"type": "hello", "v": 1}));
        let app_pub = crypto::decode_key(hello["app_pub"].as_str().unwrap()).unwrap();
        Client {
            secret,
            public,
            app_pub,
            client_id: String::new(),
            key: [0; 32],
            next_id: 1,
        }
    }

    fn code(&self) -> String {
        let shared = self.secret.diffie_hellman(&PublicKey::from(self.app_pub));
        let (key, code) = crypto::derive_from_shared(shared.as_bytes(), self.public.as_bytes(), &self.app_pub);
        let _ = key;
        code
    }

    fn pair(&mut self, bridge: &Bridge) -> Value {
        let reply = bridge.handle(&json!({
            "type": "pair",
            "client_pub": B64.encode(self.public.as_bytes()),
            "name": "Chrome test",
        }));
        if reply["ok"] == true {
            self.client_id = reply["client_id"].as_str().unwrap().to_string();
            let shared = self.secret.diffie_hellman(&PublicKey::from(self.app_pub));
            let (key, _) = crypto::derive_from_shared(shared.as_bytes(), self.public.as_bytes(), &self.app_pub);
            self.key = *key;
        }
        reply
    }

    fn envelope(&mut self, cmd: &str, args: Value) -> Value {
        let mut req = args;
        req["cmd"] = json!(cmd);
        req["id"] = json!(self.next_id);
        req["ts"] = json!(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64);
        self.next_id += 1;
        let (nonce, data) = crypto::seal(&self.key, &self.client_id, "e2a", req.to_string().as_bytes());
        json!({"type": "msg", "client_id": self.client_id, "nonce": nonce, "data": data})
    }

    fn open(&self, reply: &Value) -> Value {
        assert_eq!(reply["type"], "msg", "{reply}");
        let plain = crypto::open(
            &self.key,
            &self.client_id,
            "a2e",
            reply["nonce"].as_str().unwrap(),
            reply["data"].as_str().unwrap(),
        )
        .unwrap();
        serde_json::from_slice(&plain).unwrap()
    }

    fn call(&mut self, bridge: &Bridge, cmd: &str, args: Value) -> Value {
        let env = self.envelope(cmd, args);
        let reply = bridge.handle(&env);
        self.open(&reply)
    }
}

fn paired() -> (Setup, Client) {
    let s = setup();
    let mut c = Client::new(&s.bridge);
    assert_eq!(c.pair(&s.bridge)["ok"], true);
    (s, c)
}

fn lookup_titles(c: &mut Client, b: &Bridge, url: &str, top: &str) -> Vec<String> {
    let r = c.call(b, "lookup", json!({"url": url, "top_url": top}));
    assert_eq!(r["ok"], true, "{r}");
    r["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap().to_string())
        .collect()
}

fn id_of(c: &mut Client, b: &Bridge, url: &str) -> String {
    let r = c.call(b, "lookup", json!({"url": url, "top_url": url}));
    r["entries"][0]["id"].as_str().unwrap().to_string()
}

#[test]
fn pairing_codes_match_and_refusal_is_respected() {
    let s = setup();
    let mut c = Client::new(&s.bridge);
    s.backend.approve.store(false, Ordering::SeqCst);
    assert_eq!(c.pair(&s.bridge)["ok"], false);
    s.backend.approve.store(true, Ordering::SeqCst);
    assert_eq!(c.pair(&s.bridge)["ok"], true);
    let shown_by_app = s.backend.codes.lock().unwrap().last().unwrap().clone();
    assert_eq!(shown_by_app, c.code(), "both sides show the same 6-digit code");
    assert_eq!(shown_by_app.len(), 6);
    assert_eq!(s.bridge.pairings().len(), 1);
}

#[test]
fn fills_on_the_right_sites() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    assert_eq!(lookup_titles(&mut c, b, "https://github.com/login", "https://github.com/login"), vec!["GitHub"]);
    assert_eq!(lookup_titles(&mut c, b, "https://accounts.google.com/signin", "https://accounts.google.com/"), vec!["Google"]);
    assert_eq!(lookup_titles(&mut c, b, "https://app.example.uz/login", "https://app.example.uz/"), vec!["Example"]);

    let id = id_of(&mut c, b, "https://app.example.uz/login");
    let r = c.call(b, "fill", json!({"entry": id, "url": "https://app.example.uz/login", "top_url": "https://app.example.uz/login"}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["username"], "admin");
    assert_eq!(r["password"], "example-pass");

    let gh = id_of(&mut c, b, "https://github.com/login");
    let r = c.call(b, "totp", json!({"entry": gh, "url": "https://github.com/login", "top_url": "https://github.com/login"}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["code"].as_str().unwrap().len(), 6);
}

#[test]
fn refuses_lookalike_domains_and_foreign_frames() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    assert!(lookup_titles(&mut c, b, "https://example.uz.evil.com/login", "https://example.uz.evil.com/").is_empty());
    assert!(lookup_titles(&mut c, b, "https://evil-example.uz/", "https://evil-example.uz/").is_empty());

    let id = id_of(&mut c, b, "https://app.example.uz/login");
    // asking for the Example password on a lookalike domain
    let r = c.call(b, "fill", json!({"entry": id, "url": "https://example.uz.evil.com/login", "top_url": "https://example.uz.evil.com/login"}));
    assert_eq!(r["ok"], false);
    assert_eq!(r["error"], "url-mismatch");
    // a Example frame embedded in an evil page
    let r = c.call(b, "lookup", json!({"url": "https://app.example.uz/login", "top_url": "https://evil.com/"}));
    assert_eq!(r["frame_ok"], false);
    assert!(r["entries"].as_array().unwrap().is_empty());
    let r = c.call(b, "fill", json!({"entry": id, "url": "https://app.example.uz/login", "top_url": "https://evil.com/"}));
    assert_eq!(r["error"], "frame-not-allowed");
    // same-site frame is fine
    let r = c.call(b, "fill", json!({"entry": id, "url": "https://auth.example.uz/frame", "top_url": "https://app.example.uz/"}));
    assert_eq!(r["ok"], true, "{r}");
}

#[test]
fn top_url_is_required() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    let id = id_of(&mut c, b, "https://github.com/login");
    for cmd in ["lookup", "fill", "totp", "save-check", "save"] {
        let r = c.call(b, cmd, json!({"entry": id, "url": "https://github.com/login", "username": "u", "password": "p"}));
        assert_eq!(r["error"], "bad-request", "{cmd}: {r}");
    }
}

#[test]
fn http_needs_confirmation() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    let r = c.call(b, "lookup", json!({"url": "http://192.168.1.1/", "top_url": "http://192.168.1.1/"}));
    assert_eq!(r["insecure"], true);
    let id = r["entries"][0]["id"].as_str().unwrap().to_string();
    let r = c.call(b, "fill", json!({"entry": id, "url": "http://192.168.1.1/", "top_url": "http://192.168.1.1/"}));
    assert_eq!(r["error"], "insecure-needs-confirmation");
    let r = c.call(b, "fill", json!({"entry": id, "url": "http://192.168.1.1/", "top_url": "http://192.168.1.1/", "confirm_insecure": true}));
    assert_eq!(r["password"], "router-pass");
    // the 2FA code is inserted into the page too, so the same rule applies
    let r = c.call(b, "totp", json!({"entry": id, "url": "http://192.168.1.1/", "top_url": "http://192.168.1.1/"}));
    assert_eq!(r["error"], "insecure-needs-confirmation");
}

#[test]
fn save_new_and_changed_passwords() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    let gh = "https://github.com/login";
    let r = c.call(b, "save-check", json!({"url": gh, "top_url": gh, "username": "octo", "password": "gh-pass"}));
    assert_eq!(r["state"], "same");
    let r = c.call(b, "save-check", json!({"url": gh, "top_url": gh, "username": "octo", "password": "new"}));
    assert_eq!(r["state"], "changed");
    let id = r["entry"].as_str().unwrap().to_string();
    let r = c.call(b, "save", json!({"url": gh, "top_url": gh, "username": "octo", "password": "gh-pass-2", "entry": id}));
    assert_eq!(r["ok"], true, "{r}");
    let r = c.call(b, "fill", json!({"entry": id, "url": "https://github.com/login", "top_url": "https://github.com/login"}));
    assert_eq!(r["password"], "gh-pass-2");

    let hn = "https://news.ycombinator.com/login";
    let r = c.call(b, "save-check", json!({"url": hn, "top_url": hn, "username": "pg", "password": "x"}));
    assert_eq!(r["state"], "new");
    // a login form in a frame of another site cannot save
    let r = c.call(b, "save", json!({"url": hn, "top_url": "https://evil.com/", "username": "pg", "password": "hn-pass"}));
    assert_eq!(r["error"], "frame-not-allowed");
    let r = c.call(b, "save", json!({"url": hn, "top_url": hn, "username": "pg", "password": "hn-pass"}));
    assert_eq!(r["ok"], true);
    assert_eq!(lookup_titles(&mut c, b, "https://news.ycombinator.com/", "https://news.ycombinator.com/"), vec!["ycombinator.com"]);
    assert_eq!(s.backend.changes.load(Ordering::SeqCst), 2);

    // an entry of another site cannot be overwritten through this page
    let gh = id_of(&mut c, b, "https://github.com/");
    let r = c.call(b, "save", json!({"url": "https://evil.com/", "top_url": "https://evil.com/", "username": "octo", "password": "stolen", "entry": gh}));
    assert_eq!(r["error"], "url-mismatch");
}

#[test]
fn locked_vault_asks_to_unlock() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    let vault = s.backend.vault.lock().unwrap().take();
    drop(vault);
    assert_eq!(c.call(b, "status", json!({}))["locked"], true);
    assert_eq!(c.call(b, "lookup", json!({"url": "https://github.com/", "top_url": "https://github.com/"}))["error"], "locked");
    c.call(b, "unlock", json!({}));
    assert_eq!(s.backend.unlock_requests.load(Ordering::SeqCst), 1);
}

#[test]
fn rejects_unpaired_replayed_stale_and_tampered_messages() {
    let (s, mut c) = paired();
    let b = &s.bridge;
    // replay
    let env = c.envelope("status", json!({}));
    assert_eq!(c.open(&b.handle(&env))["ok"], true);
    assert_eq!(c.open(&b.handle(&env))["error"], "replay");
    // stale timestamp
    let mut req = json!({"cmd": "status", "id": 99, "ts": 1_000});
    req["x"] = json!(1);
    let (nonce, data) = crypto::seal(&c.key, &c.client_id, "e2a", req.to_string().as_bytes());
    let r = b.handle(&json!({"type": "msg", "client_id": c.client_id, "nonce": nonce, "data": data}));
    assert_eq!(c.open(&r)["error"], "expired");
    // a reply cannot be fed back as a request (direction is bound)
    let reply = b.handle(&c.envelope("status", json!({})));
    let r = b.handle(&reply);
    assert_eq!(r["error"], "bad-request");
    // tampered ciphertext
    let mut env = c.envelope("status", json!({}));
    let mut data = B64.decode(env["data"].as_str().unwrap()).unwrap();
    data[0] ^= 1;
    env["data"] = json!(B64.encode(data));
    assert_eq!(b.handle(&env)["error"], "bad-request");
    // unknown client
    let mut other = Client::new(b);
    other.client_id = "nope".into();
    let env = other.envelope("status", json!({}));
    assert_eq!(b.handle(&env)["error"], "not-paired");
    // after unpairing the old client is refused
    b.unpair(&c.client_id).unwrap();
    let env = c.envelope("status", json!({}));
    assert_eq!(b.handle(&env)["error"], "not-paired");
}
