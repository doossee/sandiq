//! Record-level merge of two versions of the database (spec 4.4).
//!
//! Works per entry and per group, by UUID, with the common ancestor (`base`)
//! when git knows it, and falls back to timestamps and `DeletedObjects` (the
//! KeePassXC "merge databases" rule) when it does not:
//!
//! * present on one side only → taken (unless the other side deleted it);
//! * changed on both sides → the later change wins, the other version goes into
//!   the entry's history, so nothing is lost;
//! * deleted on one side, changed on the other → the changed version is kept
//!   and a warning is reported. Moving an entry to the recycle bin counts as
//!   deleting it;
//! * deleted on one side, untouched on the other → deleted.
//!
//! The result starts from `local` (its file settings and key are kept).

use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use keepass::{
    db::{Entry, EntryId, Group, GroupId, Icon, Times},
    Database,
};
use serde::Serialize;
use uuid::Uuid;

use crate::model::{self, DEFAULT_HISTORY_MAX_ITEMS, DEFAULT_HISTORY_MAX_SIZE};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeWarning {
    /// Deleted (or moved to the recycle bin) on one computer and edited on the
    /// other: the edited version was kept.
    DeletedButEdited { title: String, deleted_here: bool },
    /// Group deleted on one side still had kept entries, so it stays.
    GroupKept { name: String },
}

impl std::fmt::Display for MergeWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeWarning::DeletedButEdited { title, deleted_here: true } => write!(
                f,
                "«{title}»: удалена на этом компьютере, но изменена на другом — оставлена изменённая версия"
            ),
            MergeWarning::DeletedButEdited { title, deleted_here: false } => write!(
                f,
                "«{title}»: удалена на другом компьютере, но изменена здесь — оставлена изменённая версия"
            ),
            MergeWarning::GroupKept { name } => {
                write!(f, "группа «{name}» удалена на другом компьютере, но в ней остались записи — группа сохранена")
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MergeReport {
    /// Entries taken from the other side (new or changed there).
    pub taken_from_remote: usize,
    /// Entries edited on both sides (later version won, the other is in history).
    pub conflicts: usize,
    pub deleted: usize,
    pub warnings: Vec<MergeWarning>,
}

impl MergeReport {
    pub fn changed_anything(&self) -> bool {
        self.taken_from_remote > 0 || self.conflicts > 0 || self.deleted > 0 || !self.warnings.is_empty()
    }
}

// ------------------------------------------------------------------ comparison

fn attachment_map(db: &Database, e: &Entry) -> HashMap<String, Vec<u8>> {
    e.attachment_ids()
        .map(|(n, id)| {
            (
                n.to_string(),
                db.attachment_data(id).map(|d| d.get().clone()).unwrap_or_default(),
            )
        })
        .collect()
}

fn icon_key(icon: Option<&Icon>) -> Option<String> {
    icon.map(|i| match i {
        Icon::BuiltIn(n) => format!("b{n}"),
        Icon::Custom(c) => format!("c{}", c.uuid()),
    })
}

/// Same user-visible contents (fields, tags, files, icon, colours, auto-type,
/// expiry). Ignores history, location and access counters.
pub fn entry_content_eq(da: &Database, a: &Entry, db_: &Database, b: &Entry) -> bool {
    let fields_a: HashMap<&String, &String> = a.fields.iter().map(|(k, v)| (k, v.get())).collect();
    let fields_b: HashMap<&String, &String> = b.fields.iter().map(|(k, v)| (k, v.get())).collect();
    let mut tags_a = a.tags.clone();
    let mut tags_b = b.tags.clone();
    tags_a.sort();
    tags_b.sort();
    let custom_a: HashMap<&String, _> = a.custom_data.iter().map(|(k, v)| (k, &v.value)).collect();
    let custom_b: HashMap<&String, _> = b.custom_data.iter().map(|(k, v)| (k, &v.value)).collect();
    fields_a == fields_b
        && tags_a == tags_b
        && icon_key(a.icon()) == icon_key(b.icon())
        && a.foreground_color == b.foreground_color
        && a.background_color == b.background_color
        && a.override_url == b.override_url
        && a.quality_check == b.quality_check
        && a.autotype == b.autotype
        && custom_a == custom_b
        && a.times.expires == b.times.expires
        && (a.times.expires != Some(true) || a.times.expiry == b.times.expiry)
        && attachment_map(da, a) == attachment_map(db_, b)
}

fn group_props_eq(a: &Group, b: &Group) -> bool {
    let custom_a: HashMap<&String, _> = a.custom_data.iter().map(|(k, v)| (k, &v.value)).collect();
    let custom_b: HashMap<&String, _> = b.custom_data.iter().map(|(k, v)| (k, &v.value)).collect();
    a.name == b.name
        && a.notes == b.notes
        && a.tags == b.tags
        && icon_key(a.icon()) == icon_key(b.icon())
        && custom_a == custom_b
        && a.default_autotype_sequence == b.default_autotype_sequence
        && a.enable_autotype == b.enable_autotype
        && a.enable_searching == b.enable_searching
        && a.times.expires == b.times.expires
}

fn modified(e: &Entry) -> NaiveDateTime {
    e.times.last_modification.unwrap_or_else(Times::epoch)
}

fn location_changed(times: &Times) -> NaiveDateTime {
    times.location_changed.unwrap_or_else(Times::epoch)
}

fn title_of(e: &Entry) -> String {
    e.get_title().unwrap_or("(без названия)").to_string()
}

// ------------------------------------------------------------------ merge

struct Ctx<'a> {
    base: Option<&'a Database>,
    local: &'a Database,
    remote: &'a Database,
    merged: Database,
    roots: HashSet<GroupId>,
    report: MergeReport,
}

