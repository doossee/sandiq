//! The Sandiq core for the iPhone app and its AutoFill extension.
//!
//! The Swift side calls one function, [`sandiq_call`]: a method name and JSON
//! arguments in, `{"ok": …}` or `{"error": "…", "kind": "…"}` out. The open
//! vault lives here. Calls block (Argon2, network): Swift makes them off the
//! main thread. Network steps do not hold the vault, so lists and entries keep
//! answering while a sync runs.

#![allow(clippy::field_reassign_with_default)]

pub mod passkey;

use std::{
    ffi::{c_char, CStr, CString},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, MutexGuard,
    },
    time::Duration,
};

use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    generator,
    github::{self, TokenStore},
    import,
    keepass::{db::EntryId, Database},
    model::{self, EntryData},
    search,
    store::KdfParams,
    totp, urlmatch,
    vault::{record_sync_result, PushResult},
    Error, MasterKey, Result, SyncOutcome, Vault,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use passkey::{decode64, encode64, Passkey};

#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

/// The app: one vault folder, open or closed.
#[derive(Default)]
pub struct App {
    home: Mutex<Option<Paths>>,
    vault: Mutex<Option<Vault>>,
    syncing: Mutex<()>,
    cancel_login: AtomicBool,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn args<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| Error::Invalid(e.to_string()))
}

/// The word the app tells errors apart by.
pub fn failed_kind(e: &Error) -> &'static str {
    match e {
        Error::WrongKeyOrCorrupt => "password",
        Error::RemoteKeyMismatch => "remote_password",
        Error::Offline(_) => "offline",
        Error::GitHub(_) => "github",
        Error::RepoNotFound => "repo",
        _ => "other",
    }
}

#[derive(Deserialize)]
struct Open {
    home: String,
    #[serde(default)]
    device: String,
}
#[derive(Deserialize)]
struct Unlock {
    password: Option<Zeroizing<String>>,
    key: Option<Zeroizing<String>>,
}
#[derive(Deserialize)]
struct Connect {
    repo: String,
    #[serde(default)]
    branch: Option<String>,
    password: Zeroizing<String>,
}
#[derive(Deserialize)]
struct Id {
    id: String,
}
#[derive(Deserialize)]
struct Query {
    #[serde(default)]
    query: String,
    #[serde(default)]
    trash: bool,
}
#[derive(Deserialize)]
struct Save {
    id: Option<String>,
    data: EntryData,
}
#[derive(Deserialize)]
struct Create {
    password: Zeroizing<String>,
}
#[derive(Deserialize)]
struct SaveLogin {
    service: String,
    #[serde(default)]
    title: String,
    username: String,
    password: Zeroizing<String>,
}
#[derive(Deserialize)]
struct Site {
    /// Addresses or bare domains the system asks a login for.
    services: Vec<String>,
}
#[derive(Deserialize)]
struct Assert {
    relying_party: String,
    credential_id: String,
    client_data_hash: String,
}
#[derive(Deserialize)]
struct Register {
    relying_party: String,
    username: String,
    user_handle: String,
}
#[derive(Deserialize)]
struct ImportItem {
    #[serde(flatten)]
    data: EntryData,
    #[serde(default)]
    group: Vec<String>,
    #[serde(default)]
    passkeys: Vec<ImportPasskey>,
}
#[derive(Deserialize)]
struct ImportPasskey {
    credential_id: String,
    relying_party: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    user_handle: String,
    key: Zeroizing<String>,
}

fn entry_id(id: &str) -> Result<EntryId> {
    model::parse_entry_id(id).ok_or_else(|| Error::NotFound(id.into()))
}

fn data_of(db: &Database, id: EntryId) -> Result<EntryData> {
    let e = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    Ok(model::read_entry(&e))
}

