//! Entries as Sandiq sees them, on top of the KeePass data model.
//!
//! Field names follow KeePass / KeePassXC so that files stay interchangeable:
//! `Title`, `UserName`, `Password`, `URL`, `Notes`, extra site addresses in
//! `KP2A_URL_1`, `KP2A_URL_2`, … (understood by KeePassXC, KeePassDX and
//! KeePass2Android), and the 2FA secret as an `otpauth://` URI in `otp`.

use std::collections::HashSet;

use chrono::{Duration as ChronoDuration, NaiveDateTime};
use keepass::{
    db::{fields, Entry, EntryId, GroupId, Times, Value},
    Database,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{Error, Result};

pub const FIELD_OTP: &str = "otp";
pub const URL_EXTRA_PREFIX: &str = "KP2A_URL";
pub const TRASH_NAME: &str = "Корзина";
pub const DEFAULT_HISTORY_MAX_ITEMS: isize = 10;
pub const DEFAULT_HISTORY_MAX_SIZE: isize = 6 * 1024 * 1024;

const STANDARD_FIELDS: [&str; 5] = [fields::TITLE, fields::USERNAME, fields::PASSWORD, fields::URL, fields::NOTES];

/// A custom field of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CustomField {
    pub name: String,
    pub value: String,
    /// Hidden field (shown as dots, stored protected).
    pub protected: bool,
}

/// The editable contents of an entry. Zeroized on drop.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct EntryData {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub fields: Vec<CustomField>,
    /// `otpauth://totp/...` URI, or empty.
    #[serde(default)]
    pub otp: String,
}

/// What lists and search results show. Contains no secrets.
#[derive(Debug, Clone, Serialize)]
pub struct EntrySummary {
    pub id: String,
    pub title: String,
    pub username: String,
    pub urls: Vec<String>,
    pub tags: Vec<String>,
    pub group: Vec<String>,
    pub has_password: bool,
    pub has_otp: bool,
    pub attachments: Vec<AttachmentInfo>,
    pub in_trash: bool,
    /// When it was moved to the recycle bin (None outside the bin).
    pub trashed_at: Option<NaiveDateTime>,
    pub modified: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttachmentInfo {
    pub name: String,
    pub size: usize,
}

/// One older version of an entry.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryItem {
    pub index: usize,
    pub modified: Option<NaiveDateTime>,
    pub title: String,
    pub username: String,
    /// The password differs from the current one.
    pub password_differs: bool,
}

pub fn parse_entry_id(s: &str) -> Option<EntryId> {
    Uuid::parse_str(s.trim()).ok().map(EntryId::from_uuid)
}

/// All site addresses of an entry: `URL` first, then `KP2A_URL*` in order.
pub fn entry_urls(entry: &Entry) -> Vec<String> {
    let mut urls = Vec::new();
    if let Some(u) = entry.get(fields::URL) {
        if !u.trim().is_empty() {
            urls.push(u.trim().to_string());
        }
    }
    let mut extra: Vec<(u32, String)> = entry
        .fields
        .iter()
        .filter_map(|(k, v)| extra_url_index(k).map(|i| (i, v.get().trim().to_string())))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    extra.sort();
    urls.extend(extra.into_iter().map(|(_, v)| v));
    urls
}

fn extra_url_index(key: &str) -> Option<u32> {
    let rest = key.strip_prefix(URL_EXTRA_PREFIX)?;
    if rest.is_empty() {
        return Some(0);
    }
    rest.strip_prefix('_')?.parse().ok()
}

pub fn is_reserved_field(key: &str) -> bool {
    STANDARD_FIELDS.contains(&key) || key == FIELD_OTP || extra_url_index(key).is_some()
}

pub fn read_entry(entry: &Entry) -> EntryData {
    let get = |k: &str| entry.get(k).unwrap_or_default().to_string();
    let mut custom: Vec<CustomField> = entry
        .fields
        .iter()
        .filter(|(k, _)| !is_reserved_field(k))
        .map(|(k, v)| CustomField {
            name: k.clone(),
            value: v.get().clone(),
            protected: v.is_protected(),
        })
        .collect();
    custom.sort_by(|a, b| a.name.cmp(&b.name));
    EntryData {
        title: get(fields::TITLE),
        username: get(fields::USERNAME),
        password: get(fields::PASSWORD),
        urls: entry_urls(entry),
        notes: get(fields::NOTES),
        tags: entry.tags.clone(),
        fields: custom,
        otp: crate::totp::otp_uri_of(entry).unwrap_or_default(),
    }
}

