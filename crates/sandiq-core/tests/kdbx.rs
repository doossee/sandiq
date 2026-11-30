use chrono::Duration;
use keepass::{db::Times, Database, DatabaseKey};
use sandiq_core::{
    model::{self, EntryData},
    store::{self, KdfParams},
    Error, MasterKey,
};

fn new_db() -> Database {
    Database::with_config(store::new_database_config(KdfParams::insecure_for_tests()))
}

fn data(title: &str, password: &str) -> EntryData {
    let mut d = EntryData::default();
    d.title = title.into();
    d.username = "user".into();
    d.password = password.into();
    d.urls = vec!["https://example.com".into(), "https://login.example.com".into()];
    d
}

#[test]
fn password_hash_opens_like_password() {
    let mut db = new_db();
    model::add_entry(&mut db, None, &data("A", "pw")).unwrap();
    // written with the plain password (as KeePassXC does) ...
    let mut bytes = Vec::new();
    db.save(&mut bytes, DatabaseKey::new().with_password("пароль мастер")).unwrap();
    // ... opens with our key
    let key = MasterKey::from_password("пароль мастер");
    let reopened = store::decrypt(&bytes, &key).unwrap();
    assert_eq!(reopened.num_entries(), 1);
    // and the other way round
    let mut db2 = reopened;
    let ours = store::encrypt(&mut db2, &key).unwrap();
    Database::parse(&ours, DatabaseKey::new().with_password("пароль мастер")).unwrap();
    // the exported component restores the same key
    let restored = MasterKey::from_component(&key.component_bytes()).unwrap();
    store::decrypt(&ours, &restored).unwrap();
}

#[test]
fn wrong_key_and_corruption() {
    let mut db = new_db();
    let key = MasterKey::from_password("right");
    let bytes = store::encrypt(&mut db, &key).unwrap();
    assert!(matches!(
        store::decrypt(&bytes, &MasterKey::from_password("wrong")),
        Err(Error::WrongKeyOrCorrupt)
    ));
    let mut broken = bytes.clone();
    let n = broken.len();
    broken[n - 10] ^= 0xff;
    assert!(store::decrypt(&broken, &key).is_err());
    assert!(store::decrypt(&bytes[..bytes.len() / 2], &key).is_err());
}

#[test]
fn atomic_write_roundtrip_and_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.kdbx");
    let key = MasterKey::from_password("k");
    let mut db = new_db();
    model::add_entry(&mut db, None, &data("A", "pw")).unwrap();
    let bytes = store::encrypt(&mut db, &key).unwrap();
    store::write_atomic(&path, &bytes).unwrap();
    store::write_atomic(&path, &bytes).unwrap();
    let back = store::read_file(&path, &key).unwrap();
    assert_eq!(back.num_entries(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // no temp files left behind
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["vault.kdbx".to_string()]);
}

#[test]
fn entry_fields_roundtrip() {
    let key = MasterKey::from_password("k");
    let mut db = new_db();
    let mut d = data("GitHub", "s3cret");
    d.notes = "заметка".into();
    d.tags = vec!["dev".into(), "work".into()];
    d.otp = "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub".into();
    d.fields = vec![
        model::CustomField {
            name: "Recovery codes".into(),
            value: "1111 2222".into(),
            protected: true,
        },
        model::CustomField {
            name: "Account id".into(),
            value: "42".into(),
            protected: false,
        },
    ];
    let id = model::add_entry(&mut db, None, &d).unwrap();
    model::add_attachment(&mut db, id, ".env", b"TOKEN=1\n".to_vec()).unwrap();
    let bytes = store::encrypt(&mut db, &key).unwrap();
    let back = store::decrypt(&bytes, &key).unwrap();
    let e = back.entry(id).unwrap();
    let read = model::read_entry(&e);
    assert_eq!(read.title, "GitHub");
    assert_eq!(read.password, "s3cret");
    assert_eq!(read.urls, d.urls);
    assert_eq!(read.notes, "заметка");
    assert_eq!(read.tags, d.tags);
    assert_eq!(read.otp, d.otp);
    assert_eq!(read.fields.len(), 2);
    assert!(read.fields.iter().any(|f| f.name == "Recovery codes" && f.protected));
    assert!(e.get("KP2A_URL_1").is_some());
    assert_eq!(model::attachment_bytes(&back, id, ".env").unwrap(), b"TOKEN=1\n");
    // reserved field names are refused
    let mut bad = d.clone();
    bad.fields.push(model::CustomField {
        name: "Password".into(),
        value: "x".into(),
        protected: false,
    });
    assert!(model::update_entry(&mut db, id, &bad).is_err());
}

