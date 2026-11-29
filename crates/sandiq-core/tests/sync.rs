//! Two "computers" (two Sandiq folders) synchronising through one bare git
//! repository. Covers acceptance criteria 3–6 of the spec.

use std::path::{Path, PathBuf};

use keepass::db::EntryId;
use tempfile::TempDir;
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    model::{self, EntryData},
    repo::Auth,
    store::{self, KdfParams},
    Error, MasterKey, SyncOutcome, Vault,
};

const PW: &str = "correct horse battery staple tavern";

struct World {
    _tmp: TempDir,
    remote: PathBuf,
    root: PathBuf,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("remote.git");
        git2::Repository::init_bare(&remote).unwrap();
        World {
            root: tmp.path().to_path_buf(),
            remote,
            _tmp: tmp,
        }
    }

    fn settings(&self, device: &str) -> Settings {
        Settings {
            device_name: device.into(),
            remote: Some(RemoteConfig {
                url: self.remote.to_string_lossy().to_string(),
                branch: "main".into(),
            }),
            ..Settings::default()
        }
    }

    fn paths(&self, device: &str) -> Paths {
        Paths::new(self.root.join(device))
    }

    /// Mac 1 creates the database and pushes it; Mac 2 clones it.
    fn two_macs(&self) -> (Vault, Vault) {
        let mut mac1 =
            Vault::create(self.paths("mac1"), self.settings("Mac 1"), PW, KdfParams::insecure_for_tests()).unwrap();
        add(&mut mac1, "GitHub", "gh-0");
        add(&mut mac1, "Google", "g-0");
        mac1.save().unwrap();
        assert!(matches!(mac1.sync(&Auth::none(), None).unwrap(), SyncOutcome::Pushed { .. }));
        let mac2 = Vault::clone_remote(self.paths("mac2"), self.settings("Mac 2"), &Auth::none(), PW).unwrap();
        (mac1, mac2)
    }
}

fn data(title: &str, password: &str) -> EntryData {
    let mut d = EntryData::default();
    d.title = title.into();
    d.username = "me".into();
    d.password = password.into();
    d
}

fn add(v: &mut Vault, title: &str, password: &str) -> EntryId {
    v.modify(|db| model::add_entry(db, None, &data(title, password))).unwrap()
}

fn find(v: &Vault, title: &str) -> EntryId {
    v.db()
        .iter_all_entries()
        .find(|e| e.get_title() == Some(title))
        .map(|e| e.id())
        .unwrap_or_else(|| panic!("no entry {title}"))
}

fn password_of(v: &Vault, title: &str) -> String {
    let id = find(v, title);
    v.db().entry(id).unwrap().get_password().unwrap().to_string()
}

fn set_password(v: &mut Vault, title: &str, password: &str) {
    let id = find(v, title);
    v.modify(|db| {
        let mut d = model::read_entry(&db.entry(id).unwrap());
        d.password = password.into();
        model::update_entry(db, id, &d)
    })
    .unwrap();
}

fn remote_head_message(remote: &Path) -> String {
    let r = git2::Repository::open_bare(remote).unwrap();
    let head = r.refname_to_id("refs/heads/main").unwrap();
    let msg = r.find_commit(head).unwrap().message().unwrap().to_string();
    msg
}

#[test]
fn change_on_mac1_appears_on_mac2() {
    let w = World::new();
    let (mut mac1, mut mac2) = w.two_macs();
    assert_eq!(password_of(&mac2, "GitHub"), "gh-0");

    set_password(&mut mac1, "GitHub", "gh-1");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();

    assert!(matches!(mac2.sync(&Auth::none(), None).unwrap(), SyncOutcome::Pulled));
    assert_eq!(password_of(&mac2, "GitHub"), "gh-1");
    // the file on disk on mac2 opens and has it too
    let on_disk = store::read_file(&mac2.paths().db_file(), &MasterKey::from_password(PW)).unwrap();
    assert_eq!(on_disk.num_entries(), 2);
    // commit messages carry only the device and the time
    let msg = remote_head_message(&w.remote);
    assert!(msg.starts_with("Mac 1 20"), "{msg}");
    assert!(!msg.contains("GitHub"));
}

