//! The copy for the phone: edits go both ways and neither side loses any.

#![allow(clippy::field_reassign_with_default)]

use std::path::{Path, PathBuf};

use keepass::{db::EntryId, Database};
use sandiq_core::{
    config::{Paths, Settings, State},
    model::{self, EntryData},
    phone,
    store::{self, KdfParams},
    MasterKey, Vault,
};

const PW: &str = "correct horse battery staple tavern";

struct World {
    tmp: tempfile::TempDir,
    mac: Vault,
}

impl World {
    /// A vault with GitHub and Google, and the phone's copy turned on.
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("icloud")).unwrap();
        let mut mac = Vault::create(
            Paths::new(tmp.path().join("mac")),
            Settings { device_name: "Mac".into(), ..Settings::default() },
            PW,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        for t in ["GitHub", "Google"] {
            mac.modify(|db| add(db, t, "0")).unwrap();
        }
        mac.save().unwrap();
        mac.set_phone_dir(Some(&tmp.path().join("icloud"))).unwrap();
        World { tmp, mac }
    }
    fn file(&self) -> PathBuf {
        self.tmp.path().join("icloud/Sandiq.kdbx")
    }
    fn mac_edit(&mut self, title: &str, pw: &str) {
        self.mac.modify(|db| set(db, title, pw)).unwrap();
        self.mac.save().unwrap();
    }
    fn sync(&mut self) -> phone::Outcome {
        self.mac.sync_phone().unwrap().unwrap()
    }
}

fn key() -> MasterKey {
    MasterKey::from_password(PW)
}

fn add(db: &mut Database, title: &str, pw: &str) -> sandiq_core::Result<EntryId> {
    let mut data = EntryData::default();
    data.title = title.into();
    data.password = pw.into();
    model::add_entry(db, None, &data)
}

fn id(db: &Database, title: &str) -> Option<EntryId> {
    db.iter_all_entries().find(|e| e.get_title() == Some(title)).map(|e| e.id())
}

fn set(db: &mut Database, title: &str, pw: &str) -> sandiq_core::Result<bool> {
    // KDBX keeps whole seconds: a later edit must have a later second
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let id = id(db, title).unwrap();
    let mut data = model::read_entry(db.entry_value(id).unwrap());
    data.password = pw.into();
    model::update_entry(db, id, &data)
}

fn pw(db: &Database, title: &str) -> Option<String> {
    id(db, title).map(|i| db.entry_value(i).unwrap().get_password().unwrap_or_default().to_string())
}

/// An app on the phone: opens the bytes, edits, saves.
fn edited(bytes: &[u8], f: impl FnOnce(&mut Database)) -> Vec<u8> {
    let mut db = store::decrypt(bytes, &key()).unwrap();
    f(&mut db);
    store::encrypt(&mut db, &key()).unwrap()
}

fn phone_edit(file: &Path, f: impl FnOnce(&mut Database)) {
    let bytes = std::fs::read(file).unwrap();
    std::fs::write(file, edited(&bytes, f)).unwrap();
}

fn on_phone(file: &Path) -> Database {
    store::read_file(file, &key()).unwrap()
}

#[test]
fn edits_go_both_ways() {
    let mut w = World::new();
    assert_eq!(pw(&on_phone(&w.file()), "GitHub").as_deref(), Some("0"));

    w.mac_edit("GitHub", "mac");
    let out = w.sync();
    assert!(out.written && !out.changed);
    assert_eq!(pw(&on_phone(&w.file()), "GitHub").as_deref(), Some("mac"));

    phone_edit(&w.file(), |db| {
        add(db, "From phone", "p").unwrap();
        set(db, "Google", "phone").unwrap();
    });
    assert!(w.sync().changed);
    assert_eq!(pw(w.mac.db(), "From phone").as_deref(), Some("p"));
    assert_eq!(pw(w.mac.db(), "Google").as_deref(), Some("phone"));
    assert_eq!(pw(w.mac.db(), "GitHub").as_deref(), Some("mac"));
    // saved, not only in memory
    let again = Vault::unlock(w.mac.paths().clone(), PW).unwrap();
    assert_eq!(pw(again.db(), "Google").as_deref(), Some("phone"));
}

#[test]
fn nothing_new_writes_nothing() {
    let mut w = World::new();
    phone_edit(&w.file(), |db| {
        add(db, "From phone", "p").unwrap();
    });
    let bytes = std::fs::read(w.file()).unwrap();
    let out = w.sync();
    assert!(out.changed && !out.written, "the phone's file already holds everything");
    let commits = w.mac.status().pending;
    assert_eq!(w.sync(), phone::Outcome::default());
    assert_eq!(std::fs::read(w.file()).unwrap(), bytes);
    assert_eq!(w.mac.status().pending, commits);
}

#[test]
fn edits_on_both_sides_at_once_are_kept() {
    let mut w = World::new();
    phone_edit(&w.file(), |db| {
        set(db, "Google", "phone").unwrap();
        set(db, "GitHub", "phone").unwrap();
    });
    w.mac_edit("GitHub", "mac, later");
    let out = w.sync();
    assert!(out.changed && out.written);
    let github = id(w.mac.db(), "GitHub").unwrap();
    for db in [w.mac.db(), &on_phone(&w.file())] {
        assert_eq!(pw(db, "Google").as_deref(), Some("phone"));
        assert_eq!(pw(db, "GitHub").as_deref(), Some("mac, later"));
        let older = model::history_of(db, github).unwrap();
        let kept = (0..older.len()).any(|i| model::history_version(db, github, i).unwrap().password == "phone");
        assert!(kept, "the losing password stays in the history");
    }
}