impl Ctx<'_> {
    /// Maps any side's root group to the merged root.
    fn map_group(&self, id: GroupId) -> GroupId {
        if self.roots.contains(&id) {
            self.merged.root_id()
        } else {
            id
        }
    }

    fn parent_in(&self, db: &Database, id: EntryId) -> Option<GroupId> {
        db.entry_parent_id(id).map(|g| self.map_group(g))
    }

    fn group_parent_in(&self, db: &Database, id: GroupId) -> Option<GroupId> {
        db.group_parent_id(id).map(|g| self.map_group(g))
    }

    fn deleted_in(&self, db: &Database, uuid: Uuid) -> Option<Option<NaiveDateTime>> {
        db.deleted_objects.get(&uuid).copied()
    }

    /// Makes sure `group` (and its ancestors) exist in the merged database,
    /// copying them from whichever side has them. Returns the group to use.
    fn ensure_group(&mut self, group: GroupId) -> GroupId {
        let group = self.map_group(group);
        if self.merged.group_value(group).is_some() {
            return group;
        }
        let source = if self.remote.group_value(group).is_some() {
            self.remote
        } else if self.local.group_value(group).is_some() {
            self.local
        } else if let Some(base) = self.base.filter(|b| b.group_value(group).is_some()) {
            base
        } else {
            return self.merged.root_id();
        };
        let parent = source
            .group_parent_id(group)
            .map(|p| self.ensure_group(p))
            .unwrap_or_else(|| self.merged.root_id());
        let value = self.merged.import_group_from(source, group).expect("group exists in source");
        if self.merged.put_group(value, parent).is_err() {
            return self.merged.root_id();
        }
        group
    }

    fn is_trash_in(&self, db: &Database, group: GroupId) -> bool {
        model::is_in_trash(db, group)
    }
}

/// Merges `remote` into `local`. `base` is their common ancestor, if known.
pub fn merge(base: Option<&Database>, local: &Database, remote: &Database) -> (Database, MergeReport) {
    let mut roots: HashSet<GroupId> = [local.root_id(), remote.root_id()].into_iter().collect();
    if let Some(b) = base {
        roots.insert(b.root_id());
    }
    let mut ctx = Ctx {
        base,
        local,
        remote,
        merged: local.clone(),
        roots,
        report: MergeReport::default(),
    };

    merge_meta(&mut ctx);
    let groups_to_delete = merge_groups(&mut ctx);
    merge_entries(&mut ctx);
    delete_groups(&mut ctx, groups_to_delete);
    unify_recycle_bins(&mut ctx);
    merge_deleted_objects(&mut ctx);
    ctx.merged.rebuild_references();
    (ctx.merged, ctx.report)
}