fn active(db: &Database) -> impl Iterator<Item = (EntryId, EntryData)> + '_ {
    db.iter_all_entries()
        .filter(|e| !model::entry_in_trash(db, e.id()))
        .map(|e| (e.id(), model::read_entry(&e)))
}

fn summaries(db: &Database, ids: impl IntoIterator<Item = EntryId>) -> Vec<Value> {
    ids.into_iter()
        .filter_map(|id| {
            let mut v = serde_json::to_value(model::summarize(db, id)?).ok()?;
            let passkey = db.entry(id)?.fields.keys().any(|k| k.starts_with(passkey::PREFIX));
            v["has_passkey"] = json!(passkey);
            Some(v)
        })
        .collect()
}

/// The system names a site by address or by bare domain (an app's own one).
fn as_page(service: &str) -> String {
    if service.contains("://") {
        service.into()
    } else {
        format!("https://{service}")
    }
}

/// How an Android app is written in an entry's addresses, as other KeePass apps do.
const ANDROID_APP: &str = "androidapp://";

fn matching(db: &Database, services: &[String]) -> Vec<EntryId> {
    let mut ids = Vec::new();
    // an app is matched by its whole name, never like a site
    for app in services.iter().filter(|s| s.starts_with(ANDROID_APP)) {
        ids.extend(active(db).filter(|(id, d)| !ids.contains(id) && d.urls.iter().any(|u| u.trim() == app)).map(|(id, _)| id).collect::<Vec<_>>());
    }
    for m in services.iter().flat_map(|s| urlmatch::entries_for_page(db, &as_page(s))) {
        if !ids.contains(&m.id) {
            ids.push(m.id);
        }
    }
    ids
}

impl App {
    fn paths(&self) -> Result<Paths> {
        locked(&self.home).clone().ok_or_else(|| Error::Config("open не вызван".into()))
    }

    fn with<R>(&self, f: impl FnOnce(&mut Vault) -> Result<R>) -> Result<R> {
        match locked(&self.vault).as_mut() {
            Some(v) => f(v),
            None => Err(Error::Locked),
        }
    }

    fn change<R>(&self, f: impl FnOnce(&mut Database) -> Result<R>) -> Result<R> {
        self.with(|v| {
            // the other process (app or extension) may have saved meanwhile
            v.reload()?;
            let r = v.modify(f)?;
            v.save()?;
            Ok(r)
        })
    }