#[test]
fn history_keeps_and_restores_old_password() {
    let key = MasterKey::from_password("k");
    let mut db = new_db();
    let id = model::add_entry(&mut db, None, &data("A", "first")).unwrap();
    model::add_attachment(&mut db, id, "old.key", b"OLD".to_vec()).unwrap();
    assert!(model::update_entry(&mut db, id, &data("A", "second")).unwrap());
    // unchanged update does nothing
    assert!(!model::update_entry(&mut db, id, &data("A", "second")).unwrap());
    model::remove_attachment(&mut db, id, "old.key").unwrap();
    let hist = model::history_of(&db, id).unwrap();
    assert_eq!(hist.len(), 3);

    let bytes = store::encrypt(&mut db, &key).unwrap();
    let mut db = store::decrypt(&bytes, &key).unwrap();
    // the oldest version had "first" and no attachment; the one with the attachment had "first" too
    let versions: Vec<EntryData> = (0..3).map(|i| model::history_version(&db, id, i).unwrap()).collect();
    assert!(versions.iter().any(|v| v.password == "first"));
    let with_att = (0..3)
        .find(|i| {
            let e = db.entry_value(id).unwrap();
            let v = &e.history.as_ref().unwrap().get_entries()[*i];
            v.attachment_ids().count() == 1 && v.get_password() == Some("first")
        })
        .expect("a version with the attachment");
    model::restore_history_version(&mut db, id, with_att).unwrap();
    let e = db.entry(id).unwrap();
    assert_eq!(e.get_password(), Some("first"));
    assert_eq!(model::attachment_bytes(&db, id, "old.key").unwrap(), b"OLD");
    assert_eq!(model::history_of(&db, id).unwrap().len(), 4);

    let bytes = store::encrypt(&mut db, &key).unwrap();
    let db = store::decrypt(&bytes, &key).unwrap();
    assert_eq!(model::attachment_bytes(&db, id, "old.key").unwrap(), b"OLD");
}

#[test]
fn history_is_trimmed() {
    let mut db = new_db();
    db.meta.history_max_items = Some(3);
    let id = model::add_entry(&mut db, None, &data("A", "0")).unwrap();
    for i in 1..10 {
        model::update_entry(&mut db, id, &data("A", &i.to_string())).unwrap();
    }
    let hist = model::history_of(&db, id).unwrap();
    assert_eq!(hist.len(), 3);
}

#[test]
fn trash_restore_and_purge() {
    let mut db = new_db();
    let work = model::ensure_group_path(&mut db, "Work/Servers");
    let id = model::add_entry(&mut db, Some(work), &data("A", "x")).unwrap();
    let keep = model::add_entry(&mut db, None, &data("B", "y")).unwrap();

    model::delete_entry(&mut db, id).unwrap();
    assert!(model::entry_in_trash(&db, id));
    assert!(model::list_entries(&db, false).iter().all(|s| s.title != "A"));
    model::restore_entry(&mut db, id).unwrap();
    assert_eq!(db.entry_parent_id(id), Some(work));

    model::delete_entry(&mut db, id).unwrap();
    // not old enough yet
    assert_eq!(model::purge_trash(&mut db, 30, Times::now()), 0);
    // 31 days later
    assert_eq!(model::purge_trash(&mut db, 30, Times::now() + Duration::days(31)), 1);
    assert!(db.entry(id).is_none());
    assert!(db.deleted_objects.contains_key(&id.uuid()));
    assert!(db.entry(keep).is_some());

    // deleting from the bin removes for good
    model::delete_entry(&mut db, keep).unwrap();
    model::delete_entry(&mut db, keep).unwrap();
    assert!(db.entry(keep).is_none());
    assert!(db.deleted_objects.contains_key(&keep.uuid()));
}

#[test]
fn entries_move_between_groups() {
    let mut db = new_db();
    let id = model::add_entry(&mut db, None, &data("Hetzner", "pw")).unwrap();
    model::move_entry(&mut db, id, " Work / Servers ").unwrap();
    let g = db.entry_parent_id(id).unwrap();
    assert_eq!(model::group_path(&db, g), vec!["Work", "Servers"]);
    // the same path again changes nothing; an empty path is the top level
    model::move_entry(&mut db, id, "Work/Servers").unwrap();
    assert_eq!(db.entry_parent_id(id), Some(g));
    model::move_entry(&mut db, id, "").unwrap();
    assert_eq!(db.entry_parent_id(id), Some(db.root_id()));
    // not from the recycle bin
    model::delete_entry(&mut db, id).unwrap();
    assert!(model::move_entry(&mut db, id, "Work").is_err());
}
