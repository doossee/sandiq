//! The channel between the browser extension and the Sandiq app.
//! Protocol: `docs/browser-protocol.md`.

pub mod crypto;
pub mod frame;
pub mod install;

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use keepass::db::EntryId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sandiq_core::{
    keepass,
    model::{self, EntryData},
    totp, urlmatch, Vault,
};
use zeroize::Zeroizing;

pub use crypto::AppKeys;

pub const PROTOCOL_VERSION: u32 = 1;
const MAX_AGE_MS: i64 = 60_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("io: {0}")]
    Io(String),
}

/// What the bridge needs from the app.
pub trait Backend: Send + Sync {
    fn is_locked(&self) -> bool;
    /// Bring the app forward and ask for the master password / Touch ID.
    fn request_unlock(&self);
    /// Show "Connect browser «name»? Code: 123456" and wait for the answer.
    fn confirm_pairing(&self, name: &str, code: &str) -> bool;
    /// Run `f` on the unlocked vault; false if locked.
    fn with_vault(&self, f: &mut dyn FnMut(&mut Vault)) -> bool;
    /// The vault was changed by the browser: save and sync soon.
    fn changed(&self);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pairing {
    pub client_id: String,
    pub client_pub: String,
    pub name: String,
    pub created: String,
}

#[derive(Default, Serialize, Deserialize)]
struct PairingFile {
    clients: Vec<Pairing>,
}

/// Paired browsers, stored in `<dir>/pairings.json` (mode 600).
pub struct Pairings {
    path: PathBuf,
    file: PairingFile,
}

impl Pairings {
    pub fn load(path: &Path) -> Pairings {
        let file = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Pairings {
            path: path.to_path_buf(),
            file,
        }
    }

    fn save(&self) -> Result<(), Error> {
        let bytes = serde_json::to_vec_pretty(&self.file).map_err(|e| Error::Io(e.to_string()))?;
        sandiq_core::store::write_atomic(&self.path, &bytes).map_err(|e| Error::Io(e.to_string()))
    }

    pub fn list(&self) -> &[Pairing] {
        &self.file.clients
    }

    pub fn get(&self, client_id: &str) -> Option<&Pairing> {
        self.file.clients.iter().find(|p| p.client_id == client_id)
    }

    pub fn add(&mut self, client_pub: &str, name: &str) -> Result<String, Error> {
        // the same browser pairing again replaces its old record
        self.file.clients.retain(|p| p.client_pub != client_pub);
        let mut id = [0u8; 12];
        getrandom::fill(&mut id).expect("OS randomness");
        let client_id = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
        self.file.clients.push(Pairing {
            client_id: client_id.clone(),
            client_pub: client_pub.to_string(),
            name: name.chars().take(64).collect(),
            created: chrono_now(),
        });
        self.save()?;
        Ok(client_id)
    }

    pub fn remove(&mut self, client_id: &str) -> Result<(), Error> {
        self.file.clients.retain(|p| p.client_id != client_id);
        self.save()
    }
}

fn chrono_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    secs.to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct Bridge {
    keys: AppKeys,
    pairings: Mutex<Pairings>,
    backend: Arc<dyn Backend>,
    seen_nonces: Mutex<VecDeque<(i64, String)>>,
    session_keys: Mutex<HashMap<String, Zeroizing<[u8; 32]>>>,
}

/// Where the bridge keeps its files inside the Sandiq folder.
pub fn bridge_dir(vault_home: &Path) -> PathBuf {
    vault_home.join("browser")
}

pub fn socket_path(vault_home: &Path) -> PathBuf {
    vault_home.join("browser.sock")
}

impl Bridge {
    pub fn new(dir: &Path, backend: Arc<dyn Backend>) -> Result<Bridge, Error> {
        std::fs::create_dir_all(dir).map_err(|e| Error::Io(e.to_string()))?;
        let keys = AppKeys::load_or_create(&dir.join("app_key"))?;
        let pairings = Pairings::load(&dir.join("pairings.json"));
        Ok(Bridge {
            keys,
            pairings: Mutex::new(pairings),
            backend,
            seen_nonces: Mutex::new(VecDeque::new()),
            session_keys: Mutex::new(HashMap::new()),
        })
    }

    pub fn pairings(&self) -> Vec<Pairing> {
        self.pairings.lock().unwrap().list().to_vec()
    }

