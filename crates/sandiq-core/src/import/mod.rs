//! Moving passwords in from other password managers and browsers.
//!
//! [read] recognises the file by its contents (not its name): CSV from browsers
//! and password managers, JSON from Bitwarden, Proton Pass, Enpass and Keeper,
//! 1Password `.1pux`, ZIP archives from Dashlane and Proton Pass, and KeePass
//! `.kdbx` (with its password). The result is a list of entries with the folders
//! they had; [preview] and [apply] compare them with the database, skip what is
//! already there and add the rest.
//!
//! Nothing here logs or returns secrets: errors and notices name counts and
//! formats only.

mod csv;
mod json;

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use keepass::db::Value;
use keepass::Database;
use serde::Serialize;

use crate::error::{Error, Result};
use crate::model::{self, CustomField, EntryData};

/// Largest file [read] accepts (a 1Password export with documents can be big).
pub const MAX_FILE: u64 = 256 * 1024 * 1024;
/// Attachments larger than this stay behind (the same limit as adding one by hand).
const MAX_ATTACHMENT: usize = 10 * 1024 * 1024;
/// All attachments of one import together: the database must stay well under
/// GitHub's 100 MB per file.
const MAX_ATTACHMENTS_TOTAL: usize = 40 * 1024 * 1024;

/// Where a file came from, as far as its contents tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Apple,
    Browser,
    Firefox,
    Bitwarden,
    OnePassword,
    LastPass,
    Dashlane,
    ProtonPass,
    KeePassXc,
    KeePass,
    NordPass,
    RoboForm,
    Enpass,
    Keeper,
    Csv,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Apple => "Пароли Apple / Safari",
            Source::Browser => "Chrome / Edge / Brave / Opera / Яндекс",
            Source::Firefox => "Firefox",
            Source::Bitwarden => "Bitwarden",
            Source::OnePassword => "1Password",
            Source::LastPass => "LastPass",
            Source::Dashlane => "Dashlane",
            Source::ProtonPass => "Proton Pass",
            Source::KeePassXc => "KeePassXC",
            Source::KeePass => "KeePass",
            Source::NordPass => "NordPass",
            Source::RoboForm => "RoboForm",
            Source::Enpass => "Enpass",
            Source::Keeper => "Keeper",
            Source::Csv => "CSV",
        }
    }

    /// Whether the file itself is unencrypted (worth deleting after the import).
    pub fn is_plaintext(self) -> bool {
        self != Source::KeePass
    }
}

/// One entry to add.
pub struct Item {
    pub data: EntryData,
    /// Folder path inside the source (empty: top level).
    pub group: Vec<String>,
    pub attachments: Vec<(String, Vec<u8>)>,
}

/// What [read] understood from a file.
pub struct Parsed {
    pub source: Source,
    pub items: Vec<Item>,
    notes: Notes,
}

impl Parsed {
    /// Entries that did not come from a file: handed over by another app.
    pub fn from_items(source: Source, items: Vec<Item>) -> Parsed {
        Parsed { source, items, notes: Notes::default() }
    }
}

/// Things worth telling the person about, counted while reading.
#[derive(Debug, Default, Clone)]
struct Notes {
    empty: usize,
    trashed: usize,
    passkeys: usize,
    otp_unrecognized: usize,
    attachments_skipped: usize,
}

impl Notes {
    fn messages(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.passkeys > 0 {
            v.push(format!(
                "Ключи входа (passkey) не переносятся: они есть у {} — вход по паролю в этих записях сохранится, ключ создайте заново на сайте.",
                records(self.passkeys)
            ));
        }
        if self.otp_unrecognized > 0 {
            v.push(format!(
                "Код 2FA не распознан у {} (например, Steam или HOTP) — он сохранён отдельным скрытым полем «Код 2FA».",
                records(self.otp_unrecognized)
            ));
        }
        if self.attachments_skipped > 0 {
            v.push(format!(
                "Не перенесено вложений: {} (больше 10 МБ, вместе больше 40 МБ или их нет в файле) — их стоит хранить вне базы.",
                self.attachments_skipped
            ));
        }
        if self.trashed > 0 {
            v.push(format!("Записи из корзины не переносятся (их {}).", self.trashed));
        }
        if self.empty > 0 {
            v.push(format!("Пустых строк пропущено: {}.", self.empty));
        }
        v
    }
}