#[test]
fn deletions_go_both_ways() {
    let mut w = World::new();
    phone_edit(&w.file(), |db| {
        let i = id(db, "Google").unwrap();
        model::delete_entry(db, i).unwrap();
    });
    w.sync();
    assert!(model::entry_in_trash(w.mac.db(), id(w.mac.db(), "Google").unwrap()));
    w.mac.modify(|db| { let i = id(db, "GitHub").unwrap(); model::delete_entry(db, i) }).unwrap();
    w.mac.save().unwrap();
    w.sync();
    let db = on_phone(&w.file());
    assert!(model::entry_in_trash(&db, id(&db, "GitHub").unwrap()));
}

#[test]
fn an_old_copy_does_not_bring_old_passwords_back() {
    let mut w = World::new();
    let old = std::fs::read(w.file()).unwrap();
    w.mac_edit("GitHub", "new");
    w.sync();
    // a phone that was offline adds an entry to the old version, and it wins in iCloud
    std::fs::write(w.file(), edited(&old, |db| { add(db, "Offline", "o").unwrap(); })).unwrap();
    w.sync();
    for db in [w.mac.db(), &on_phone(&w.file())] {
        assert_eq!(pw(db, "GitHub").as_deref(), Some("new"));
        assert_eq!(pw(db, "Offline").as_deref(), Some("o"));
    }
}

#[test]
fn icloud_conflict_versions_are_merged() {
    let mut w = World::new();
    let old = std::fs::read(w.file()).unwrap();
    w.mac_edit("GitHub", "new");
    w.sync();
    // iPhone and iPad both edited the same version; iCloud set theirs aside
    let iphone = w.tmp.path().join("iphone");
    let ipad = w.tmp.path().join("ipad");
    let junk = w.tmp.path().join("junk");
    std::fs::write(&iphone, edited(&old, |db| { set(db, "Google", "iphone").unwrap(); })).unwrap();
    std::fs::write(&ipad, edited(&old, |db| { add(db, "iPad", "i").unwrap(); })).unwrap();
    std::fs::write(&junk, b"not a database").unwrap();
    let paths = w.mac.paths().clone();
    let file = w.file();
    let all = [iphone.clone(), ipad.clone()];
    let out = phone::sync(&paths, &file, &all, |f| w.mac.phone_integrate(f)).unwrap();
    assert_eq!(out.absorbed, all);
    for db in [w.mac.db(), &on_phone(&file)] {
        assert_eq!(pw(db, "GitHub").as_deref(), Some("new"));
        assert_eq!(pw(db, "Google").as_deref(), Some("iphone"));
        assert_eq!(pw(db, "iPad").as_deref(), Some("i"));
    }
    // one that does not open is reported, never dropped silently
    assert!(phone::sync(&paths, &file, &[junk], |f| w.mac.phone_integrate(f)).is_err());
    assert!(State::load(&paths).phone_error.is_some());
}

#[test]
fn a_write_from_the_phone_during_the_run_is_not_overwritten() {
    let mut w = World::new();
    w.mac_edit("GitHub", "mac");
    let (paths, file) = (w.mac.paths().clone(), w.file());
    let mut first = true;
    phone::sync(&paths, &file, &[], |f| {
        let plan = w.mac.phone_integrate(f);
        if std::mem::take(&mut first) {
            phone_edit(&file, |db| { add(db, "Just now", "j").unwrap(); });
        }
        plan
    })
    .unwrap();
    for db in [w.mac.db(), &on_phone(&file)] {
        assert_eq!(pw(db, "Just now").as_deref(), Some("j"));
        assert_eq!(pw(db, "GitHub").as_deref(), Some("mac"));
    }
}

#[test]
fn a_file_that_is_not_ours_is_left_alone() {
    let mut w = World::new();
    // another password
    let mut db = w.mac.db().clone();
    let foreign = store::encrypt(&mut db, &MasterKey::from_password("another long password here")).unwrap();
    std::fs::write(w.file(), &foreign).unwrap();
    w.mac_edit("GitHub", "mac");
    assert!(w.mac.sync_phone().is_err());
    assert_eq!(std::fs::read(w.file()).unwrap(), foreign);
    // another database under the same name, when turning the copy on
    let dir = w.tmp.path().join("other");
    std::fs::create_dir(&dir).unwrap();
    let mut other = Vault::create(Paths::new(w.tmp.path().join("v2")), Settings::default(), PW, KdfParams::insecure_for_tests()).unwrap();
    other.set_phone_dir(Some(&dir)).unwrap();
    let theirs = std::fs::read(dir.join("Sandiq.kdbx")).unwrap();
    assert!(w.mac.set_phone_dir(Some(&dir)).is_err());
    assert_eq!(w.mac.settings().phone_file.as_deref(), Some(w.file().as_path()));
    assert_eq!(std::fs::read(dir.join("Sandiq.kdbx")).unwrap(), theirs);
}

#[test]
fn a_new_master_password_reaches_the_phone() {
    let mut w = World::new();
    let new = "violet anchor pepper window lantern";
    w.mac.change_master_password(new).unwrap();
    assert!(w.sync().written);
    let db = store::read_file(&w.file(), &MasterKey::from_password(new)).unwrap();
    assert_eq!(pw(&db, "GitHub").as_deref(), Some("0"));
}

#[test]
fn off_and_missing_folder() {
    let mut w = World::new();
    std::fs::remove_file(w.file()).unwrap();
    assert!(w.sync().written, "a file deleted on the phone comes back");
    std::fs::rename(w.tmp.path().join("icloud"), w.tmp.path().join("gone")).unwrap();
    assert!(w.mac.sync_phone().is_err(), "the folder is not made up");
    w.mac.set_phone_dir(None).unwrap();
    assert_eq!(w.mac.sync_phone().unwrap(), None);
    assert!(w.tmp.path().join("gone/Sandiq.kdbx").exists());
}