    pub fn call(&self, method: &str, a: Value) -> Result<Value> {
        match method {
            "open" => {
                let a: Open = args(a)?;
                let paths = Paths::new(a.home);
                if !paths.is_initialized() && !a.device.is_empty() {
                    let mut s = Settings::load(&paths)?;
                    s.device_name = a.device;
                    s.save(&paths)?;
                }
                *locked(&self.home) = Some(paths);
                self.state()
            }
            "state" => self.state(),

            // ---- GitHub
            "login_start" => {
                let app = github::builtin_app().ok_or_else(|| Error::GitHub("в этой сборке нет приложения GitHub".into()))?;
                let c = github::start_device_flow(app.client_id)?;
                Ok(json!({ "device_code": c.device_code, "user_code": c.user_code, "verification_uri": c.verification_uri,
                    "expires_in": c.expires_in, "interval": c.interval, "install_url": app.install_url() }))
            }
            "login_wait" => {
                let app = github::builtin_app().ok_or_else(|| Error::GitHub("в этой сборке нет приложения GitHub".into()))?;
                let code: github::DeviceCode = args(a)?;
                self.cancel_login.store(false, Ordering::SeqCst);
                let t = github::wait_for_device_token(app.client_id, &code, &|| self.cancel_login.load(Ordering::SeqCst))?;
                TokenStore::save(&t.token)?;
                Ok(Value::Null)
            }
            "login_cancel" => {
                self.cancel_login.store(true, Ordering::SeqCst);
                Ok(Value::Null)
            }
            "logout" => TokenStore::delete().map(|_| Value::Null),
            "repos" => {
                let token = TokenStore::load().ok_or_else(|| Error::GitHub("войдите в GitHub".into()))?;
                let repos = github::list_repos(&token)?;
                Ok(json!(repos.iter().filter(|r| r.private).map(|r| &r.full_name).collect::<Vec<_>>()))
            }
            "connect" => {
                let a: Connect = args(a)?;
                let paths = self.paths()?;
                let mut settings = Settings::load(&paths)?;
                let mut remote = RemoteConfig::parse(&a.repo)?;
                if let Some(b) = a.branch.filter(|b| !b.is_empty()) {
                    remote.branch = b;
                }
                settings.remote = Some(remote);
                let v = Vault::clone_remote(paths, settings, &github::git_auth(), &a.password)?;
                *locked(&self.vault) = Some(v);
                self.state()
            }

            // a vault on this phone only, until a repository is connected
            "create" => {
                let a: Create = args(a)?;
                let paths = self.paths()?;
                let settings = Settings::load(&paths)?;
                let v = Vault::create(paths, settings, &a.password, KdfParams::calibrate(Duration::from_secs(1)))?;
                *locked(&self.vault) = Some(v);
                self.state()
            }

            // ---- open and closed
            "unlock" => {
                let a: Unlock = args(a)?;
                let key = match (&a.password, &a.key) {
                    (Some(p), _) => MasterKey::from_password(p),
                    (_, Some(k)) => {
                        let bytes = Zeroizing::new(hex::decode(k.as_str()).map_err(|_| Error::WrongKeyOrCorrupt)?);
                        MasterKey::from_component(&bytes).ok_or(Error::WrongKeyOrCorrupt)?
                    }
                    _ => return Err(Error::WrongKeyOrCorrupt),
                };
                let v = Vault::open(self.paths()?, key)?;
                *locked(&self.vault) = Some(v);
                self.state()
            }
            // for the Keychain, behind Face ID
            "key" => self.with(|v| Ok(json!(hex::encode(v.key().component_bytes().as_slice())))),
            "lock" => {
                *locked(&self.vault) = None;
                Ok(Value::Null)
            }

            // ---- entries
            "entries" => {
                let q: Query = args(a)?;
                self.with(|v| {
                    let db = v.db();
                    let scope = if q.trash { search::Scope::Trash } else { search::Scope::Active };
                    let ids: Vec<EntryId> = if q.query.trim().is_empty() {
                        model::list_entries(db, q.trash)
                            .iter()
                            .filter(|s| s.in_trash == q.trash)
                            .filter_map(|s| model::parse_entry_id(&s.id))
                            .collect()
                    } else {
                        search::search_in(db, &q.query, 100, scope).into_iter().map(|h| h.id).collect()
                    };
                    Ok(json!(summaries(db, ids)))
                })
            }
            "entry" => {
                let a: Id = args(a)?;
                self.with(|v| {
                    let id = entry_id(&a.id)?;
                    let mut data = data_of(v.db(), id)?;
                    let passkey = Passkey::read(&data).map(|p| json!({ "relying_party": p.relying_party, "username": p.username }));
                    data.fields.retain(|f| !f.name.starts_with(passkey::PREFIX));
                    let summary = summaries(v.db(), [id]).pop();
                    Ok(json!({ "summary": summary, "data": data, "passkey": passkey }))
                })
            }
            "code" => {
                let a: Id = args(a)?;
                self.with(|v| {
                    let id = entry_id(&a.id)?;
                    let e = v.db().entry(id).ok_or_else(|| Error::NotFound(a.id.clone()))?;
                    let c = totp::totp_of(&e)?.code_now();
                    Ok(json!({ "code": c.code, "remaining": c.remaining, "period": c.period }))
                })
            }
            "save" => {
                let a: Save = args(a)?;
                self.change(|db| {
                    let mut data = a.data.clone();
                    if !data.otp.trim().is_empty() {
                        data.otp = totp::uri_for(&data.otp, &data.title)?;
                    }
                    let id = match &a.id {
                        Some(id) => {
                            let id = entry_id(id)?;
                            // the screen does not show the passkey: keep it
                            let old = data_of(db, id)?;
                            data.fields.retain(|f| !f.name.starts_with(passkey::PREFIX));
                            data.fields.extend(old.fields.iter().filter(|f| f.name.starts_with(passkey::PREFIX)).cloned());
                            model::update_entry(db, id, &data)?;
                            id
                        }
                        None => model::add_entry(db, None, &data)?,
                    };
                    Ok(json!(id.uuid().to_string()))
                })
            }
            "delete" => {
                let a: Id = args(a)?;
                self.change(|db| model::delete_entry(db, entry_id(&a.id)?)).map(|_| Value::Null)
            }
            "restore" => {
                let a: Id = args(a)?;
                self.change(|db| model::restore_entry(db, entry_id(&a.id)?)).map(|_| Value::Null)
            }
            "generate" => Ok(json!(generator::generate_password(&Default::default())?.as_str())),

            // ---- AutoFill
            "match" => {
                let a: Site = args(a)?;
                self.with(|v| Ok(json!(summaries(v.db(), matching(v.db(), &a.services)))))
            }
            // the system asks to keep a login just typed on a page or in an app
            "save_login" => {
                let a: SaveLogin = args(a)?;
                self.change(|db| {
                    let same = matching(db, std::slice::from_ref(&a.service))
                        .into_iter()
                        .find(|id| data_of(db, *id).is_ok_and(|d| d.username == a.username));
                    match same {
                        Some(id) => {
                            let mut d = data_of(db, id)?;
                            d.password = a.password.to_string();
                            model::update_entry(db, id, &d)?;
                        }
                        None => {
                            let page = as_page(&a.service);
                            let mut d = EntryData::default();
                            d.title = match a.title.trim() {
                                "" => urlmatch::parse_page(&page).map(|o| o.host).unwrap_or_else(|| a.service.clone()),
                                t => t.into(),
                            };
                            d.username = a.username.clone();
                            d.password = a.password.to_string();
                            d.urls = vec![urlmatch::origin_string(&page).unwrap_or(page)];
                            model::add_entry(db, None, &d)?;
                        }
                    }
                    Ok(json!({ "updated": same.is_some() }))
                })
            }
            // names only: what the system shows above the keyboard
            "identities" => self.with(|v| {
                let mut out = Vec::new();
                for (id, d) in active(v.db()) {
                    let id = id.uuid().to_string();
                    let hosts: Vec<String> = d.urls.iter().filter_map(|u| urlmatch::parse_entry_url(u)).map(|o| o.host).collect();
                    let apps: Vec<&str> = d.urls.iter().filter_map(|u| u.trim().strip_prefix(ANDROID_APP)).collect();
                    let passkey = Passkey::read(&d).map(|p| {
                        json!({ "relying_party": p.relying_party, "username": p.username,
                            "credential_id": encode64(&p.credential_id), "user_handle": encode64(&p.user_handle) })
                    });
                    out.push(json!({ "id": id, "title": d.title, "username": d.username, "hosts": hosts, "apps": apps,
                        "password": !d.password.is_empty(), "otp": !d.otp.is_empty(), "passkey": passkey }));
                }
                Ok(json!(out))
            }),
            "passkeys" => {
                let a: Site = args(a)?;
                self.with(|v| {
                    Ok(json!(active(v.db())
                        .filter_map(|(id, d)| Some((id, Passkey::read(&d)?)))
                        .filter(|(_, p)| a.services.contains(&p.relying_party))
                        .map(|(id, p)| json!({ "id": id.uuid().to_string(), "username": p.username, "credential_id": encode64(&p.credential_id) }))
                        .collect::<Vec<_>>()))
                })
            }
            "passkey_assert" => {
                let a: Assert = args(a)?;
                let (cred, hash) = (decode64(&a.credential_id)?, decode64(&a.client_data_hash)?);
                self.with(|v| {
                    let p = active(v.db())
                        .filter_map(|(_, d)| Passkey::read(&d))
                        .find(|p| p.credential_id == cred && p.relying_party == a.relying_party)
                        .ok_or_else(|| Error::NotFound(a.relying_party.clone()))?;
                    let (auth, sig) = p.assert(&hash);
                    Ok(json!({ "user_handle": encode64(&p.user_handle), "authenticator_data": encode64(&auth), "signature": encode64(&sig) }))
                })
            }
            "passkey_register" => {
                let a: Register = args(a)?;
                let p = Passkey::create(&a.relying_party, &a.username, &decode64(&a.user_handle)?)?;
                self.change(|db| put_passkey(db, &p, &a.relying_party).map(|_| ()))?;
                Ok(json!({ "credential_id": encode64(&p.credential_id), "attestation": encode64(&p.attestation()) }))
            }

            // ---- from another password manager on this phone
            "import" => {
                let items: Vec<ImportItem> = args(a)?;
                self.change(|db| take_import(db, items))
            }

            "sync" => {
                let a: Unlock = args(a)?;
                let key = a.password.as_ref().map(|p| MasterKey::from_password(p));
                let paths = self.paths()?;
                let result = self.sync(&paths, key.as_ref());
                record_sync_result(&paths, &result);
                let outcome = result?;
                let warnings = self.with(|v| Ok(v.take_warnings())).unwrap_or_default();
                Ok(json!({ "outcome": outcome, "warnings": warnings }))
            }
            _ => Err(Error::Invalid(format!("нет метода {method}"))),
        }
    }