    pub fn unpair(&self, client_id: &str) -> Result<(), Error> {
        self.session_keys.lock().unwrap().remove(client_id);
        self.pairings.lock().unwrap().remove(client_id)
    }

    /// Handles one frame from the extension and returns the reply frame.
    pub fn handle_frame(&self, frame: &[u8]) -> Vec<u8> {
        let reply = match serde_json::from_slice::<Value>(frame) {
            Ok(v) => self.handle(&v),
            Err(_) => json!({"type": "error", "error": "bad-request"}),
        };
        serde_json::to_vec(&reply).unwrap_or_default()
    }

    pub fn handle(&self, msg: &Value) -> Value {
        match msg.get("type").and_then(Value::as_str) {
            Some("hello") => json!({
                "type": "hello",
                "v": PROTOCOL_VERSION,
                "app_pub": self.keys.public_b64(),
            }),
            Some("pair") => self.pair(msg),
            Some("msg") => self.encrypted(msg),
            _ => json!({"type": "error", "error": "bad-request"}),
        }
    }

    fn pair(&self, msg: &Value) -> Value {
        let Some(client_pub_b64) = msg.get("client_pub").and_then(Value::as_str) else {
            return json!({"type": "error", "error": "bad-request"});
        };
        let name = msg.get("name").and_then(Value::as_str).unwrap_or("Браузер");
        let Ok(client_pub) = crypto::decode_key(client_pub_b64) else {
            return json!({"type": "error", "error": "bad-request"});
        };
        let Ok((_, code)) = self.keys.derive(&client_pub) else {
            return json!({"type": "error", "error": "bad-request"});
        };
        if !self.backend.confirm_pairing(name, &code) {
            return json!({"type": "pair-result", "ok": false});
        }
        match self.pairings.lock().unwrap().add(client_pub_b64, name) {
            Ok(client_id) => json!({"type": "pair-result", "ok": true, "client_id": client_id}),
            Err(_) => json!({"type": "pair-result", "ok": false}),
        }
    }

    fn key_for(&self, client_id: &str) -> Option<Zeroizing<[u8; 32]>> {
        if let Some(k) = self.session_keys.lock().unwrap().get(client_id) {
            return Some(k.clone());
        }
        let pairing = self.pairings.lock().unwrap().get(client_id).cloned()?;
        let client_pub = crypto::decode_key(&pairing.client_pub).ok()?;
        let (key, _) = self.keys.derive(&client_pub).ok()?;
        self.session_keys
            .lock()
            .unwrap()
            .insert(client_id.to_string(), key.clone());
        Some(key)
    }

    fn fresh_nonce(&self, nonce: &str, ts: i64) -> bool {
        let mut seen = self.seen_nonces.lock().unwrap();
        let now = now_ms();
        while seen.front().map(|(t, _)| now - *t > 2 * MAX_AGE_MS).unwrap_or(false) {
            seen.pop_front();
        }
        if seen.iter().any(|(_, n)| n == nonce) {
            return false;
        }
        seen.push_back((ts.max(now), nonce.to_string()));
        true
    }

    fn encrypted(&self, msg: &Value) -> Value {
        let client_id = msg.get("client_id").and_then(Value::as_str).unwrap_or_default();
        let (Some(nonce), Some(data)) = (
            msg.get("nonce").and_then(Value::as_str),
            msg.get("data").and_then(Value::as_str),
        ) else {
            return json!({"type": "error", "error": "bad-request"});
        };
        let Some(key) = self.key_for(client_id) else {
            return json!({"type": "error", "error": "not-paired"});
        };
        let Ok(plain) = crypto::open(&key, client_id, "e2a", nonce, data) else {
            return json!({"type": "error", "error": "bad-request"});
        };
        let request: Value = match serde_json::from_slice(&plain) {
            Ok(v) => v,
            Err(_) => return json!({"type": "error", "error": "bad-request"}),
        };
        drop(plain);
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let ts = request.get("ts").and_then(Value::as_i64).unwrap_or(0);
        let mut reply = if (now_ms() - ts).abs() > MAX_AGE_MS {
            err("expired", "запрос устарел")
        } else if !self.fresh_nonce(nonce, ts) {
            err("replay", "повтор запроса")
        } else {
            self.command(&request)
        };
        reply["id"] = id;
        let plaintext = Zeroizing::new(serde_json::to_vec(&reply).unwrap_or_default());
        if let Value::Object(map) = &mut reply {
            // wipe secrets from the JSON value before it is dropped
            for (_, v) in map.iter_mut() {
                if let Value::String(s) = v {
                    zeroize::Zeroize::zeroize(s);
                }
            }
        }
        let (nonce, data) = crypto::seal(&key, client_id, "a2e", &plaintext);
        json!({"type": "msg", "client_id": client_id, "nonce": nonce, "data": data})
    }