fn merge_meta(ctx: &mut Ctx) {
    let r = &ctx.remote.meta;
    let m = &mut ctx.merged.meta;
    if r.database_name_changed > m.database_name_changed {
        m.database_name = r.database_name.clone();
        m.database_name_changed = r.database_name_changed;
    }
    if r.database_description_changed > m.database_description_changed {
        m.database_description = r.database_description.clone();
        m.database_description_changed = r.database_description_changed;
    }
    if r.default_username_changed > m.default_username_changed {
        m.default_username = r.default_username.clone();
        m.default_username_changed = r.default_username_changed;
    }
    if r.settings_changed > m.settings_changed {
        m.history_max_items = r.history_max_items;
        m.history_max_size = r.history_max_size;
        m.maintenance_history_days = r.maintenance_history_days;
        m.memory_protection = r.memory_protection.clone();
        m.color = r.color.clone();
        m.settings_changed = r.settings_changed;
    }
    // recycle bin: adopt the remote one if we have none
    let local_bin = model::trash_id(ctx.local);
    let remote_bin = model::trash_id(ctx.remote);
    if local_bin.is_none() && remote_bin.is_some() {
        m.recyclebin_uuid = ctx.remote.meta.recyclebin_uuid;
        m.recyclebin_changed = ctx.remote.meta.recyclebin_changed;
        m.recyclebin_enabled = ctx.remote.meta.recyclebin_enabled;
    }
    for (k, v) in ctx.remote.meta.custom_data.iter() {
        let take = match m.custom_data.get(k) {
            None => true,
            Some(mine) => v.last_modification_time > mine.last_modification_time,
        };
        if take {
            m.custom_data.insert(k.clone(), v.clone());
        }
    }
    let icons: Vec<_> = ctx.remote.iter_all_custom_icons().map(|i| i.id()).collect();
    for icon in icons {
        ctx.merged.import_custom_icon_from(ctx.remote, icon);
    }
}

/// Groups in top-down order (parents before children).
fn groups_top_down(db: &Database) -> Vec<GroupId> {
    let mut out = Vec::new();
    let mut queue = vec![db.root_id()];
    while let Some(g) = queue.pop() {
        out.push(g);
        if let Some(v) = db.group_value(g) {
            let mut children: Vec<GroupId> = v.group_ids().collect();
            children.reverse();
            queue.extend(children);
        }
    }
    out
}