fn validate(data: &EntryData) -> Result<()> {
    let mut names = HashSet::new();
    for f in &data.fields {
        let name = f.name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("у поля нет названия".into()));
        }
        if is_reserved_field(name) {
            return Err(Error::Invalid(format!("название поля «{name}» занято")));
        }
        if !names.insert(name.to_string()) {
            return Err(Error::Invalid(format!("поле «{name}» указано дважды")));
        }
    }
    if !data.otp.trim().is_empty() {
        crate::totp::Totp::parse(data.otp.trim())?;
    }
    Ok(())
}

/// Writes `data` into the fields of `entry` (no history, no times).
fn apply(entry: &mut Entry, data: &EntryData) {
    entry.set_unprotected(fields::TITLE, data.title.trim());
    entry.set_unprotected(fields::USERNAME, data.username.as_str());
    entry.set_protected(fields::PASSWORD, data.password.as_str());
    entry.set_unprotected(fields::NOTES, data.notes.as_str());

    let urls: Vec<&str> = data.urls.iter().map(|u| u.trim()).filter(|u| !u.is_empty()).collect();
    entry.fields.retain(|k, _| extra_url_index(k).is_none());
    entry.set_unprotected(fields::URL, urls.first().copied().unwrap_or(""));
    for (i, url) in urls.iter().enumerate().skip(1) {
        entry.set_unprotected(format!("{URL_EXTRA_PREFIX}_{i}"), *url);
    }

    entry.fields.remove("TOTP Seed");
    entry.fields.remove("TOTP Settings");
    if data.otp.trim().is_empty() {
        entry.fields.remove(FIELD_OTP);
    } else {
        entry.set_protected(FIELD_OTP, data.otp.trim());
    }

    entry.fields.retain(|k, _| is_reserved_field(k));
    for f in &data.fields {
        let value = if f.protected {
            Value::protected(f.value.clone())
        } else {
            Value::unprotected(f.value.clone())
        };
        entry.set(f.name.trim(), value);
    }

    let mut tags: Vec<String> = Vec::new();
    for t in &data.tags {
        let t = t.trim();
        if !t.is_empty() && !tags.iter().any(|x| x == t) {
            tags.push(t.to_string());
        }
    }
    entry.tags = tags;
}

/// Adds a new entry to `group` (root if None).
pub fn add_entry(db: &mut Database, group: Option<GroupId>, data: &EntryData) -> Result<EntryId> {
    validate(data)?;
    let group = group.unwrap_or_else(|| db.root_id());
    let mut g = db
        .group_mut(group)
        .ok_or_else(|| Error::NotFound("группа".into()))?;
    let mut e = g.add_entry();
    apply(&mut e, data);
    let now = Times::now();
    e.times.creation = Some(now);
    e.times.last_modification = Some(now);
    e.times.last_access = Some(now);
    e.times.location_changed = Some(now);
    Ok(e.id())
}