    fn command(&self, req: &Value) -> Value {
        let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or_default();
        match cmd {
            "status" => json!({"ok": true, "locked": self.backend.is_locked()}),
            "unlock" => {
                self.backend.request_unlock();
                json!({"ok": true, "locked": self.backend.is_locked()})
            }
            "lookup" | "fill" | "totp" | "save-check" | "save" => {
                let mut out = err("locked", "база заблокирована");
                let mut changed = false;
                let ran = self.backend.with_vault(&mut |vault: &mut Vault| {
                    let (reply, did_change) = vault_command(vault, cmd, req);
                    out = reply;
                    changed = did_change;
                });
                if ran && changed {
                    self.backend.changed();
                }
                out
            }
            _ => err("bad-request", "неизвестная команда"),
        }
    }
}

fn err(code: &str, message: &str) -> Value {
    json!({"ok": false, "error": code, "message": message})
}

fn str_arg<'a>(req: &'a Value, name: &str) -> Option<&'a str> {
    req.get(name).and_then(Value::as_str)
}

/// Checks that entry `id` may be used on `url` inside tab `top_url`.
fn check_entry_for_page(vault: &Vault, id: EntryId, url: &str, top_url: &str, confirm_insecure: bool) -> Result<(), Value> {
    if model::entry_in_trash(vault.db(), id) {
        return Err(err("not-found", "запись не найдена"));
    }
    if !urlmatch::frame_allowed(top_url, url) {
        return Err(err("frame-not-allowed", "фрейм другого сайта"));
    }
    if urlmatch::is_insecure(url) && !confirm_insecure {
        return Err(err("insecure-needs-confirmation", "страница без https"));
    }
    if !urlmatch::entries_for_page(vault.db(), url).iter().any(|m| m.id == id) {
        return Err(err("url-mismatch", "запись не для этого сайта"));
    }
    Ok(())
}

