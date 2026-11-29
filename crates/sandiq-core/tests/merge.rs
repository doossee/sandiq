//! Merge cases from spec 4.4 (and criteria 4 of section 7).

use chrono::{Duration, NaiveDateTime};
use keepass::{
    db::{EntryId, Times},
    Database,
};
use sandiq_core::{
    merge::{entry_content_eq, merge, MergeWarning},
    model::{self, EntryData},
    store::{self, KdfParams},
    MasterKey,
};

fn t(offset_secs: i64) -> NaiveDateTime {
    chrono::DateTime::from_timestamp(1_750_000_000 + offset_secs, 0).unwrap().naive_utc()
}

fn data(title: &str, password: &str) -> EntryData {
    let mut d = EntryData::default();
    d.title = title.into();
    d.username = "u".into();
    d.password = password.into();
    d
}

fn base_db() -> (Database, EntryId, EntryId) {
    let mut db = Database::with_config(store::new_database_config(KdfParams::insecure_for_tests()));
    let a = model::add_entry(&mut db, None, &data("A", "a0")).unwrap();
    let b = model::add_entry(&mut db, None, &data("B", "b0")).unwrap();
    for id in [a, b] {
        set_times(&mut db, id, t(0));
    }
    (db, a, b)
}

fn set_times(db: &mut Database, id: EntryId, at: NaiveDateTime) {
    let mut e = db.entry_mut(id).unwrap();
    e.times.last_modification = Some(at);
    e.times.location_changed = Some(at);
    e.times.creation = Some(at);
}

/// Edits the password at a given time (history gets the old version).
fn edit(db: &mut Database, id: EntryId, password: &str, at: NaiveDateTime) {
    let mut d = model::read_entry(&db.entry(id).unwrap());
    d.password = password.into();
    assert!(model::update_entry(db, id, &d).unwrap());
    db.entry_mut(id).unwrap().times.last_modification = Some(at);
}

fn password(db: &Database, id: EntryId) -> Option<String> {
    db.entry(id).map(|e| e.get_password().unwrap_or_default().to_string())
}

fn history_passwords(db: &Database, id: EntryId) -> Vec<String> {
    db.entry(id)
        .unwrap()
        .history
        .as_ref()
        .unwrap()
        .get_entries()
        .iter()
        .map(|v| v.get_password().unwrap_or_default().to_string())
        .collect()
}

fn roundtrip(mut db: Database) -> Database {
    let key = MasterKey::from_password("k");
    let bytes = store::encrypt(&mut db, &key).unwrap();
    store::decrypt(&bytes, &key).unwrap()
}

#[test]
fn entry_only_on_one_side_is_taken() {
    let (base, _, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    let l_new = model::add_entry(&mut local, None, &data("Local new", "l")).unwrap();
    let r_new = model::add_entry(&mut remote, None, &data("Remote new", "r")).unwrap();
    model::add_attachment(&mut remote, r_new, "id_ed25519", b"PRIVATE KEY".to_vec()).unwrap();

    let (merged, report) = merge(Some(&base), &local, &remote);
    let merged = roundtrip(merged);
    assert_eq!(password(&merged, l_new).as_deref(), Some("l"));
    assert_eq!(password(&merged, r_new).as_deref(), Some("r"));
    assert_eq!(model::attachment_bytes(&merged, r_new, "id_ed25519").unwrap(), b"PRIVATE KEY");
    assert_eq!(merged.num_entries(), 4);
    assert!(report.warnings.is_empty());
}

#[test]
fn different_entries_edited_on_two_computers_both_kept() {
    let (base, a, b) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "a-local", t(100));
    edit(&mut remote, b, "b-remote", t(50));

    let (merged, report) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("a-local"));
    assert_eq!(password(&merged, b).as_deref(), Some("b-remote"));
    assert_eq!(report.conflicts, 0);
    // and the other way round gives the same contents
    let (merged2, _) = merge(Some(&base), &remote, &local);
    assert_eq!(password(&merged2, a).as_deref(), Some("a-local"));
    assert_eq!(password(&merged2, b).as_deref(), Some("b-remote"));
}

#[test]
fn same_entry_edited_on_both_later_wins_other_in_history() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "a-local-earlier", t(100));
    edit(&mut remote, a, "a-remote-later", t(200));

    let (merged, report) = merge(Some(&base), &local, &remote);
    let merged = roundtrip(merged);
    assert_eq!(password(&merged, a).as_deref(), Some("a-remote-later"));
    let hist = history_passwords(&merged, a);
    assert!(hist.contains(&"a-local-earlier".to_string()), "{hist:?}");
    assert!(hist.contains(&"a0".to_string()), "{hist:?}");
    assert_eq!(report.conflicts, 1);

    // symmetric: from the other computer's point of view
    let (merged2, _) = merge(Some(&base), &remote, &local);
    assert_eq!(password(&merged2, a).as_deref(), Some("a-remote-later"));
    assert!(history_passwords(&merged2, a).contains(&"a-local-earlier".to_string()));
}

