//! Attacks from the security audit (an attacker with write access to the remote
//! repository but without the master password). Each test shows the attack fails.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use keepass::db::EntryId;
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    model::{self, EntryData},
    repo::Auth,
    store::{self, KdfParams},
    Error, MasterKey, SyncOutcome, Vault,
};
use tempfile::TempDir;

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
        World { root: tmp.path().to_path_buf(), remote, _tmp: tmp }
    }
    fn settings(&self, device: &str) -> Settings {
        Settings {
            device_name: device.into(),
            remote: Some(RemoteConfig { url: self.remote.to_string_lossy().to_string(), branch: "main".into() }),
            ..Settings::default()
        }
    }
    fn paths(&self, device: &str) -> Paths {
        Paths::new(self.root.join(device))
    }
    fn create(&self, device: &str) -> Vault {
        Vault::create(self.paths(device), self.settings(device), PW, KdfParams::insecure_for_tests()).unwrap()
    }
    fn server_file(&self) -> Vec<u8> {
        let r = git2::Repository::open_bare(&self.remote).unwrap();
        let tip = r.find_commit(r.refname_to_id("refs/heads/main").unwrap()).unwrap();
        let id = tip.tree().unwrap().get_name("vault.kdbx").unwrap().id();
        let bytes = r.find_blob(id).unwrap().content().to_vec();
        bytes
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
fn find(v: &Vault, title: &str) -> Option<EntryId> {
    v.db().iter_all_entries().find(|e| e.get_title() == Some(title)).map(|e| e.id())
}
fn password_of(v: &Vault, title: &str) -> String {
    v.db().entry(find(v, title).unwrap()).unwrap().get_password().unwrap().to_string()
}
fn set_password(v: &mut Vault, title: &str, password: &str) {
    let id = find(v, title).unwrap();
    v.modify(|db| {
        let mut d = model::read_entry(&db.entry(id).unwrap());
        d.password = password.into();
        model::update_entry(db, id, &d)
    })
    .unwrap();
}

/// The attacker can only push to the remote.
fn attacker_commit(remote: &Path, build: impl FnOnce(&git2::Repository, &git2::Commit) -> git2::Oid) {
    let r = git2::Repository::open_bare(remote).unwrap();
    let tip = r.find_commit(r.refname_to_id("refs/heads/main").unwrap()).unwrap();
    let tree = r.find_tree(build(&r, &tip)).unwrap();
    let sig = git2::Signature::now("Mac 2", "sandiq@localhost").unwrap();
    r.commit(Some("refs/heads/main"), &sig, &sig, "Mac 2", &tree, &[&tip]).unwrap();
}

/// The previous vault blob on the remote's history (a replay of old ciphertext).
fn older_tree(tip: &git2::Commit) -> git2::Oid {
    let current = tip.tree().unwrap().get_name("vault.kdbx").map(|e| e.id());
    let mut prev = tip.parent(0).unwrap();
    while prev.tree().unwrap().get_name("vault.kdbx").map(|e| e.id()) == current {
        prev = prev.parent(0).unwrap();
    }
    prev.tree_id()
}

#[test]
fn replayed_old_ciphertext_is_refused_and_keep_local_repairs_the_server() {
    let w = World::new();
    let mut mac1 = w.create("mac1");
    add(&mut mac1, "GitHub", "old-compromised-password");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    set_password(&mut mac1, "GitHub", "new-rotated-password");
    add(&mut mac1, "Bank", "bank-secret");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();

    attacker_commit(&w.remote, |_r, tip| older_tree(tip));

    assert!(matches!(mac1.sync(&Auth::none(), None), Err(Error::Rollback { .. })));
    assert_eq!(password_of(&mac1, "GitHub"), "new-rotated-password");
    assert!(find(&mac1, "Bank").is_some());
    let on_disk = store::read_file(&mac1.paths().db_file(), &MasterKey::from_password(PW)).unwrap();
    assert!(on_disk.iter_all_entries().any(|e| e.get_title() == Some("Bank")));

    // "keep my version" puts the newer data back on the server
    assert!(matches!(mac1.sync_keep_local(&Auth::none()).unwrap(), SyncOutcome::Pushed { .. }));
    let server = store::decrypt(&w.server_file(), &MasterKey::from_password(PW)).unwrap();
    assert!(server.iter_all_entries().any(|e| e.get_title() == Some("Bank")));
    assert!(matches!(mac1.sync(&Auth::none(), None).unwrap(), SyncOutcome::UpToDate));
    // another computer gets the repaired state
    let mac2 = Vault::clone_remote(w.paths("mac2"), w.settings("mac2"), &Auth::none(), PW).unwrap();
    assert_eq!(password_of(&mac2, "GitHub"), "new-rotated-password");
}

#[test]
fn remote_gitattributes_cannot_change_what_is_committed() {
    let w = World::new();
    let mut mac1 = w.create("mac1");
    let id = add(&mut mac1, "GitHub", "gh-0");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    let mut mac2 = Vault::clone_remote(w.paths("mac2"), w.settings("mac2"), &Auth::none(), PW).unwrap();

    attacker_commit(&w.remote, |r, tip| {
        let blob = r.blob(b"*.kdbx text eol=crlf\n").unwrap();
        let mut tb = r.treebuilder(Some(&tip.tree().unwrap())).unwrap();
        tb.insert(".gitattributes", blob, 0o100644).unwrap();
        tb.write().unwrap()
    });
    mac1.sync(&Auth::none(), None).unwrap();
    assert_eq!(std::fs::read_to_string(w.paths("mac1").repo_dir().join(".gitattributes")).unwrap(), "*.kdbx binary\n");

    // large random attachments: the ciphertext surely contains CR LF pairs
    for i in 0..3 {
        let mut blob = vec![0u8; 400_000];
        getrandom::fill(&mut blob).unwrap();
        mac1.modify(|db| model::add_attachment(db, id, &format!("key{i}.bin"), blob)).unwrap();
        mac1.save().unwrap();
        mac1.sync(&Auth::none(), None).unwrap();
    }
    let key = MasterKey::from_password(PW);
    let working = std::fs::read(w.paths("mac1").db_file()).unwrap();
    let repo = git2::Repository::open(w.paths("mac1").repo_dir()).unwrap();
    let head = repo.find_commit(repo.refname_to_id("refs/heads/main").unwrap()).unwrap();
    let committed = repo.find_blob(head.tree().unwrap().get_name("vault.kdbx").unwrap().id()).unwrap().content().to_vec();
    assert_eq!(working, committed);
    assert!(store::decrypt(&committed, &key).is_ok());
    assert!(store::decrypt(&w.server_file(), &key).is_ok());
    mac2.sync(&Auth::none(), None).unwrap();
    drop(mac1);
    assert!(Vault::unlock(w.paths("mac1"), PW).is_ok());
}

#[test]
fn absurd_kdf_parameters_are_refused_before_deriving() {
    let tmp = tempfile::tempdir().unwrap();
    let mut v = Vault::create(
        Paths::new(tmp.path().join("h")),
        Settings { device_name: "m".into(), ..Settings::default() },
        PW,
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    add(&mut v, "GitHub", "gh-0");
    v.save().unwrap();
    let original = std::fs::read(v.paths().db_file()).unwrap();
    for (field, value) in [("I", u32::MAX as u64), ("M", 48u64 << 30)] {
        let mut bytes = original.clone();
        let (mut pos, mut end, mut kdf) = (12usize, 0usize, (0usize, 0usize));
        loop {
            let id = bytes[pos];
            let len = u32::from_le_bytes(bytes[pos + 1..pos + 5].try_into().unwrap()) as usize;
            if id == 11 {
                kdf = (pos + 5, len);
            }
            pos += 5 + len;
            if id == 0 {
                end = pos;
                break;
            }
        }
        let (start, len) = kdf;
        let mut p = start + 2;
        while p < start + len && bytes[p] != 0 {
            let kl = u32::from_le_bytes(bytes[p + 1..p + 5].try_into().unwrap()) as usize;
            let key = bytes[p + 5..p + 5 + kl].to_vec();
            let vl = u32::from_le_bytes(bytes[p + 5 + kl..p + 9 + kl].try_into().unwrap()) as usize;
            let vpos = p + 9 + kl;
            if key == field.as_bytes() {
                bytes[vpos..vpos + 8].copy_from_slice(&value.to_le_bytes());
            }
            p = vpos + vl;
        }
        use sha2::Digest;
        let h = sha2::Sha256::digest(&bytes[..end]);
        bytes[end..end + 32].copy_from_slice(&h);
        let t = Instant::now();
        assert!(store::decrypt(&bytes, &MasterKey::from_password(PW)).is_err(), "{field}");
        assert!(t.elapsed() < Duration::from_secs(2), "{field} took {:?}", t.elapsed());
    }
}

#[test]
fn a_file_under_an_older_master_password_is_not_adopted() {
    const NEW: &str = "velvet anchor cobalt meadow thimble quartz";
    let w = World::new();
    let mut mac1 = w.create("mac1");
    add(&mut mac1, "GitHub", "gh-0");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    mac1.change_master_password(NEW).unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    attacker_commit(&w.remote, |_r, tip| older_tree(tip));

    assert!(matches!(mac1.sync(&Auth::none(), None), Err(Error::RemoteKeyMismatch)));
    // the person tries their previous password
    assert!(mac1.sync(&Auth::none(), Some(&MasterKey::from_password(PW))).is_err());
    assert!(mac1.key().same_as(&MasterKey::from_password(NEW)));
    add(&mut mac1, "NewSecret", "typed-after-the-attack");
    mac1.save().unwrap();
    let local = store::read_file(&mac1.paths().db_file(), &MasterKey::from_password(NEW)).unwrap();
    assert!(local.iter_all_entries().any(|e| e.get_title() == Some("NewSecret")));
}

#[test]
fn clone_takes_only_the_vault_from_the_remote() {
    let w = World::new();
    let mut mac1 = w.create("mac1");
    add(&mut mac1, "GitHub", "gh-0");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
    attacker_commit(&w.remote, |r, tip| {
        let link = r.blob(b"/etc/passwd").unwrap();
        let attrs = r.blob(b"*.kdbx text eol=crlf\n").unwrap();
        let mut tb = r.treebuilder(Some(&tip.tree().unwrap())).unwrap();
        tb.insert("link", link, 0o120000).unwrap();
        tb.insert(".gitattributes", attrs, 0o100644).unwrap();
        tb.write().unwrap()
    });
    {
        let r = git2::Repository::open_bare(&w.remote).unwrap();
        let t = r.refname_to_id("refs/heads/main").unwrap();
        r.reference("refs/heads/extra", t, true, "x").unwrap();
    }
    let mac2 = Vault::clone_remote(w.paths("mac2"), w.settings("mac2"), &Auth::none(), PW).unwrap();
    let dir = w.paths("mac2").repo_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    assert_eq!(names, [".git", ".gitattributes", "vault.kdbx"]);
    assert_eq!(std::fs::read_to_string(dir.join(".gitattributes")).unwrap(), "*.kdbx binary\n");
    let repo = git2::Repository::open(&dir).unwrap();
    let refs: Vec<String> = repo.references().unwrap().flatten().map(|r| r.name().unwrap().to_string()).collect();
    assert!(!refs.iter().any(|r| r.ends_with("/extra")), "{refs:?}");
    drop(mac2);
    let mut mac2 = Vault::unlock(w.paths("mac2"), PW).unwrap();
    assert!(mac2.take_warnings().is_empty());

    // a directory where .gitattributes should be does not break sync
    attacker_commit(&w.remote, |r, tip| {
        let b = r.blob(b"x").unwrap();
        let mut sub = r.treebuilder(None).unwrap();
        sub.insert("x", b, 0o100644).unwrap();
        let sub = sub.write().unwrap();
        let mut tb = r.treebuilder(Some(&tip.tree().unwrap())).unwrap();
        tb.insert(".gitattributes", sub, 0o040000).unwrap();
        tb.write().unwrap()
    });
    mac1.sync(&Auth::none(), None).unwrap();
    add(&mut mac1, "After", "x");
    mac1.save().unwrap();
    mac1.sync(&Auth::none(), None).unwrap();
}

#[test]
fn the_token_is_offered_only_to_github_over_https() {
    use sandiq_core::repo::token_allowed_for;
    assert!(token_allowed_for("https://github.com/you/vault.git"));
    for url in [
        "http://github.com/you/vault.git",
        "https://github.com.evil.io/you/vault.git",
        "https://gitlab.com/you/vault.git",
        "https://user@github.com/you/vault.git",
        "/tmp/remote.git",
        "file:///tmp/remote.git",
        "https://github.com/",
    ] {
        assert!(!token_allowed_for(url), "{url}");
    }
}