/// "1 записи", "5 записей" — genitive after «у» / «из».
fn records(n: usize) -> String {
    let word = if n % 10 == 1 && n % 100 != 11 { "записи" } else { "записей" };
    format!("{n} {word}")
}

/// Whether the file is a KeePass database (then [read] needs its password).
pub fn needs_password(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[0..4] == 0x9AA2_D903u32.to_le_bytes() && bytes[4..8] == 0xB54B_FB67u32.to_le_bytes()
}

/// Reads an export. `password` is for KeePass files only.
pub fn read(bytes: &[u8], password: Option<&str>) -> Result<Parsed> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::Invalid("файл больше 256 МБ".into()));
    }
    let mut notes = Notes::default();
    let (source, raws) = if needs_password(bytes) {
        let password = password.ok_or_else(|| Error::Invalid("нужен пароль от этого файла KeePass".into()))?;
        (Source::KeePass, read_kdbx(bytes, password, &mut notes)?)
    } else if bytes.starts_with(b"PK\x03\x04") {
        read_zip(bytes, &mut notes)?
    } else {
        let text = decode_text(bytes)?;
        let trimmed = text.trim_start();
        if trimmed.is_empty() {
            return Err(Error::Invalid("файл пустой".into()));
        }
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            json::read(trimmed, &mut notes)?
        } else if trimmed.starts_with("-----BEGIN PGP") {
            return Err(Error::Invalid("файл зашифрован PGP — выгрузите данные без шифрования".into()));
        } else {
            csv::read(&text, &mut notes)?
        }
    };
    let items = raws.into_iter().filter_map(|r| r.finish(&mut notes)).collect();
    Ok(Parsed { source, items, notes })
}

/// Overwrites an export with zeros and deletes it. On SSDs and copy-on-write
/// file systems old blocks may survive the overwrite: it is a best effort,
/// the deletion is what counts. A symlink is removed, not followed.
pub fn remove_file(path: &std::path::Path) -> Result<()> {
    use std::io::Write;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.is_file() {
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
                let zeros = vec![0u8; 64 * 1024];
                let mut left = meta.len();
                while left > 0 {
                    let n = left.min(zeros.len() as u64) as usize;
                    if f.write_all(&zeros[..n]).is_err() {
                        break;
                    }
                    left -= n as u64;
                }
                let _ = f.sync_all();
            }
        }
    }
    std::fs::remove_file(path)?;
    Ok(())
}

fn decode_text(bytes: &[u8]) -> Result<String> {
    let utf16 = |be: bool| -> Result<String> {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16(&units).map_err(|_| Error::Invalid("файл в UTF-16 повреждён".into()))
    };
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest)
            .map(str::to_string)
            .map_err(|_| not_utf8());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return utf16(false);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return utf16(true);
    }
    std::str::from_utf8(bytes).map(str::to_string).map_err(|_| not_utf8())
}

fn not_utf8() -> Error {
    Error::Invalid(
        "это не текстовый файл в UTF-8. Если вы открывали CSV в Excel, выгрузите его из программы заново, не сохраняя в Excel"
            .into(),
    )
}

// ------------------------------------------------------------------ zip