    fn state(&self) -> Result<Value> {
        let paths = self.paths()?;
        let settings = Settings::load(&paths)?;
        let vault = locked(&self.vault);
        Ok(json!({
            "initialized": paths.is_initialized(),
            "unlocked": vault.is_some(),
            "signed_in": TokenStore::load().is_some(),
            "repo": settings.remote.as_ref().map(|r| r.github_slug().unwrap_or_else(|| r.url.clone())),
            "status": vault.as_ref().map(|v| v.status().describe(chrono::Utc::now())),
        }))
    }

    /// fetch → merge → push; the network steps run without the vault.
    fn sync(&self, paths: &Paths, new_key: Option<&MasterKey>) -> Result<SyncOutcome> {
        let _one = locked(&self.syncing);
        // AutoFill saves from a process of its own: take its changes in first
        let settings = self.with(|v| {
            v.reload()?;
            v.save()?;
            Ok(v.settings().clone())
        })?;
        if settings.remote.is_none() {
            return Ok(SyncOutcome::NoRemote);
        }
        let auth = github::git_auth();
        let offline = || self.with(|v| Ok(v.status().pending)).map(|pending| SyncOutcome::Offline { pending });
        for _ in 0..5 {
            match Vault::fetch(paths, &settings, &auth) {
                Err(Error::Offline(_)) => return offline(),
                r => r?,
            };
            let step = self.with(|v| v.integrate(new_key))?;
            if !step.needs_push {
                return Ok(step.outcome);
            }
            let commits = self.with(|v| Ok(v.status().pending))?;
            match Vault::push(paths, &settings, &auth) {
                Ok(PushResult::Pushed) => {
                    return Ok(match step.outcome {
                        SyncOutcome::Merged { .. } => step.outcome,
                        _ => SyncOutcome::Pushed { commits },
                    })
                }
                Ok(PushResult::Rejected) => {}
                Err(Error::Offline(_)) => return offline(),
                Err(e) => return Err(e),
            }
        }
        Err(Error::Git("сервер всё время меняется, повторите позже".into()))
    }
}