/// Puts the current version of the entry into its history (KeePass behaviour
/// before any change) and trims the history to the database limits.
pub fn snapshot_to_history(db: &mut Database, id: EntryId) -> Result<()> {
    let max_items = db.meta.history_max_items.unwrap_or(DEFAULT_HISTORY_MAX_ITEMS);
    let max_size = db.meta.history_max_size.unwrap_or(DEFAULT_HISTORY_MAX_SIZE);
    let mut e = db.entry_mut(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let mut snapshot: Entry = e.clone();
    snapshot.history = None;
    let history = e.history.get_or_insert_with(Default::default);
    history.add_entry(snapshot);
    let mut copy = e.clone();
    trim_history(db, &mut copy, max_items, max_size);
    db.put_entry(copy, db.entry_parent_id(id).expect("entry exists"))
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}

/// Trims history to `max_items` (negative = unlimited) and roughly `max_size` bytes,
/// dropping the oldest versions first.
pub fn trim_history(db: &Database, entry: &mut Entry, max_items: isize, max_size: isize) {
    let Some(versions) = entry.history_versions_mut() else {
        return;
    };
    // newest first
    versions.sort_by_key(|v| std::cmp::Reverse(v.times.last_modification));
    if max_items >= 0 {
        versions.truncate(max_items as usize);
    }
    if max_size >= 0 {
        let mut total = 0usize;
        let mut keep = 0usize;
        for v in versions.iter() {
            total += approx_size(db, v);
            if total > max_size as usize && keep > 0 {
                break;
            }
            keep += 1;
        }
        versions.truncate(keep);
    }
}

fn approx_size(db: &Database, e: &Entry) -> usize {
    let fields: usize = e.fields.iter().map(|(k, v)| k.len() + v.get().len()).sum();
    let attachments: usize = e
        .attachment_ids()
        .map(|(_, id)| db.attachment_data(id).map(|d| d.get().len()).unwrap_or(0))
        .sum();
    fields + attachments
}

/// Replaces the contents of an entry, keeping the previous version in history.
/// Does nothing (and returns false) if nothing changed.
pub fn update_entry(db: &mut Database, id: EntryId, data: &EntryData) -> Result<bool> {
    validate(data)?;
    let current = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let mut probe: Entry = current.clone();
    apply(&mut probe, data);
    if probe.fields == current.fields && probe.tags == current.tags {
        return Ok(false);
    }
    snapshot_to_history(db, id)?;
    let mut e = db.entry_mut(id).expect("entry exists");
    apply(&mut e, data);
    e.times.last_modification = Some(Times::now());
    Ok(true)
}

pub fn add_attachment(db: &mut Database, id: EntryId, name: &str, bytes: Vec<u8>) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("пустое имя вложения".into()));
    }
    snapshot_to_history(db, id)?;
    let mut e = db.entry_mut(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    e.detach(name);
    e.add_attachment(name, Value::protected(bytes));
    e.times.last_modification = Some(Times::now());
    Ok(())
}

pub fn remove_attachment(db: &mut Database, id: EntryId, name: &str) -> Result<()> {
    let has = db
        .entry(id)
        .ok_or_else(|| Error::NotFound(id.to_string()))?
        .attachment_ids()
        .any(|(n, _)| n == name);
    if !has {
        return Err(Error::NotFound(format!("вложение «{name}»")));
    }
    snapshot_to_history(db, id)?;
    let mut e = db.entry_mut(id).expect("entry exists");
    e.detach(name);
    e.times.last_modification = Some(Times::now());
    Ok(())
}

pub fn attachment_bytes(db: &Database, id: EntryId, name: &str) -> Result<Vec<u8>> {
    let e = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let (_, att) = e
        .attachment_ids()
        .find(|(n, _)| *n == name)
        .ok_or_else(|| Error::NotFound(format!("вложение «{name}»")))?;
    Ok(db
        .attachment_data(att)
        .map(|d| d.get().clone())
        .unwrap_or_default())
}