fn read_zip(bytes: &[u8], notes: &mut Notes) -> Result<(Source, Vec<Raw>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::Invalid("архив ZIP повреждён".into()))?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
    let mut budget = MAX_FILE as usize;

    if names.iter().any(|n| n == "export.data") {
        let data = zip_file(&mut zip, "export.data", &mut budget)?;
        let data = decode_text(&data)?;
        let value: serde_json::Value =
            serde_json::from_str(&data).map_err(|_| Error::Invalid("export.data в файле 1PUX повреждён".into()))?;
        let mut files = |doc: &str| -> Option<Vec<u8>> {
            let prefix = format!("files/{doc}");
            let name = names.iter().find(|n| n.starts_with(&prefix))?.clone();
            zip_file(&mut zip, &name, &mut budget).ok()
        };
        return Ok((Source::OnePassword, json::onepux(&value, &mut files, notes)));
    }
    if let Some(name) = names.iter().find(|n| n.ends_with("data.json")).cloned() {
        let data = zip_file(&mut zip, &name, &mut budget)?;
        return json::read(decode_text(&data)?.trim_start(), notes);
    }
    if names.iter().any(|n| n.ends_with(".pgp")) {
        return Err(Error::Invalid("архив зашифрован PGP — выгрузите данные без шифрования".into()));
    }
    let csvs: Vec<String> = names.iter().filter(|n| n.to_ascii_lowercase().ends_with(".csv")).cloned().collect();
    if csvs.is_empty() {
        return Err(Error::Invalid("в архиве нет файлов, которые Sandiq умеет импортировать".into()));
    }
    // Dashlane: credentials.csv, securenotes.csv, payments.csv, ids.csv, …
    let mut source = None;
    let mut all = Vec::new();
    for name in csvs {
        let data = zip_file(&mut zip, &name, &mut budget)?;
        let text = decode_text(&data)?;
        if text.trim().is_empty() {
            continue;
        }
        let (s, raws) = csv::read(&text, notes)?;
        if source.is_none() || s == Source::Dashlane {
            source = Some(s);
        }
        all.extend(raws);
    }
    Ok((source.unwrap_or(Source::Csv), all))
}

fn zip_file(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str, budget: &mut usize) -> Result<Vec<u8>> {
    let file = zip.by_name(name).map_err(|_| Error::Invalid("архив ZIP повреждён".into()))?;
    let mut buf = Vec::new();
    file.take(*budget as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| Error::Invalid("архив ZIP повреждён".into()))?;
    if buf.len() > *budget {
        return Err(Error::Invalid("в архиве больше 256 МБ данных".into()));
    }
    *budget -= buf.len();
    Ok(buf)
}

// ------------------------------------------------------------------ kdbx

fn read_kdbx(bytes: &[u8], password: &str, notes: &mut Notes) -> Result<Vec<Raw>> {
    let key = crate::key::MasterKey::from_password(password);
    let src = crate::store::decrypt_import(bytes, &key)?;
    let mut out = Vec::new();
    for e in src.iter_all_entries() {
        let parent = e.parent().id();
        if model::is_in_trash(&src, parent) {
            notes.trashed += 1;
            continue;
        }
        let d = model::read_entry(&e);
        let mut r = Raw {
            title: d.title.clone(),
            username: d.username.clone(),
            password: d.password.clone(),
            urls: d.urls.clone(),
            notes: d.notes.clone(),
            tags: d.tags.clone(),
            group: model::group_path(&src, parent),
            ..Raw::default()
        };
        if !d.otp.is_empty() {
            r.otp.push(d.otp.clone());
        }
        for f in &d.fields {
            r.field(&f.name, &f.value, f.protected);
        }
        for (name, att) in e.attachment_ids() {
            let data = src.attachment_data(att).map(|v| v.get().clone()).unwrap_or_default();
            r.attachments.push((name.to_string(), data));
        }
        out.push(r);
    }
    Ok(out)
}

// ------------------------------------------------------------------ raw entries

/// An entry as a source describes it, before cleaning up.
#[derive(Default, Debug, Clone)]
struct Raw {
    title: String,
    username: String,
    email: String,
    password: String,
    urls: Vec<String>,
    notes: String,
    otp: Vec<String>,
    tags: Vec<String>,
    fields: Vec<(String, String, bool)>,
    group: Vec<String>,
    attachments: Vec<(String, Vec<u8>)>,
    passkey: bool,
}