#[test]
fn concurrent_edits_of_different_entries_both_survive() {
    let w = World::new();
    let (mut mac1, mut mac2) = w.two_macs();
    set_password(&mut mac1, "GitHub", "gh-mac1");
    mac1.save().unwrap();
    set_password(&mut mac2, "Google", "g-mac2");
    add(&mut mac2, "New on mac2", "n");
    mac2.save().unwrap();

    mac1.sync(&Auth::none(), None).unwrap();
    let outcome = mac2.sync(&Auth::none(), None).unwrap();
    assert!(matches!(outcome, SyncOutcome::Merged { .. }), "{outcome:?}");
    mac1.sync(&Auth::none(), None).unwrap();

    for v in [&mac1, &mac2] {
        assert_eq!(password_of(v, "GitHub"), "gh-mac1");
        assert_eq!(password_of(v, "Google"), "g-mac2");
        assert_eq!(password_of(v, "New on mac2"), "n");
    }
    // the merge commit has two parents
    let r = git2::Repository::open_bare(&w.remote).unwrap();
    let head = r.find_commit(r.refname_to_id("refs/heads/main").unwrap()).unwrap();
    assert_eq!(head.parent_count(), 2);
}

#[test]
fn concurrent_edits_of_same_entry_later_wins_other_in_history() {
    let w = World::new();
    let (mut mac1, mut mac2) = w.two_macs();
    set_password(&mut mac1, "GitHub", "earlier");
    mac1.save().unwrap();
    // make mac2's edit strictly later (KeePass times have 1 s resolution)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    set_password(&mut mac2, "GitHub", "later");
    mac2.save().unwrap();

    mac2.sync(&Auth::none(), None).unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    mac2.sync(&Auth::none(), None).unwrap();
    for v in [&mac1, &mac2] {
        assert_eq!(password_of(v, "GitHub"), "later");
        let id = find(v, "GitHub");
        let hist: Vec<String> = v.db().entry(id).unwrap().history.as_ref().unwrap().get_entries()
            .iter()
            .map(|e| e.get_password().unwrap().to_string())
            .collect();
        assert!(hist.contains(&"earlier".to_string()), "{hist:?}");
    }
}

#[test]
fn offline_changes_queue_up_and_go_out_later() {
    let w = World::new();
    let (mut mac1, mut mac2) = w.two_macs();
    // no network: point the remote at a closed local port
    let good = mac1.settings().remote.clone().unwrap();
    mac1.update_settings(|s| {
        s.remote = Some(RemoteConfig {
            url: "https://127.0.0.1:9/owner/vault.git".into(),
            branch: "main".into(),
        })
    })
    .unwrap();
    for i in 0..5 {
        add(&mut mac1, &format!("Offline {i}"), &format!("p{i}"));
        mac1.save().unwrap();
        let outcome = mac1.sync(&Auth::none(), None).unwrap();
        assert!(matches!(outcome, SyncOutcome::Offline { pending } if pending == i + 1), "{outcome:?}");
    }
    let status = mac1.status();
    assert!(status.offline);
    assert_eq!(status.pending, 5);
    assert_eq!(status.describe(chrono::Utc::now()), "Нет сети — 5 изменений ждут");

    // network is back
    mac1.update_settings(|s| s.remote = Some(good)).unwrap();
    assert!(matches!(mac1.sync(&Auth::none(), None).unwrap(), SyncOutcome::Pushed { commits: 5 }));
    assert_eq!(mac1.status().pending, 0);
    assert!(mac1.status().describe(chrono::Utc::now()).starts_with("Синхронизировано"));
    mac2.sync(&Auth::none(), None).unwrap();
    for i in 0..5 {
        assert_eq!(password_of(&mac2, &format!("Offline {i}")), format!("p{i}"));
    }
}