#[test]
fn local_later_edit_wins() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "local-later", t(300));
    edit(&mut remote, a, "remote-earlier", t(200));
    let (merged, _) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("local-later"));
    assert!(history_passwords(&merged, a).contains(&"remote-earlier".to_string()));
}

#[test]
fn losing_version_survives_long_history() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    local.meta.history_max_items = Some(3);
    remote.meta.history_max_items = Some(3);
    edit(&mut local, a, "local-once", t(10));
    for i in 0..8 {
        edit(&mut remote, a, &format!("remote-{i}"), t(100 + i));
    }
    let (merged, _) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("remote-7"));
    assert!(history_passwords(&merged, a).contains(&"local-once".to_string()));
}

#[test]
fn deleted_on_one_side_untouched_on_other_is_deleted() {
    let (base, a, b) = base_db();
    let local = base.clone();
    let mut remote = base.clone();
    // permanent delete on remote
    model::delete_entry(&mut remote, a).unwrap();
    model::delete_entry(&mut remote, a).unwrap();
    let (merged, report) = merge(Some(&base), &local, &remote);
    assert!(merged.entry(a).is_none());
    assert!(merged.entry(b).is_some());
    assert!(merged.deleted_objects.contains_key(&a.uuid()));
    assert_eq!(report.deleted, 1);
    // also when we are the side that deleted
    let (merged2, _) = merge(Some(&base), &remote, &local);
    assert!(merged2.entry(a).is_none());
}

#[test]
fn deleted_there_edited_here_is_kept_with_warning() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "edited-here", t(100));
    model::delete_entry(&mut remote, a).unwrap();
    model::delete_entry(&mut remote, a).unwrap();

    let (merged, report) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("edited-here"));
    assert!(!merged.deleted_objects.contains_key(&a.uuid()));
    assert_eq!(
        report.warnings,
        vec![MergeWarning::DeletedButEdited {
            title: "A".into(),
            deleted_here: false
        }]
    );
    // the other computer gets the same result
    let (merged2, report2) = merge(Some(&base), &remote, &local);
    assert_eq!(password(&merged2, a).as_deref(), Some("edited-here"));
    assert!(!merged2.deleted_objects.contains_key(&a.uuid()));
    assert!(matches!(
        report2.warnings.as_slice(),
        [MergeWarning::DeletedButEdited { deleted_here: true, .. }]
    ));
}

#[test]
fn moved_to_trash_there_edited_here_stays_out_of_trash() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "edited-here", t(100));
    model::delete_entry(&mut remote, a).unwrap(); // to the bin
    assert!(model::entry_in_trash(&remote, a));

    let (merged, report) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("edited-here"));
    assert!(!model::entry_in_trash(&merged, a));
    assert_eq!(report.warnings.len(), 1);

    let (merged2, report2) = merge(Some(&base), &remote, &local);
    assert!(!model::entry_in_trash(&merged2, a));
    assert_eq!(password(&merged2, a).as_deref(), Some("edited-here"));
    assert_eq!(report2.warnings.len(), 1);
}

#[test]
fn moved_to_trash_untouched_elsewhere_goes_to_trash() {
    let (base, a, _) = base_db();
    let local = base.clone();
    let mut remote = base.clone();
    model::delete_entry(&mut remote, a).unwrap();
    let (merged, report) = merge(Some(&base), &local, &remote);
    assert!(model::entry_in_trash(&merged, a));
    assert!(report.warnings.is_empty());
    let merged = roundtrip(merged);
    assert!(model::entry_in_trash(&merged, a));
}

#[test]
fn both_sides_created_a_recycle_bin() {
    let (base, a, b) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    model::delete_entry(&mut local, a).unwrap();
    model::delete_entry(&mut remote, b).unwrap();
    let (merged, _) = merge(Some(&base), &local, &remote);
    assert!(model::entry_in_trash(&merged, a));
    assert!(model::entry_in_trash(&merged, b));
    let bin = model::trash_id(&merged).unwrap();
    assert_eq!(merged.entry_parent_id(a), Some(bin));
    assert_eq!(merged.entry_parent_id(b), Some(bin));
    let bins = merged.iter_all_groups().filter(|g| g.name == model::TRASH_NAME).count();
    assert_eq!(bins, 1);
}

#[test]
fn groups_created_renamed_and_moved() {
    let (base, a, _) = base_db();
    let mut base = base;
    let work = model::ensure_group_path(&mut base, "Work");
    let mut local = base.clone();
    let mut remote = base.clone();

    // remote: new group with a new entry, and renames Work
    let servers = model::ensure_group_path(&mut remote, "Work/Servers");
    let srv = model::add_entry(&mut remote, Some(servers), &data("Server", "s")).unwrap();
    {
        let mut g = remote.group_mut(work).unwrap();
        g.name = "Работа".into();
        g.times.last_modification = Some(t(500));
    }
    // local: moves A into Work
    {
        let mut e = local.entry_value(a).unwrap().clone();
        e.times.location_changed = Some(t(400));
        local.put_entry(e, work).unwrap();
    }
    let (merged, _) = merge(Some(&base), &local, &remote);
    let merged = roundtrip(merged);
    assert_eq!(merged.group_value(work).unwrap().name, "Работа");
    assert_eq!(merged.entry_parent_id(srv), Some(servers));
    assert_eq!(merged.group_parent_id(servers), Some(work));
    assert_eq!(merged.entry_parent_id(a), Some(work));
}