impl Raw {
    fn field(&mut self, name: &str, value: &str, protected: bool) {
        if !value.trim().is_empty() {
            self.fields.push((name.trim().to_string(), value.to_string(), protected));
        }
    }

    /// Cleans the entry up; None for an empty one.
    fn finish(mut self, notes: &mut Notes) -> Option<Item> {
        if self.passkey {
            notes.passkeys += 1;
        }
        let clean = |s: &str| clean_text(s.trim());
        let mut data = EntryData::default();
        data.username = clean(&self.username);
        data.password = clean_text(&self.password);
        data.notes = clean_text(self.notes.trim_end());
        let email = clean(&self.email);
        if data.username.is_empty() {
            data.username = email;
        } else if !email.is_empty() && !email.eq_ignore_ascii_case(&data.username) {
            self.fields.insert(0, ("E-mail".into(), email, false));
        }

        for u in &self.urls {
            if let Some(u) = clean_url(u) {
                if !data.urls.contains(&u) {
                    data.urls.push(u);
                }
            }
        }

        let mut fields: Vec<CustomField> = Vec::new();
        let mut taken: HashSet<String> = HashSet::new();
        let mut add_field = |name: &str, value: String, protected: bool| {
            let base = clean(name);
            let base = if base.is_empty() { "Поле".to_string() } else { base };
            let mut name = base.clone();
            let mut n = 2;
            while is_reserved(&name) || taken.contains(&name) {
                name = format!("{base} ({n})");
                n += 1;
            }
            taken.insert(name.clone());
            fields.push(CustomField { name, value, protected });
        };

        for (name, value, protected) in &self.fields {
            let value = clean_text(value.trim_end());
            if value.trim().is_empty() {
                continue;
            }
            add_field(name, value, *protected);
        }
        for raw in &self.otp {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            match crate::totp::uri_for(raw, &self.title) {
                Ok(uri) if data.otp.is_empty() => data.otp = uri,
                Ok(uri) if uri == data.otp => {}
                Ok(uri) => add_field("Код 2FA", uri, true),
                Err(_) => {
                    notes.otp_unrecognized += 1;
                    add_field("Код 2FA", clean_text(raw), true);
                }
            }
        }
        data.fields = fields;

        for t in &self.tags {
            let t = clean(t);
            if !t.is_empty() && !data.tags.contains(&t) {
                data.tags.push(t);
            }
        }

        let mut attachments = Vec::new();
        for (name, bytes) in std::mem::take(&mut self.attachments) {
            let name = clean(&name);
            let name = if name.is_empty() { "file".to_string() } else { name };
            if !attachments.iter().any(|(n, _): &(String, Vec<u8>)| *n == name) {
                attachments.push((name, bytes));
            }
        }

        let has_content = !data.username.is_empty()
            || !data.password.is_empty()
            || !data.urls.is_empty()
            || !data.notes.trim().is_empty()
            || !data.otp.is_empty()
            || !data.fields.is_empty()
            || !attachments.is_empty();
        if !has_content {
            notes.empty += 1;
            return None;
        }

        data.title = clean(&self.title);
        if data.title.is_empty() {
            data.title = data
                .urls
                .first()
                .and_then(|u| title_from_url(u))
                .or_else(|| (!data.username.is_empty()).then(|| data.username.clone()))
                .unwrap_or_else(|| "Без названия".into());
        }

        let group = self
            .group
            .iter()
            .map(|g| clean(g))
            .filter(|g| !g.is_empty())
            .collect();
        Some(Item { data, group, attachments })
    }
}

/// Field names Sandiq keeps for itself (renamed on import, not overwritten).
fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "Title" | "UserName" | "Password" | "URL" | "Notes" | "otp" | "TOTP Seed" | "TOTP Settings"
    ) || name.starts_with(model::URL_EXTRA_PREFIX)
}