/// Merges group properties and locations. Returns groups that should be
/// deleted once entries are merged (if they end up empty).
fn merge_groups(ctx: &mut Ctx) -> Vec<GroupId> {
    let mut to_delete = Vec::new();
    let mut order: Vec<GroupId> = groups_top_down(ctx.remote);
    for g in groups_top_down(ctx.local) {
        if !order.contains(&g) {
            order.push(g);
        }
    }
    for gid in order {
        if ctx.roots.contains(&gid) {
            continue;
        }
        let l = ctx.local.group_value(gid);
        let r = ctx.remote.group_value(gid);
        let b = ctx.base.and_then(|b| b.group_value(gid));
        match (l, r) {
            (Some(l), Some(r)) => {
                // properties
                let take_remote_props = if group_props_eq(l, r) {
                    false
                } else {
                    match b {
                        Some(b) => {
                            let cl = !group_props_eq(l, b);
                            let cr = !group_props_eq(r, b);
                            match (cl, cr) {
                                (false, true) => true,
                                (true, true) => r.times.last_modification > l.times.last_modification,
                                _ => false,
                            }
                        }
                        None => r.times.last_modification > l.times.last_modification,
                    }
                };
                // location
                let pl = ctx.group_parent_in(ctx.local, gid);
                let pr = ctx.group_parent_in(ctx.remote, gid);
                let take_remote_location = if pl == pr {
                    false
                } else {
                    let pb = b.and(ctx.base).and_then(|base| ctx.group_parent_in(base, gid));
                    match pb {
                        Some(pb) => {
                            let ml = pl != Some(pb);
                            let mr = pr != Some(pb);
                            match (ml, mr) {
                                (false, true) => true,
                                (true, true) => location_changed(&r.times) > location_changed(&l.times),
                                _ => false,
                            }
                        }
                        None => location_changed(&r.times) > location_changed(&l.times),
                    }
                };
                if take_remote_props || take_remote_location {
                    let source_for_props = if take_remote_props { ctx.remote } else { ctx.local };
                    let mut value = ctx
                        .merged
                        .import_group_from(source_for_props, gid)
                        .expect("group exists");
                    let parent_src = if take_remote_location { r } else { l };
                    value.times.location_changed = parent_src.times.location_changed;
                    value.set_previous_parent_group(parent_src.previous_parent_group());
                    let parent_id = if take_remote_location { pr } else { pl };
                    let parent = parent_id.map(|p| ctx.ensure_group(p)).unwrap_or(ctx.merged.root_id());
                    if ctx.merged.put_group(value, parent).is_err() {
                        // would create a cycle: keep local placement
                    }
                }
            }
            (None, Some(r)) => {
                let deleted_locally = b.is_some() || ctx.deleted_in(ctx.local, gid.uuid()).is_some();
                if deleted_locally {
                    // Re-created later only if a kept entry needs it.
                    let _ = r;
                    continue;
                }
                let parent = ctx
                    .group_parent_in(ctx.remote, gid)
                    .map(|p| ctx.ensure_group(p))
                    .unwrap_or(ctx.merged.root_id());
                let value = ctx.merged.import_group_from(ctx.remote, gid).expect("group exists");
                let _ = ctx.merged.put_group(value, parent);
            }
            (Some(l), None) => {
                let deleted_remotely = b.is_some() || ctx.deleted_in(ctx.remote, gid.uuid()).is_some();
                if !deleted_remotely {
                    continue;
                }
                let changed_locally = match b {
                    Some(b) => !group_props_eq(l, b),
                    None => match ctx.deleted_in(ctx.remote, gid.uuid()).flatten() {
                        Some(t) => l.times.last_modification.map(|m| m > t).unwrap_or(false),
                        None => false,
                    },
                };
                if !changed_locally {
                    to_delete.push(gid);
                }
            }
            (None, None) => {}
        }
    }
    to_delete
}

fn merge_entries(ctx: &mut Ctx) {
    let mut ids: Vec<EntryId> = ctx.local.iter_all_entries().map(|e| e.id()).collect();
    for e in ctx.remote.iter_all_entries() {
        if ctx.local.entry_value(e.id()).is_none() {
            ids.push(e.id());
        }
    }
    let max_items = ctx.merged.meta.history_max_items.unwrap_or(DEFAULT_HISTORY_MAX_ITEMS);
    let max_size = ctx.merged.meta.history_max_size.unwrap_or(DEFAULT_HISTORY_MAX_SIZE);

    for id in ids {
        let l = ctx.local.entry_value(id);
        let r = ctx.remote.entry_value(id);
        let b = ctx.base.and_then(|base| base.entry_value(id));
        match (l, r) {
            (Some(l), Some(r)) => merge_both(ctx, id, l, r, b, max_items, max_size),
            (Some(l), None) => {
                let remote_deleted = b.is_some() || ctx.deleted_in(ctx.remote, id.uuid()).is_some();
                if !remote_deleted {
                    continue; // new here
                }
                let edited_here = match b {
                    Some(b) => !entry_content_eq(ctx.local, l, ctx.base.unwrap(), b),
                    None => match ctx.deleted_in(ctx.remote, id.uuid()).flatten() {
                        Some(t) => modified(l) > t,
                        None => false,
                    },
                };
                if edited_here {
                    ctx.report.warnings.push(MergeWarning::DeletedButEdited {
                        title: title_of(l),
                        deleted_here: false,
                    });
                    // if it sits in our bin, bring it back
                    if let Some(p) = ctx.parent_in(ctx.local, id) {
                        if ctx.is_trash_in(ctx.local, p) {
                            restore_out_of_trash(ctx, id, l);
                        }
                    }
                } else {
                    ctx.merged.take_entry(id);
                    let when = ctx.deleted_in(ctx.remote, id.uuid()).flatten().or(Some(Times::now()));
                    ctx.merged.deleted_objects.insert(id.uuid(), when);
                    ctx.report.deleted += 1;
                }
            }
            (None, Some(r)) => {
                let local_deleted = b.is_some() || ctx.deleted_in(ctx.local, id.uuid()).is_some();
                if local_deleted {
                    let edited_there = match b {
                        Some(b) => !entry_content_eq(ctx.remote, r, ctx.base.unwrap(), b),
                        None => match ctx.deleted_in(ctx.local, id.uuid()).flatten() {
                            Some(t) => modified(r) > t,
                            None => false,
                        },
                    };
                    if !edited_there {
                        continue; // stays deleted
                    }
                    ctx.report.warnings.push(MergeWarning::DeletedButEdited {
                        title: title_of(r),
                        deleted_here: true,
                    });
                    ctx.merged.deleted_objects.remove(&id.uuid());
                }
                let entry = ctx.merged.import_entry_from(ctx.remote, id).expect("entry exists");
                let parent = ctx
                    .parent_in(ctx.remote, id)
                    .map(|p| ctx.ensure_group(p))
                    .unwrap_or(ctx.merged.root_id());
                ctx.merged.put_entry(entry, parent).expect("parent ensured");
                ctx.report.taken_from_remote += 1;
            }
            (None, None) => {}
        }
    }
}