#[test]
fn interrupted_write_does_not_corrupt_or_get_pushed() {
    let w = World::new();
    let (mac1, _mac2) = w.two_macs();
    let paths = mac1.paths().clone();
    let pushed_before = git2::Repository::open_bare(&w.remote).unwrap().refname_to_id("refs/heads/main").unwrap();
    drop(mac1);

    // 1) killed while writing the temp file: a half file next to the real one
    let tmp = paths.repo_dir().join(".vault.kdbx.tmp-deadbeef0000");
    std::fs::write(&tmp, b"half written").unwrap();
    let mut v = Vault::unlock(paths.clone(), PW).unwrap();
    assert!(!tmp.exists());
    assert_eq!(v.db().num_entries(), 2);

    // 2) something wrote garbage straight into vault.kdbx (non-atomic writer)
    drop(v);
    std::fs::write(paths.db_file(), b"garbage").unwrap();
    v = Vault::unlock(paths.clone(), PW).unwrap();
    let warnings = v.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(v.db().num_entries(), 2);
    assert!(store::read_file(&paths.db_file(), &MasterKey::from_password(PW)).is_ok());
    v.sync(&Auth::none(), None).unwrap();
    let pushed_after = git2::Repository::open_bare(&w.remote).unwrap().refname_to_id("refs/heads/main").unwrap();
    assert_eq!(pushed_before, pushed_after, "nothing broken may be pushed");
    let aside: Vec<_> = std::fs::read_dir(&paths.home)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("vault.kdbx.unreadable-"))
        .collect();
    assert_eq!(aside.len(), 1);
}

#[test]
fn external_edit_by_keepassxc_is_picked_up() {
    let w = World::new();
    let (mac1, mut mac2) = w.two_macs();
    let paths = mac1.paths().clone();
    drop(mac1);
    // KeePassXC opens the same file and adds an entry (simulated with the library)
    let key = MasterKey::from_password(PW);
    let mut db = store::read_file(&paths.db_file(), &key).unwrap();
    model::add_entry(&mut db, None, &data("Added in KeePassXC", "kx")).unwrap();
    let mut bytes = Vec::new();
    db.save(&mut bytes, keepass::DatabaseKey::new().with_password(PW)).unwrap();
    std::fs::write(paths.db_file(), bytes).unwrap();

    let mut v = Vault::unlock(paths, PW).unwrap();
    assert_eq!(password_of(&v, "Added in KeePassXC"), "kx");
    v.sync(&Auth::none(), None).unwrap();
    mac2.sync(&Auth::none(), None).unwrap();
    assert_eq!(password_of(&mac2, "Added in KeePassXC"), "kx");
}

#[test]
fn app_and_cli_on_the_same_computer() {
    let w = World::new();
    let (mac1, _) = w.two_macs();
    let paths = mac1.paths().clone();
    drop(mac1);
    let mut app = Vault::unlock(paths.clone(), PW).unwrap();
    let mut cli = Vault::unlock(paths.clone(), PW).unwrap();
    add(&mut cli, "From CLI", "c");
    cli.save().unwrap();
    // the app has unsaved changes of its own
    add(&mut app, "From app", "a");
    let report = app.save().unwrap();
    assert!(report.is_some());
    assert_eq!(password_of(&app, "From CLI"), "c");
    assert_eq!(password_of(&app, "From app"), "a");
    // and the CLI sees the app's change on reload
    cli.reload().unwrap();
    assert_eq!(password_of(&cli, "From app"), "a");
}

#[test]
fn wrong_password_is_rejected_and_changes_nothing() {
    let w = World::new();
    let (mac1, _) = w.two_macs();
    let paths = mac1.paths().clone();
    drop(mac1);
    let before = std::fs::read(paths.db_file()).unwrap();
    assert!(matches!(Vault::unlock(paths.clone(), "wrong password here!!"), Err(Error::WrongKeyOrCorrupt)));
    assert_eq!(std::fs::read(paths.db_file()).unwrap(), before);
    let aside = std::fs::read_dir(&paths.home)
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| e.file_name().to_string_lossy().contains("unreadable"));
    assert!(!aside);
}