/// Drops characters XML 1.0 (and so the KDBX file) cannot hold.
fn clean_text(s: &str) -> String {
    s.chars()
        .filter(|&c| matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}'))
        .collect()
}

/// Trims an address; adds `https://` to a bare `example.com/login`; drops
/// placeholders (`http://sn` is a LastPass secure note).
fn clean_url(u: &str) -> Option<String> {
    let u = clean_text(u.trim());
    if u.is_empty() || u.eq_ignore_ascii_case("http://sn") || u.eq_ignore_ascii_case("http://") || u.eq_ignore_ascii_case("https://") {
        return None;
    }
    if u.contains("://") || u.contains(char::is_whitespace) || !u.contains('.') {
        return Some(u);
    }
    Some(format!("https://{u}"))
}

/// "github.com" for "https://www.github.com/login"; the app package for an
/// Android address ("android://…@com.example.app/").
fn title_from_url(u: &str) -> Option<String> {
    if let Some(rest) = u.strip_prefix("android://") {
        let pkg = rest.rsplit('@').next()?.trim_end_matches('/');
        return (!pkg.is_empty()).then(|| pkg.to_string());
    }
    let host = url::Url::parse(u).ok()?.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    (!host.is_empty()).then_some(host)
}

/// Whether a field with this name should be hidden (shown as dots).
fn looks_secret(name: &str) -> bool {
    let n = name.to_lowercase();
    if ["postal", "zip", "почтов", "индекс"].iter().any(|s| n.contains(s)) {
        return false;
    }
    [
        "pass", "парол", "pin", "пин", "cvv", "cvc", "code", "код", "secret", "секрет", "token", "токен", "key", "ключ",
        "number", "номер", "ssn", "seed", "mnemonic", "recovery", "восстановл",
    ]
    .iter()
    .any(|s| n.contains(s))
}

// ------------------------------------------------------------------ comparing with the database

/// Counts for the person before and after an import.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub source: Source,
    pub source_name: String,
    /// Entries in the file (empty rows not counted).
    pub total: usize,
    /// Added (preview: would be added).
    pub added: usize,
    /// Already in the database (or twice in the file): skipped.
    pub duplicates: usize,
    /// Same site and login as an entry in the database, but another password:
    /// both are kept.
    pub changed: usize,
    pub attachments: usize,
    /// Top-level folders the entries go into.
    pub folders: Vec<String>,
    pub notices: Vec<String>,
    /// Whether the file is unencrypted and worth deleting.
    pub plaintext: bool,
}

/// What an import would do, without changing anything.
pub fn preview(db: &Database, parsed: &Parsed, into: Option<&str>) -> Report {
    let (report, _) = plan(db, parsed, into);
    report
}

/// Adds the new entries of `parsed` (under `into`, if given, keeping the
/// source's folders below it). Call [crate::vault::Vault::save] afterwards.
pub fn apply(db: &mut Database, parsed: &Parsed, into: Option<&str>) -> Result<Report> {
    let (mut report, decisions) = plan(db, parsed, into);
    let mut budget = MAX_ATTACHMENTS_TOTAL;
    let mut skipped = 0;
    report.attachments = 0;
    for (item, new) in parsed.items.iter().zip(decisions) {
        if !new {
            continue;
        }
        let path = target_path(into, &item.group);
        let group = (!path.is_empty()).then(|| model::ensure_group_path(db, &path));
        let id = model::add_entry(db, group, &item.data)?;
        for (name, bytes) in &item.attachments {
            if bytes.len() > MAX_ATTACHMENT || bytes.len() > budget {
                skipped += 1;
                continue;
            }
            budget -= bytes.len();
            let mut e = db.entry_mut(id).expect("entry just added");
            e.add_attachment(name, Value::protected(bytes.clone()));
            report.attachments += 1;
        }
    }
    if skipped > 0 {
        let mut notes = parsed.notes.clone();
        notes.attachments_skipped += skipped;
        report.notices = notes.messages();
    }
    Ok(report)
}