fn restore_out_of_trash(ctx: &mut Ctx, id: EntryId, l: &Entry) {
    let target = l
        .previous_parent_group()
        .map(|g| ctx.map_group(g))
        .filter(|g| ctx.merged.group_value(*g).is_some() && !model::is_in_trash(&ctx.merged, *g))
        .unwrap_or_else(|| ctx.merged.root_id());
    if let Some(mut e) = ctx.merged.entry_value(id).cloned() {
        e.set_previous_parent_group(None);
        let _ = ctx.merged.put_entry(e, target);
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_both(
    ctx: &mut Ctx,
    id: EntryId,
    l: &Entry,
    r: &Entry,
    b: Option<&Entry>,
    max_items: isize,
    max_size: isize,
) {
    let base_db = ctx.base;
    let same_content = entry_content_eq(ctx.local, l, ctx.remote, r);
    let (changed_l, changed_r) = match (b, base_db) {
        (Some(b), Some(bdb)) => (
            !entry_content_eq(ctx.local, l, bdb, b),
            !entry_content_eq(ctx.remote, r, bdb, b),
        ),
        _ => (!same_content, !same_content),
    };

    // ---- contents
    #[derive(PartialEq)]
    enum Winner {
        Local,
        Remote,
    }
    let mut conflict = false;
    let winner = if same_content {
        Winner::Local
    } else {
        match (changed_l, changed_r) {
            (false, true) => Winner::Remote,
            (true, false) | (false, false) => Winner::Local,
            (true, true) => {
                conflict = true;
                if modified(r) > modified(l) {
                    Winner::Remote
                } else {
                    Winner::Local
                }
            }
        }
    };

    // ---- location
    let pl = ctx.parent_in(ctx.local, id);
    let pr = ctx.parent_in(ctx.remote, id);
    let pb = b.and(base_db).and_then(|bdb| ctx.parent_in(bdb, id));
    let location_remote = if pl == pr {
        false
    } else {
        match pb {
            Some(pb) => match (pl != Some(pb), pr != Some(pb)) {
                (false, true) => true,
                (true, true) => location_changed(&r.times) > location_changed(&l.times),
                _ => false,
            },
            None => location_changed(&r.times) > location_changed(&l.times),
        }
    };

    // Deleted (moved to the bin) on one side, edited on the other: keep it out of the bin.
    let mut parent = if location_remote { pr } else { pl };
    let mut location_from = if location_remote { r } else { l };
    if let Some(p) = parent {
        let in_trash_now = if location_remote {
            model::is_in_trash(ctx.remote, p)
        } else {
            model::is_in_trash(ctx.local, p)
        };
        let other_in_trash = if location_remote {
            pl.map(|g| model::is_in_trash(ctx.local, g)).unwrap_or(false)
        } else {
            pr.map(|g| model::is_in_trash(ctx.remote, g)).unwrap_or(false)
        };
        if in_trash_now && !other_in_trash {
            let (other_changed, other, trashed_at) = if location_remote {
                (changed_l, l, location_changed(&r.times))
            } else {
                (changed_r, r, location_changed(&l.times))
            };
            let edited_after = if b.is_some() {
                other_changed
            } else {
                modified(other) > trashed_at
            };
            if edited_after {
                ctx.report.warnings.push(MergeWarning::DeletedButEdited {
                    title: title_of(other),
                    deleted_here: !location_remote,
                });
                parent = if location_remote { pl } else { pr };
                location_from = other;
            }
        }
    }

    let loser_already_in_history = same_content || history_contains(ctx.local, l, ctx.remote, r);
    let nothing_to_do =
        winner == Winner::Local && parent == pl && loser_already_in_history && histories_cover(l, r);
    if nothing_to_do {
        return;
    }

    // ---- build the merged entry
    let mut entry: Entry = match winner {
        Winner::Local => ctx.merged.entry_value(id).expect("local entry").clone(),
        Winner::Remote => ctx.merged.import_entry_from(ctx.remote, id).expect("remote entry"),
    };
    // history: union of both sides plus the losing version
    let mut versions: Vec<Entry> = Vec::new();
    let local_hist: Vec<Entry> = l.history.as_ref().map(|h| h.get_entries().clone()).unwrap_or_default();
    versions.extend(local_hist);
    let remote_hist: Vec<Entry> = r.history.as_ref().map(|h| h.get_entries().clone()).unwrap_or_default();
    for v in remote_hist {
        versions.push(ctx.merged.import_entry_value_from(ctx.remote, &v));
    }
    let mut loser_version: Option<Entry> = None;
    if !same_content {
        let mut loser = match winner {
            Winner::Local => ctx.merged.import_entry_value_from(ctx.remote, r),
            Winner::Remote => l.clone(),
        };
        loser.history = None;
        loser_version = Some(loser.clone());
        versions.push(loser);
    }
    let winner_version_time = modified(&entry);
    let mut unique: Vec<Entry> = Vec::new();
    for mut v in versions {
        v.history = None;
        // never keep a copy identical to the current version
        if modified(&v) == winner_version_time && entry_content_eq(&ctx.merged, &v, &ctx.merged, &entry) {
            continue;
        }
        let dup = unique.iter().any(|u| {
            modified(u) == modified(&v) && entry_content_eq(&ctx.merged, u, &ctx.merged, &v)
        });
        if !dup {
            unique.push(v);
        }
    }
    unique.sort_by_key(|v| std::cmp::Reverse(modified(v)));
    if let Some(slot) = entry.history_versions_mut() {
        *slot = unique;
    } else {
        entry.history = Some(Default::default());
        *entry.history_versions_mut().expect("just set") = unique;
    }
    model::trim_history(&ctx.merged, &mut entry, max_items.max(1), max_size);
    // The losing version must survive trimming: that is the "nothing is lost" promise.
    if let Some(loser) = loser_version {
        let merged = &ctx.merged;
        let versions = entry.history_versions_mut().expect("history exists");
        let present = versions
            .iter()
            .any(|v| modified(v) == modified(&loser) && entry_content_eq(merged, v, merged, &loser));
        if !present {
            versions.push(loser);
            versions.sort_by_key(|v| std::cmp::Reverse(modified(v)));
        }
    }

    // times: contents from the winner, location from the location side
    entry.times.location_changed = location_from.times.location_changed;
    entry.set_previous_parent_group(location_from.previous_parent_group());
    entry.times.usage_count = match (l.times.usage_count, r.times.usage_count) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    entry.times.last_access = l.times.last_access.max(r.times.last_access);

    let parent = parent.map(|p| ctx.ensure_group(p)).unwrap_or(ctx.merged.root_id());
    ctx.merged.put_entry(entry, parent).expect("parent ensured");
    if winner == Winner::Remote {
        ctx.report.taken_from_remote += 1;
    }
    if conflict {
        ctx.report.conflicts += 1;
    }
}

/// Whether `l`'s history holds a version identical to `r`.
fn history_contains(ldb: &Database, l: &Entry, rdb: &Database, r: &Entry) -> bool {
    l.history
        .as_ref()
        .map(|h| {
            h.get_entries()
                .iter()
                .any(|v| modified(v) == modified(r) && entry_content_eq(ldb, v, rdb, r))
        })
        .unwrap_or(false)
}

/// Whether the local history already contains every remote history version
/// (by modification time), so nothing needs to be added.
fn histories_cover(l: &Entry, r: &Entry) -> bool {
    let lt: HashSet<NaiveDateTime> = l
        .history
        .as_ref()
        .map(|h| h.get_entries().iter().map(modified).collect())
        .unwrap_or_default();
    r.history
        .as_ref()
        .map(|h| h.get_entries().iter().all(|v| lt.contains(&modified(v)) || modified(v) == modified(l)))
        .unwrap_or(true)
}

/// Both databases hold the same entries and groups in the same places, with the
/// same earlier versions: putting one in place of the other loses nothing.
pub fn same_contents(a: &Database, b: &Database) -> bool {
    let place = |db: &Database, g: Option<GroupId>| g.filter(|g| *g != db.root_id());
    let groups = |db: &Database| groups_top_down(db).into_iter().filter(|g| *g != db.root_id()).collect::<HashSet<_>>();
    let entries = |db: &Database| db.iter_all_entries().map(|e| e.id()).collect::<HashSet<_>>();
    let ids = entries(a);
    let group_ids = groups(a);
    ids == entries(b)
        && group_ids == groups(b)
        && group_ids.iter().all(|g| {
            place(a, a.group_parent_id(*g)) == place(b, b.group_parent_id(*g))
                && matches!((a.group_value(*g), b.group_value(*g)), (Some(x), Some(y)) if group_props_eq(x, y))
        })
        && ids.iter().all(|id| {
            place(a, a.entry_parent_id(*id)) == place(b, b.entry_parent_id(*id))
                && matches!((a.entry_value(*id), b.entry_value(*id)), (Some(x), Some(y))
                    if entry_content_eq(a, x, b, y) && histories_cover(x, y) && histories_cover(y, x))
        })
}

fn delete_groups(ctx: &mut Ctx, groups: Vec<GroupId>) {
    // children first
    let order = groups_top_down(&ctx.merged);
    let mut sorted: Vec<GroupId> = groups.into_iter().filter(|g| order.contains(g)).collect();
    sorted.sort_by_key(|g| std::cmp::Reverse(order.iter().position(|x| x == g)));
    for g in sorted {
        if ctx.merged.take_empty_group(g) {
            let when = ctx.deleted_in(ctx.remote, g.uuid()).flatten().or(Some(Times::now()));
            ctx.merged.deleted_objects.insert(g.uuid(), when);
        } else if let Some(v) = ctx.merged.group_value(g) {
            ctx.report.warnings.push(MergeWarning::GroupKept { name: v.name.clone() });
        }
    }
}

/// If both sides created their own recycle bin, keep ours and move the other's
/// contents into it.
fn unify_recycle_bins(ctx: &mut Ctx) {
    let (Some(local_bin), Some(remote_bin)) = (model::trash_id(ctx.local), model::trash_id(ctx.remote)) else {
        return;
    };
    if local_bin == remote_bin || ctx.merged.group_value(remote_bin).is_none() {
        return;
    }
    let (entries, groups): (Vec<EntryId>, Vec<GroupId>) = {
        let g = ctx.merged.group_value(remote_bin).expect("checked");
        (g.entry_ids().collect(), g.group_ids().collect())
    };
    for e in entries {
        if let Some(v) = ctx.merged.entry_value(e).cloned() {
            let _ = ctx.merged.put_entry(v, local_bin);
        }
    }
    for g in groups {
        if let Some(v) = ctx.merged.group_value(g).cloned() {
            let _ = ctx.merged.put_group(v, local_bin);
        }
    }
    if ctx.merged.take_empty_group(remote_bin) {
        ctx.merged.deleted_objects.insert(remote_bin.uuid(), Some(Times::now()));
    }
}

fn merge_deleted_objects(ctx: &mut Ctx) {
    for (uuid, when) in ctx.remote.deleted_objects.iter() {
        let entry = ctx.merged.deleted_objects.entry(*uuid).or_insert(*when);
        if *when > *entry {
            *entry = *when;
        }
    }
    let present: HashSet<Uuid> = ctx
        .merged
        .iter_all_entries()
        .map(|e| e.id().uuid())
        .chain(ctx.merged.iter_all_groups().map(|g| g.id().uuid()))
        .collect();
    ctx.merged.deleted_objects.retain(|uuid, _| !present.contains(uuid));
}