#[test]
fn group_deleted_there_with_entry_edited_here_is_kept() {
    let (mut base, _, _) = base_db();
    let work = model::ensure_group_path(&mut base, "Work");
    let x = model::add_entry(&mut base, Some(work), &data("X", "x0")).unwrap();
    set_times(&mut base, x, t(0));
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, x, "x-edited", t(100));
    // remote deletes the entry and the group for good
    remote.take_entry(x);
    remote.deleted_objects.insert(x.uuid(), Some(t(50)));
    assert!(remote.take_empty_group(work));
    remote.deleted_objects.insert(work.uuid(), Some(t(50)));

    let (merged, report) = merge(Some(&base), &local, &remote);
    assert_eq!(password(&merged, x).as_deref(), Some("x-edited"));
    assert_eq!(merged.entry_parent_id(x), Some(work));
    assert!(report
        .warnings
        .iter()
        .any(|w| matches!(w, MergeWarning::DeletedButEdited { .. })));

    // the other direction re-creates the group for the kept entry
    let (merged2, _) = merge(Some(&base), &remote, &local);
    assert_eq!(password(&merged2, x).as_deref(), Some("x-edited"));
    assert_eq!(merged2.entry_parent_id(x), Some(work));
}

#[test]
fn empty_group_deleted_there_is_deleted() {
    let (mut base, _, _) = base_db();
    let old = model::ensure_group_path(&mut base, "Old");
    let local = base.clone();
    let mut remote = base.clone();
    assert!(remote.take_empty_group(old));
    remote.deleted_objects.insert(old.uuid(), Some(t(10)));
    let (merged, _) = merge(Some(&base), &local, &remote);
    assert!(merged.group_value(old).is_none());
}

#[test]
fn without_common_ancestor_uses_timestamps_and_deleted_objects() {
    let (base, a, b) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "a-local", t(100));
    edit(&mut remote, a, "a-remote", t(200));
    // remote deleted b at t(300) after its last change → deleted
    remote.take_entry(b);
    remote.deleted_objects.insert(b.uuid(), Some(t(300)));
    let (merged, _) = merge(None, &local, &remote);
    assert_eq!(password(&merged, a).as_deref(), Some("a-remote"));
    assert!(history_passwords(&merged, a).contains(&"a-local".to_string()));
    assert!(merged.entry(b).is_none());

    // ... but if local changed b after the deletion time, it is kept
    let mut local2 = base.clone();
    edit(&mut local2, b, "b-late", t(400));
    let (merged2, report2) = merge(None, &local2, &remote);
    assert_eq!(password(&merged2, b).as_deref(), Some("b-late"));
    assert_eq!(report2.warnings.len(), 1);
}

#[test]
fn merging_identical_databases_changes_nothing() {
    let (base, a, b) = base_db();
    let mut local = base.clone();
    edit(&mut local, a, "x", t(10));
    let (merged, report) = merge(Some(&base), &local, &local);
    assert!(!report.changed_anything());
    for id in [a, b] {
        assert!(entry_content_eq(
            &merged,
            &merged.entry(id).unwrap(),
            &local,
            &local.entry(id).unwrap()
        ));
    }
    assert_eq!(history_passwords(&merged, a), history_passwords(&local, a));
    // fast-forward case: remote is ahead, local unchanged since base
    let (merged, report) = merge(Some(&base), &base, &local);
    assert_eq!(password(&merged, a).as_deref(), Some("x"));
    assert_eq!(report.conflicts, 0);
    assert_eq!(history_passwords(&merged, a), history_passwords(&local, a));
}

#[test]
fn attachment_added_remotely_to_existing_entry() {
    let (base, a, _) = base_db();
    let local = base.clone();
    let mut remote = base.clone();
    model::add_attachment(&mut remote, a, "recovery.txt", b"codes".to_vec()).unwrap();
    remote.entry_mut(a).unwrap().times.last_modification = Some(t(100));
    let (merged, _) = merge(Some(&base), &local, &remote);
    let merged = roundtrip(merged);
    assert_eq!(model::attachment_bytes(&merged, a, "recovery.txt").unwrap(), b"codes");
}

#[test]
fn merge_result_opens_in_keepass_format_and_is_stable() {
    let (base, a, _) = base_db();
    let mut local = base.clone();
    let mut remote = base.clone();
    edit(&mut local, a, "l", Times::now());
    edit(&mut remote, a, "r", Times::now() + Duration::seconds(5));
    let (merged, _) = merge(Some(&base), &local, &remote);
    let merged = roundtrip(merged);
    // merging the result with either side again changes nothing
    let (again, report) = merge(Some(&remote), &merged, &remote);
    assert!(!report.changed_anything(), "{report:?}");
    assert_eq!(password(&again, a), password(&merged, a));
}