#[test]
fn master_password_changed_on_other_computer() {
    let w = World::new();
    let (mut mac1, mut mac2) = w.two_macs();
    let new_pw = "plank oxidize sushi rumble tavern";
    mac1.change_master_password(new_pw).unwrap();
    mac1.sync(&Auth::none(), None).unwrap();

    set_password(&mut mac2, "Google", "g-offline-edit");
    mac2.save().unwrap();
    assert!(matches!(mac2.sync(&Auth::none(), None), Err(Error::RemoteKeyMismatch)));
    assert!(mac2.status().last_error.is_some());
    let new_key = MasterKey::from_password(new_pw);
    mac2.sync(&Auth::none(), Some(&new_key)).unwrap();
    assert!(mac2.key().same_as(&new_key));
    assert_eq!(password_of(&mac2, "Google"), "g-offline-edit");
    // the merged file is encrypted with the new password
    assert!(store::read_file(&mac2.paths().db_file(), &new_key).is_ok());
    mac1.sync(&Auth::none(), None).unwrap();
    assert_eq!(password_of(&mac1, "Google"), "g-offline-edit");
}

#[test]
fn remote_created_on_github_with_readme() {
    let w = World::new();
    // someone initialised the repository with a README on github.com
    {
        let tmp = w.root.join("seed");
        let r = git2::Repository::init(&tmp).unwrap();
        std::fs::write(tmp.join("README.md"), "# vault\n").unwrap();
        let mut idx = r.index().unwrap();
        idx.add_path(Path::new("README.md")).unwrap();
        idx.write().unwrap();
        let tree = r.find_tree(idx.write_tree().unwrap()).unwrap();
        let sig = git2::Signature::now("x", "x@x").unwrap();
        r.commit(Some("refs/heads/main"), &sig, &sig, "init", &tree, &[]).unwrap();
        let mut remote = r.remote("origin", w.remote.to_str().unwrap()).unwrap();
        remote.push(&["refs/heads/main:refs/heads/main"], None).unwrap();
    }
    let mut mac1 =
        Vault::create(w.paths("mac1"), w.settings("Mac 1"), PW, KdfParams::insecure_for_tests()).unwrap();
    add(&mut mac1, "A", "a");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    let mac2 = Vault::clone_remote(w.paths("mac2"), w.settings("Mac 2"), &Auth::none(), PW).unwrap();
    assert_eq!(password_of(&mac2, "A"), "a");
    // the README created on github.com is kept in the repository
    let r = git2::Repository::open_bare(&w.remote).unwrap();
    let head = r.find_commit(r.refname_to_id("refs/heads/main").unwrap()).unwrap();
    let tree = head.tree().unwrap();
    assert!(tree.get_name("README.md").is_some());
    assert!(tree.get_name("vault.kdbx").is_some());
    assert!(tree.get_name(".gitattributes").is_some());
}

#[test]
fn clone_with_wrong_password_leaves_nothing_behind() {
    let w = World::new();
    let (_mac1, _) = w.two_macs();
    let paths = w.paths("mac3");
    assert!(Vault::clone_remote(paths.clone(), w.settings("Mac 3"), &Auth::none(), "nope nope nope nope").is_err());
    assert!(!paths.is_initialized());
    // and works with the right one
    Vault::clone_remote(paths, w.settings("Mac 3"), &Auth::none(), PW).unwrap();
}

#[test]
fn backup_copy_opens() {
    let w = World::new();
    let (mut mac1, _) = w.two_macs();
    assert!(mac1.backup_due());
    let usb = w.root.join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let copy = mac1.backup_to(&usb).unwrap();
    assert!(copy.starts_with(&usb));
    let db = store::read_file(&copy, &MasterKey::from_password(PW)).unwrap();
    assert_eq!(db.num_entries(), 2);
    assert!(!mac1.backup_due());
}

#[test]
fn weak_master_password_refused() {
    let w = World::new();
    assert!(matches!(
        Vault::create(w.paths("m"), w.settings("M"), "short", KdfParams::insecure_for_tests()),
        Err(Error::WeakPassword(_))
    ));
}