/// Returns (reply, whether the vault was changed).
fn vault_command(vault: &mut Vault, cmd: &str, req: &Value) -> (Value, bool) {
    let (Some(url), Some(top_url)) = (str_arg(req, "url"), str_arg(req, "top_url")) else {
        // both are required: without top_url the frame check could not be done
        return (err("bad-request", "нужны url и top_url"), false);
    };
    let confirm_insecure = req.get("confirm_insecure").and_then(Value::as_bool).unwrap_or(false);
    // forms and fields in a frame of another site are never served
    if cmd != "lookup" && !urlmatch::frame_allowed(top_url, url) {
        return (err("frame-not-allowed", "фрейм другого сайта"), false);
    }
    let entry_id = str_arg(req, "entry").and_then(model::parse_entry_id);
    match cmd {
        "lookup" => {
            let frame_ok = urlmatch::frame_allowed(top_url, url);
            let entries: Vec<Value> = if frame_ok {
                urlmatch::entries_for_page(vault.db(), url)
                    .into_iter()
                    .filter_map(|m| {
                        let e = vault.db().entry(m.id)?;
                        Some(json!({
                            "id": m.id.uuid().to_string(),
                            "title": e.get_title().unwrap_or_default(),
                            "username": e.get_username().unwrap_or_default(),
                            "match": m.kind,
                            "has_otp": totp::otp_uri_of(&e).is_some(),
                        }))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (
                json!({"ok": true, "entries": entries, "insecure": urlmatch::is_insecure(url), "frame_ok": frame_ok}),
                false,
            )
        }
        "fill" | "totp" => {
            let Some(id) = entry_id else {
                return (err("bad-request", "нет entry"), false);
            };
            if let Err(e) = check_entry_for_page(vault, id, url, top_url, confirm_insecure) {
                return (e, false);
            }
            let entry = vault.db().entry(id).expect("checked");
            if cmd == "fill" {
                (
                    json!({
                        "ok": true,
                        "username": entry.get_username().unwrap_or_default(),
                        "password": entry.get_password().unwrap_or_default(),
                    }),
                    false,
                )
            } else {
                match totp::totp_of(&entry) {
                    Ok(t) => {
                        let c = t.code_now();
                        (json!({"ok": true, "code": c.code, "remaining": c.remaining}), false)
                    }
                    Err(_) => (err("not-found", "у записи нет 2FA"), false),
                }
            }
        }
        "save-check" => {
            let username = str_arg(req, "username").unwrap_or_default();
            let password = str_arg(req, "password").unwrap_or_default();
            let matches = urlmatch::entries_for_page(vault.db(), url);
            for m in &matches {
                let e = vault.db().entry(m.id).expect("exists");
                if e.get_username().unwrap_or_default() == username {
                    let state = if e.get_password().unwrap_or_default() == password {
                        "same"
                    } else {
                        "changed"
                    };
                    return (
                        json!({"ok": true, "state": state, "entry": m.id.uuid().to_string(),
                               "title": e.get_title().unwrap_or_default()}),
                        false,
                    );
                }
            }
            (json!({"ok": true, "state": "new"}), false)
        }
        "save" => {
            let username = str_arg(req, "username").unwrap_or_default().to_string();
            let password = Zeroizing::new(str_arg(req, "password").unwrap_or_default().to_string());
            if password.is_empty() {
                return (err("bad-request", "пустой пароль"), false);
            }
            let Some(origin) = urlmatch::parse_page(url) else {
                return (err("bad-request", "адрес"), false);
            };
            let result = match entry_id {
                Some(id) => {
                    // only an entry that belongs to this site may be changed
                    if !urlmatch::entries_for_page(vault.db(), url).iter().any(|m| m.id == id) {
                        return (err("url-mismatch", "запись не для этого сайта"), false);
                    }
                    vault.modify(|db| {
                        let mut d = model::read_entry(&db.entry(id).expect("matched"));
                        d.password = password.to_string();
                        if d.username.is_empty() {
                            d.username = username.clone();
                        }
                        model::update_entry(db, id, &d).map(|_| id)
                    })
                }
                None => vault.modify(|db| {
                    let mut d = EntryData::default();
                    d.title = origin.site.clone().unwrap_or_else(|| origin.host.clone());
                    d.username = username.clone();
                    d.password = password.to_string();
                    d.urls = vec![format!("{}://{}", origin.scheme, origin.host)];
                    model::add_entry(db, None, &d)
                }),
            };
            match result {
                Ok(id) => (json!({"ok": true, "entry": id.uuid().to_string()}), true),
                Err(e) => (err("internal", &e.to_string()), false),
            }
        }
        _ => (err("bad-request", "неизвестная команда"), false),
    }
}

/// Serves the bridge on a Unix socket (mode 600) in background threads.
#[cfg(unix)]
pub fn serve_unix(bridge: Arc<Bridge>, path: &Path) -> std::io::Result<std::thread::JoinHandle<()>> {
    use std::os::unix::{fs::PermissionsExt, net::UnixListener};
    let _ = std::fs::remove_file(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            if !same_user(&stream) {
                continue;
            }
            let bridge = bridge.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(24 * 3600)));
                let mut reader = match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => return,
                };
                while let Ok(Some(frame)) = frame::read_frame(&mut reader) {
                    let reply = Zeroizing::new(bridge.handle_frame(&frame));
                    if frame::write_frame(&mut stream, &reply).is_err() {
                        break;
                    }
                }
            });
        }
    }))
}

/// Only processes of the same user may talk to the app (the socket is 600
/// too; this is a second check).
#[cfg(unix)]
fn same_user(stream: &std::os::unix::net::UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let fd = stream.as_raw_fd();
    let me = unsafe { libc_geteuid() };
    peer_uid(fd).map(|uid| uid == me).unwrap_or(false)
}

#[cfg(unix)]
extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}

#[cfg(target_os = "linux")]
fn peer_uid(fd: i32) -> Option<u32> {
    #[repr(C)]
    struct Ucred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, val: *mut std::ffi::c_void, len: *mut u32) -> i32;
    }
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    let mut cred = Ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<Ucred>() as u32;
    let rc = unsafe { getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &mut cred as *mut _ as *mut _, &mut len) };
    (rc == 0).then_some(cred.uid)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn peer_uid(fd: i32) -> Option<u32> {
    extern "C" {
        fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
    }
    let mut uid = 0u32;
    let mut gid = 0u32;
    let rc = unsafe { getpeereid(fd, &mut uid, &mut gid) };
    (rc == 0).then_some(uid)
}