fn target_path(into: Option<&str>, group: &[String]) -> String {
    let mut parts: Vec<String> = into
        .unwrap_or("")
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    parts.extend(group.iter().cloned());
    parts.join("/")
}

/// Decides for every item whether it is new; fills the counts.
fn plan(db: &Database, parsed: &Parsed, into: Option<&str>) -> (Report, Vec<bool>) {
    let mut seen = Seen::default();
    for e in db.iter_all_entries() {
        if !model::is_in_trash(db, e.parent().id()) {
            seen.insert(&model::read_entry(&e));
        }
    }
    let mut decisions = Vec::with_capacity(parsed.items.len());
    let mut duplicates = 0;
    let mut changed = 0;
    let mut attachments = 0;
    let mut folders: Vec<String> = Vec::new();
    for item in &parsed.items {
        if seen.contains(&item.data) {
            duplicates += 1;
            decisions.push(false);
            continue;
        }
        if seen.other_password(&item.data) {
            changed += 1;
        }
        seen.insert(&item.data);
        attachments += item.attachments.len();
        let path = target_path(into, &item.group);
        if let Some(top) = path.split('/').next().filter(|t| !t.is_empty()) {
            if !folders.iter().any(|f| f == top) {
                folders.push(top.to_string());
            }
        }
        decisions.push(true);
    }
    let added = decisions.iter().filter(|d| **d).count();
    let mut notes = parsed.notes.clone();
    // attachments over the limits are known only when adding; count the obvious ones now
    let mut budget = MAX_ATTACHMENTS_TOTAL;
    for (item, new) in parsed.items.iter().zip(&decisions) {
        if *new {
            for (_, b) in &item.attachments {
                if b.len() > MAX_ATTACHMENT || b.len() > budget {
                    notes.attachments_skipped += 1;
                    attachments -= 1;
                } else {
                    budget -= b.len();
                }
            }
        }
    }
    let report = Report {
        source: parsed.source,
        source_name: parsed.source.name().to_string(),
        total: parsed.items.len(),
        added,
        duplicates,
        changed,
        attachments,
        folders,
        notices: notes.messages(),
        plaintext: parsed.source.is_plaintext(),
    };
    (report, decisions)
}

/// Entries already present, keyed by login and site.
#[derive(Default)]
struct Seen {
    /// (login, site or title) → (password, notes) of the entries with them
    by_key: HashMap<(String, String), Vec<(String, String)>>,
}

impl Seen {
    fn keys(d: &EntryData) -> Vec<(String, String)> {
        let user = d.username.trim().to_lowercase();
        let mut sites: Vec<String> = d
            .urls
            .iter()
            .map(|u| match crate::urlmatch::parse_entry_url(u) {
                Some(o) => o.site.unwrap_or(o.host),
                None => u.trim().to_lowercase(),
            })
            .collect();
        sites.sort();
        sites.dedup();
        if sites.is_empty() {
            sites.push(format!("title:{}", d.title.trim().to_lowercase()));
        }
        sites.into_iter().map(|s| (user.clone(), s)).collect()
    }

    fn insert(&mut self, d: &EntryData) {
        for k in Self::keys(d) {
            self.by_key
                .entry(k)
                .or_default()
                .push((d.password.clone(), d.notes.trim().to_string()));
        }
    }

    /// Same login, site and password (for entries without either: same title
    /// and notes).
    fn contains(&self, d: &EntryData) -> bool {
        let bare = d.username.trim().is_empty() && d.password.is_empty();
        Self::keys(d).iter().any(|k| {
            self.by_key.get(k).is_some_and(|v| {
                v.iter()
                    .any(|(p, n)| *p == d.password && (!bare || *n == d.notes.trim()))
            })
        })
    }