/// Puts a passkey into the login of the same site and user, or a new entry.
/// False: it is already in the vault.
fn put_passkey(db: &mut Database, p: &Passkey, title: &str) -> Result<bool> {
    let mut home = None;
    for (id, d) in active(db) {
        match Passkey::read(&d) {
            Some(q) if q.credential_id == p.credential_id => return Ok(false),
            Some(_) => {}
            None if home.is_none() && !p.username.is_empty() && d.username == p.username => {
                if urlmatch::entries_for_page(db, &as_page(&p.relying_party)).iter().any(|m| m.id == id) {
                    home = Some((id, d));
                }
            }
            None => {}
        }
    }
    match home {
        Some((id, mut d)) => {
            p.write(&mut d)?;
            model::update_entry(db, id, &d)?;
        }
        None => {
            let mut d = EntryData::default();
            d.title = title.into();
            d.username = p.username.clone();
            d.urls = vec![as_page(&p.relying_party)];
            p.write(&mut d)?;
            model::add_entry(db, None, &d)?;
        }
    }
    Ok(true)
}

fn take_import(db: &mut Database, items: Vec<ImportItem>) -> Result<Value> {
    let mut logins = Vec::new();
    let mut keys = Vec::new();
    let mut unsupported = 0;
    for mut item in items {
        for k in std::mem::take(&mut item.passkeys) {
            let key = decode64(&k.key).map(Zeroizing::new).and_then(|der| {
                let user = if k.username.is_empty() { &item.data.username } else { &k.username };
                Passkey::import(decode64(&k.credential_id)?, &k.relying_party, user, decode64(&k.user_handle)?, &der)
            });
            match key {
                Ok(p) => keys.push((p, item.data.title.clone())),
                Err(_) => unsupported += 1,
            }
        }
        // some managers leave the secret bare: the vault keeps otpauth:// links
        if !item.data.otp.is_empty() {
            item.data.otp = totp::uri_for(&item.data.otp, &item.data.title).unwrap_or_default();
        }
        let d = &item.data;
        if !(d.password.is_empty() && d.otp.is_empty() && d.notes.is_empty() && d.fields.is_empty()) {
            logins.push(import::Item { data: item.data, group: item.group, attachments: Vec::new() });
        }
    }
    let report = import::apply(db, &import::Parsed::from_items(import::Source::Apple, logins), None)?;
    let mut passkeys = 0;
    for (p, title) in &keys {
        let title = if title.is_empty() { &p.relying_party } else { title };
        passkeys += put_passkey(db, p, title)? as usize;
    }
    Ok(json!({ "added": report.added, "duplicates": report.duplicates, "changed": report.changed,
        "passkeys": passkeys, "unsupported_passkeys": unsupported }))
}

/// What the app gets back from a call.
pub fn answer(r: Result<Value>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e.to_string(), "kind": failed_kind(&e) }),
    }
}

static APP: std::sync::OnceLock<App> = std::sync::OnceLock::new();

/// # Safety
/// `method` and `json` are NUL-terminated strings. The result belongs to the
/// caller and goes back through [`sandiq_free`].
#[no_mangle]
pub unsafe extern "C" fn sandiq_call(method: *const c_char, json: *const c_char) -> *mut c_char {
    let text = |p: *const c_char| (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_str().ok()).flatten();
    let result = std::panic::catch_unwind(|| {
        let method = text(method).ok_or_else(|| Error::Invalid("метод".into()))?;
        let args = serde_json::from_str(text(json).unwrap_or("null")).map_err(|e| Error::Invalid(e.to_string()))?;
        APP.get_or_init(App::default).call(method, args)
    })
    .unwrap_or_else(|_| Err(Error::Invalid("внутренняя ошибка".into())));
    CString::new(answer(result).to_string()).unwrap_or_default().into_raw()
}

/// # Safety
/// `p` came from [`sandiq_call`] and is not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn sandiq_free(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}