pub fn attachments_of(db: &Database, e: &Entry) -> Vec<AttachmentInfo> {
    let mut v: Vec<AttachmentInfo> = e
        .attachment_ids()
        .map(|(name, id)| AttachmentInfo {
            name: name.to_string(),
            size: db.attachment_data(id).map(|d| d.get().len()).unwrap_or(0),
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

// ---------------------------------------------------------------- history

pub fn history_of(db: &Database, id: EntryId) -> Result<Vec<HistoryItem>> {
    let e = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let current_pw = e.get_password().unwrap_or_default();
    let versions = e.history.as_ref().map(|h| h.get_entries().clone()).unwrap_or_default();
    Ok(versions
        .iter()
        .enumerate()
        .map(|(index, v)| HistoryItem {
            index,
            modified: v.times.last_modification,
            title: v.get_title().unwrap_or_default().to_string(),
            username: v.get_username().unwrap_or_default().to_string(),
            password_differs: v.get_password().unwrap_or_default() != current_pw,
        })
        .collect())
}

/// The contents of history version `index` (0 = newest).
pub fn history_version(db: &Database, id: EntryId, index: usize) -> Result<EntryData> {
    let e = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let v = e
        .history
        .as_ref()
        .and_then(|h| h.get_entries().get(index))
        .ok_or_else(|| Error::NotFound(format!("версия {index}")))?;
    Ok(read_entry(v))
}

/// Makes history version `index` current again; the current version goes to history.
pub fn restore_history_version(db: &mut Database, id: EntryId, index: usize) -> Result<()> {
    let version: Entry = {
        let e = db.entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
        e.history
            .as_ref()
            .and_then(|h| h.get_entries().get(index))
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("версия {index}")))?
    };
    snapshot_to_history(db, id)?;
    let parent = db.entry_parent_id(id).expect("entry exists");
    let mut current: Entry = db.entry_value(id).expect("entry exists").clone();
    // History versions share the database's attachment pool, so the old
    // version's attachment IDs are valid as they are.
    let mut restored = version;
    restored.history = current.history.take();
    restored.times = current.times.clone();
    restored.times.last_modification = Some(Times::now());
    restored.set_previous_parent_group(current.previous_parent_group());
    db.put_entry(restored, parent)
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}

// ---------------------------------------------------------------- groups & trash

pub fn group_path(db: &Database, group: GroupId) -> Vec<String> {
    let mut path = Vec::new();
    let mut cursor = Some(group);
    let root = db.root_id();
    while let Some(g) = cursor {
        if g == root {
            break;
        }
        match db.group_value(g) {
            Some(v) => {
                path.push(v.name.clone());
                cursor = db.group_parent_id(g);
            }
            None => break,
        }
    }
    path.reverse();
    path
}

pub fn trash_id(db: &Database) -> Option<GroupId> {
    let id = GroupId::from_uuid(db.meta.recyclebin_uuid?);
    db.group_value(id).map(|_| id)
}

/// Whether `group` is the recycle bin or inside it.
pub fn is_in_trash(db: &Database, group: GroupId) -> bool {
    let Some(trash) = trash_id(db) else {
        return false;
    };
    let mut cursor = Some(group);
    while let Some(g) = cursor {
        if g == trash {
            return true;
        }
        cursor = db.group_parent_id(g);
    }
    false
}

pub fn entry_in_trash(db: &Database, id: EntryId) -> bool {
    db.entry_parent_id(id).map(|g| is_in_trash(db, g)).unwrap_or(false)
}

fn ensure_trash(db: &mut Database) -> GroupId {
    if let Some(id) = trash_id(db) {
        return id;
    }
    let mut root = db.root_mut();
    let mut g = root.add_group();
    g.name = TRASH_NAME.to_string();
    g.set_icon_builtin(43);
    g.enable_autotype = Some(false);
    g.enable_searching = Some(false);
    let id = g.id();
    db.meta.recyclebin_enabled = Some(true);
    db.meta.recyclebin_uuid = Some(id.uuid());
    db.meta.recyclebin_changed = Some(Times::now());
    id
}

/// Deletes an entry: moves it to the recycle bin, or removes it for good if it
/// is already there.
pub fn delete_entry(db: &mut Database, id: EntryId) -> Result<()> {
    let parent = db.entry_parent_id(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    if is_in_trash(db, parent) || db.meta.recyclebin_enabled == Some(false) {
        let mut e = db.entry_mut(id).expect("entry exists");
        e.track_changes().remove();
        return Ok(());
    }
    let trash = ensure_trash(db);
    let mut e: Entry = db.entry_value(id).expect("entry exists").clone();
    e.set_previous_parent_group(Some(parent));
    e.times.location_changed = Some(Times::now());
    db.put_entry(e, trash).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}

/// Moves an entry to the group at `path` ("Work/Servers"; empty = the root),
/// creating missing groups. Not for entries in the recycle bin.
pub fn move_entry(db: &mut Database, id: EntryId, path: &str) -> Result<()> {
    let parent = db.entry_parent_id(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    if is_in_trash(db, parent) {
        return Err(Error::Invalid("запись в удалённых".into()));
    }
    let target = if path.split('/').all(|p| p.trim().is_empty()) {
        db.root_id()
    } else {
        ensure_group_path(db, path)
    };
    if target == parent {
        return Ok(());
    }
    let mut e: Entry = db.entry_value(id).expect("entry exists").clone();
    e.times.location_changed = Some(Times::now());
    db.put_entry(e, target).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}

/// Moves an entry out of the recycle bin to where it was (or to the root).
pub fn restore_entry(db: &mut Database, id: EntryId) -> Result<()> {
    let mut e: Entry = db
        .entry_value(id)
        .ok_or_else(|| Error::NotFound(id.to_string()))?
        .clone();
    let target = e
        .previous_parent_group()
        .filter(|g| db.group_value(*g).is_some() && !is_in_trash(db, *g))
        .unwrap_or_else(|| db.root_id());
    e.set_previous_parent_group(None);
    e.times.location_changed = Some(Times::now());
    db.put_entry(e, target).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(())
}

/// Removes for good what has been in the recycle bin longer than `days`.
/// Returns the number of removed entries.
pub fn purge_trash(db: &mut Database, days: i64, now: NaiveDateTime) -> usize {
    let Some(trash) = trash_id(db) else {
        return 0;
    };
    let cutoff = now - ChronoDuration::days(days);
    let old: Vec<EntryId> = db
        .iter_all_entries()
        .filter(|e| is_in_trash(db, e.parent().id()))
        .filter(|e| e.times.location_changed.map(|t| t < cutoff).unwrap_or(true))
        .map(|e| e.id())
        .collect();
    for id in &old {
        db.take_entry(*id);
        db.deleted_objects.insert(id.uuid(), Some(now));
    }
    // empty groups inside the bin that are old enough
    loop {
        let removable: Vec<GroupId> = db
            .iter_all_groups()
            .filter(|g| g.id() != trash && is_in_trash(db, g.id()))
            .filter(|g| g.times.location_changed.map(|t| t < cutoff).unwrap_or(true))
            .map(|g| g.id())
            .filter(|g| db.group_value(*g).map(|v| v.group_ids().next().is_none() && v.entry_ids().next().is_none()).unwrap_or(false))
            .collect();
        if removable.is_empty() {
            break;
        }
        for g in removable {
            if db.take_empty_group(g) {
                db.deleted_objects.insert(g.uuid(), Some(now));
            }
        }
    }
    old.len()
}

pub fn summarize(db: &Database, id: EntryId) -> Option<EntrySummary> {
    let e = db.entry(id)?;
    let parent = e.parent().id();
    Some(EntrySummary {
        id: id.uuid().to_string(),
        title: e.get_title().unwrap_or_default().to_string(),
        username: e.get_username().unwrap_or_default().to_string(),
        urls: entry_urls(&e),
        tags: e.tags.clone(),
        group: group_path(db, parent),
        has_password: !e.get_password().unwrap_or_default().is_empty(),
        has_otp: crate::totp::otp_uri_of(&e).is_some(),
        attachments: attachments_of(db, &e),
        in_trash: is_in_trash(db, parent),
        trashed_at: if is_in_trash(db, parent) { e.times.location_changed } else { None },
        modified: e.times.last_modification,
    })
}

/// All entries outside the recycle bin, sorted by title.
pub fn list_entries(db: &Database, include_trash: bool) -> Vec<EntrySummary> {
    let mut v: Vec<EntrySummary> = db
        .iter_all_entries()
        .filter_map(|e| summarize(db, e.id()))
        .filter(|s| include_trash || !s.in_trash)
        .collect();
    v.sort_by_key(|s| s.title.to_lowercase());
    v
}

/// Finds a group by path (`"Work/Servers"`), creating missing groups.
pub fn ensure_group_path(db: &mut Database, path: &str) -> GroupId {
    let mut current = db.root_id();
    for part in path.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        let existing = db
            .group(current)
            .and_then(|g| g.groups().find(|c| c.name == part).map(|c| c.id()));
        current = match existing {
            Some(id) => id,
            None => {
                let mut parent = db.group_mut(current).expect("group exists");
                let mut g = parent.add_group();
                g.name = part.to_string();
                g.id()
            }
        };
    }
    current
}

// ------------------------------------------------------------ generation

/// Key of the save counter in the database's custom data. It lives inside the
/// encrypted file, so the remote cannot change it without the master password.
pub const GENERATION_KEY: &str = "Sandiq.Generation";

/// The save counter of a database, if a Sandiq that knows about it wrote it.
pub fn generation(db: &Database) -> Option<u64> {
    match db.meta.custom_data.get(GENERATION_KEY)?.value.as_ref()? {
        keepass::db::CustomDataValue::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Sets the save counter (called with the next value before every save).
pub fn set_generation(db: &mut Database, n: u64) {
    db.meta.custom_data.insert(
        GENERATION_KEY.to_string(),
        keepass::db::CustomDataItem {
            value: Some(keepass::db::CustomDataValue::String(n.to_string())),
            last_modification_time: Some(keepass::db::Times::now()),
        },
    );
}