    /// Same login and site as a known entry, another password.
    fn other_password(&self, d: &EntryData) -> bool {
        !d.password.is_empty()
            && Self::keys(d)
                .iter()
                .any(|k| self.by_key.get(k).is_some_and(|v| v.iter().any(|(p, _)| !p.is_empty() && *p != d.password)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(title: &str, user: &str, pass: &str, url: &str) -> Raw {
        Raw {
            title: title.into(),
            username: user.into(),
            password: pass.into(),
            urls: if url.is_empty() { vec![] } else { vec![url.into()] },
            ..Raw::default()
        }
    }

    fn parsed(raws: Vec<Raw>) -> Parsed {
        let mut notes = Notes::default();
        let items = raws.into_iter().filter_map(|r| r.finish(&mut notes)).collect();
        Parsed { source: Source::Csv, items, notes }
    }

    #[test]
    fn finish_cleans_up() {
        let mut notes = Notes::default();
        let mut r = raw("", "  octo ", "p\u{0}w", "github.com/login");
        r.email = "octo@example.com".into();
        r.otp = vec!["JBSW Y3DP EHPK 3PXP".into(), "steam://ABC".into()];
        r.fields = vec![
            ("Password".into(), "x".into(), true),
            ("PIN".into(), "1".into(), true),
            ("PIN".into(), "2".into(), true),
            ("empty".into(), "  ".into(), false),
        ];
        let item = r.finish(&mut notes).unwrap();
        let d = &item.data;
        assert_eq!(d.title, "github.com");
        assert_eq!(d.username, "octo");
        assert_eq!(d.password, "pw");
        assert_eq!(d.urls, vec!["https://github.com/login"]);
        assert!(d.otp.starts_with("otpauth://totp/"));
        assert!(d.otp.contains("secret=JBSWY3DPEHPK3PXP"));
        let names: Vec<&str> = d.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["E-mail", "Password (2)", "PIN", "PIN (2)", "Код 2FA"]);
        assert_eq!(notes.otp_unrecognized, 1);

        assert!(raw("Только название", "", "", "").finish(&mut notes).is_none());
        assert_eq!(notes.empty, 1);
        let android = raw("", "", "pw", "android://hash@com.example.app/").finish(&mut notes).unwrap();
        assert_eq!(android.data.title, "com.example.app");
    }

    #[test]
    fn duplicates_are_skipped_and_changed_passwords_kept() {
        let mut db = Database::new();
        let mut existing = EntryData::default();
        existing.title = "GitHub".into();
        existing.username = "Octo".into();
        existing.password = "old".into();
        existing.urls = vec!["https://github.com".into()];
        model::add_entry(&mut db, None, &existing).unwrap();

        let p = parsed(vec![
            raw("github", "octo", "old", "https://www.github.com/login"), // same site, login, password
            raw("GitHub", "octo", "new", "github.com"),                   // another password
            raw("Mail", "me", "pw", "https://mail.example.org"),
            raw("Mail", "me", "pw", "https://mail.example.org"), // twice in the file
            Raw {
                title: "Заметка".into(),
                notes: "текст".into(),
                ..Raw::default()
            },
        ]);
        let r = preview(&db, &p, None);
        assert_eq!((r.total, r.added, r.duplicates, r.changed), (5, 3, 2, 1));
        assert_eq!(db.iter_all_entries().count(), 1, "preview changes nothing");

        let r = apply(&mut db, &p, Some("Импорт")).unwrap();
        assert_eq!(r.added, 3);
        assert_eq!(r.folders, vec!["Импорт"]);
        let all = model::list_entries(&db, false);
        assert_eq!(all.len(), 4);
        assert!(all.iter().filter(|e| e.title != "GitHub" || e.group.is_empty()).count() >= 1);

        // importing the same file again adds nothing
        let again = apply(&mut db, &p, None).unwrap();
        assert_eq!((again.added, again.duplicates), (0, 5));
    }

    #[test]
    fn folders_and_attachments() {
        let mut db = Database::new();
        let mut r = raw("Server", "root", "pw", "");
        r.group = vec!["Work".into(), "Servers".into()];
        r.attachments = vec![("id_ed25519".into(), b"key".to_vec()), ("big".into(), vec![0; MAX_ATTACHMENT + 1])];
        let p = parsed(vec![r]);
        let report = apply(&mut db, &p, None).unwrap();
        assert_eq!(report.attachments, 1);
        assert!(report.notices.iter().any(|n| n.contains("вложений: 1")));
        let e = &model::list_entries(&db, false)[0];
        assert_eq!(e.group, vec!["Work", "Servers"]);
        assert_eq!(e.attachments.len(), 1);
        let id = model::parse_entry_id(&e.id).unwrap();
        assert!(model::history_of(&db, id).unwrap().is_empty(), "imported entries start without history");
    }

    #[test]
    fn kdbx_round_trip() {
        let mut src = Database::with_config(store_config());
        let g = model::ensure_group_path(&mut src, "Банк");
        let mut bank = EntryData::default();
        bank.title = "Bank".into();
        bank.username = "me".into();
        bank.password = "secret".into();
        bank.otp = "otpauth://totp/Bank?secret=JBSWY3DPEHPK3PXP".into();
        let id = model::add_entry(&mut src, Some(g), &bank).unwrap();
        model::add_attachment(&mut src, id, "scan.pdf", b"%PDF".to_vec()).unwrap();
        let key = crate::key::MasterKey::from_password("source password");
        let bytes = crate::store::encrypt(&mut src, &key).unwrap();

        assert!(needs_password(&bytes));
        assert!(read(&bytes, None).is_err());
        assert!(matches!(read(&bytes, Some("wrong")), Err(Error::WrongKeyOrCorrupt)));
        let p = read(&bytes, Some("source password")).unwrap();
        assert_eq!(p.source, Source::KeePass);
        assert_eq!(p.items.len(), 1);
        let item = &p.items[0];
        assert_eq!(item.group, vec!["Банк"]);
        assert_eq!(item.data.password, "secret");
        assert!(item.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert_eq!(item.attachments, vec![("scan.pdf".to_string(), b"%PDF".to_vec())]);
    }

    fn store_config() -> keepass::config::DatabaseConfig {
        crate::store::new_database_config(crate::store::KdfParams::insecure_for_tests())
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_archives() {
        let data = br#"{"accounts":[{"attrs":{},"vaults":[{"attrs":{"name":"Personal"},"items":[
            {"uuid":"1","state":"active","overview":{"title":"Passport"},
             "details":{"documentAttributes":{"fileName":"passport.pdf","documentId":"d1","decryptedSize":4}}}]}]}]}"#;
        let pux = zip_of(&[
            ("export.attributes", b"{}"),
            ("export.data", data),
            ("files/d1__passport.pdf", b"%PDF"),
        ]);
        let p = read(&pux, None).unwrap();
        assert_eq!(p.source, Source::OnePassword);
        assert_eq!(p.items[0].attachments, vec![("passport.pdf".to_string(), b"%PDF".to_vec())]);

        let dash = zip_of(&[
            ("credentials.csv", b"username,username2,username3,title,password,note,url,category,otpUrl\nme,,,Example,pw,,example.com,,\n"),
            ("securenotes.csv", b"title,note\nWi-Fi,SSID home\n"),
            ("payments.csv", b""),
        ]);
        let p = read(&dash, None).unwrap();
        assert_eq!(p.source, Source::Dashlane);
        assert_eq!(p.items.len(), 2);

        assert!(read(&zip_of(&[("readme.txt", b"hi")]), None).is_err());
        assert!(read(&zip_of(&[("Proton Pass/data.pgp", b"x")]), None).is_err());
        assert!(read(b"PK\x03\x04 broken", None).is_err());
    }

    #[test]
    fn text_encodings() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFa,b").unwrap(), "a,b");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0, b',', 0, b'b', 0]).unwrap(), "a,b");
        assert!(decode_text(b"caf\xE9").is_err());
        assert!(read(b"   ", None).is_err());
    }
}
