//! Acceptance criterion 8: after locking, neither the key nor decrypted vault
//! contents are left in memory.
//!
//! Scans this process's writable memory (Linux, /proc/self/mem) for the master
//! password, its SHA-256 (the stored key component), the composite key and
//! decrypted entry data. The patterns are kept XOR-masked so the scan itself
//! never puts them in memory. Like the apps, the test runs on the zero-on-free
//! allocator, so freed buffers are scrubbed.

#![cfg(target_os = "linux")]

use std::{
    fs::File,
    io::{BufRead, BufReader},
    os::unix::fs::FileExt,
};

use sha2::{Digest, Sha256};
use sandiq_core::{
    config::{Paths, Settings},
    generator::{self, PassphraseSpec},
    model::{self, EntryData},
    store::KdfParams,
    Vault,
};
use zeroize::Zeroize;

#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

/// The tests run one at a time. The scan copies each memory region into a
/// buffer: run side by side, one test's scan would copy the other's stack —
/// with its key on it, mid-derivation — and the other could then find its own
/// key in that buffer (seen once in CI). Apps never copy their memory like this.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Masked {
    name: &'static str,
    mask: Vec<u8>,
    masked: Vec<u8>,
}

impl Masked {
    fn new(name: &'static str, mut plain: Vec<u8>) -> Masked {
        let mut mask = vec![0u8; plain.len()];
        getrandom::fill(&mut mask).unwrap();
        let masked = plain.iter().zip(&mask).map(|(a, b)| a ^ b).collect();
        plain.zeroize();
        Masked { name, mask, masked }
    }

    fn found_in(&self, hay: &[u8]) -> bool {
        let n = self.masked.len();
        if hay.len() < n {
            return false;
        }
        let first = self.masked[0] ^ self.mask[0];
        let mut i = 0;
        while i + n <= hay.len() {
            if hay[i] == first && (1..n).all(|k| hay[i + k] ^ self.mask[k] == self.masked[k]) {
                return true;
            }
            i += 1;
        }
        false
    }
}

fn scan(patterns: &[Masked]) -> Vec<&'static str> {
    // to tell this thread's stack from other memory in a report
    let here = &patterns as *const _ as u64;
    let maps = BufReader::new(File::open("/proc/self/maps").unwrap());
    let mem = File::open("/proc/self/mem").unwrap();
    let mut found = Vec::new();
    for line in maps.lines() {
        let line = line.unwrap();
        let mut parts = line.split_whitespace();
        let range = parts.next().unwrap();
        let perms = parts.next().unwrap();
        let path = line.split_whitespace().nth(5).unwrap_or("");
        // writable memory only: heap, stacks, anonymous mappings
        if !perms.starts_with("rw") || path.starts_with("[v") {
            continue;
        }
        let (a, b) = range.split_once('-').unwrap();
        let start = u64::from_str_radix(a, 16).unwrap();
        let end = u64::from_str_radix(b, 16).unwrap();
        let mut buf = vec![0u8; (end - start) as usize];
        if mem.read_exact_at(&mut buf, start).is_err() {
            continue;
        }
        for p in patterns {
            if p.found_in(&buf) {
                let whose = if (start..end).contains(&here) { " (this thread's stack)" } else { "" };
                eprintln!("found {} in {range} {perms} {path}{whose}", p.name);
                if !found.contains(&p.name) {
                    found.push(p.name);
                }
            }
        }
        buf.zeroize();
    }
    found
}

/// Decrypted contents put into the vault. Built from random bytes so no copy
/// of them exists in the test binary itself.
struct Secrets {
    title: String,
    entry_password: String,
    notes: String,
    totp_secret: String,
    attachment: Vec<u8>,
}

fn random_word(len: usize) -> String {
    let mut b = vec![0u8; len];
    getrandom::fill(&mut b).unwrap();
    let s = b.iter().map(|x| (b'a' + x % 26) as char).collect();
    b.zeroize();
    s
}

fn random_base32(len: usize) -> String {
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut b = vec![0u8; len];
    getrandom::fill(&mut b).unwrap();
    let s = b.iter().map(|x| ALPHA[(*x as usize) % 32] as char).collect();
    b.zeroize();
    s
}

impl Secrets {
    fn new() -> Secrets {
        Secrets {
            title: format!("Title{}", random_word(16)),
            entry_password: format!("pw{}", random_word(20)),
            notes: format!("note{}", random_word(24)),
            totp_secret: random_base32(32),
            attachment: format!("attach{}", random_word(24)).into_bytes(),
        }
    }
}

#[inline(never)]
fn make_patterns(password: &str, s: &Secrets) -> Vec<Masked> {
    let component = Sha256::digest(password.as_bytes()).to_vec();
    let composite = Sha256::digest(&component).to_vec();
    vec![
        Masked::new("master password", password.as_bytes().to_vec()),
        Masked::new("password hash (key component)", component),
        Masked::new("composite key", composite),
        Masked::new("entry title", s.title.as_bytes().to_vec()),
        Masked::new("entry password", s.entry_password.as_bytes().to_vec()),
        Masked::new("entry notes", s.notes.as_bytes().to_vec()),
        Masked::new("TOTP secret", s.totp_secret.as_bytes().to_vec()),
        Masked::new("attachment", s.attachment.clone()),
        // the decrypted inner XML of a KDBX file
        Masked::new("inner XML", b"<KeePassFile>".to_vec()),
    ]
}

#[test]
fn key_is_gone_after_lock() {
    run(KdfParams::insecure_for_tests());
}

/// Same with the real Argon2id parameters (64 MiB, several threads).
#[test]
fn key_is_gone_after_lock_with_real_kdf() {
    run(KdfParams::default());
}

fn run(kdf: KdfParams) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("v"));
    let mut password = generator::generate_passphrase(&PassphraseSpec {
        words: 6,
        ..Default::default()
    })
    .unwrap();

    let mut secrets = Secrets::new();
    let patterns = make_patterns(&password, &secrets);
    sandiq_core::wipe::scrub_stack();

    {
        let mut vault = Vault::create(
            paths.clone(),
            Settings::default(),
            &password,
            kdf,
        )
        .unwrap();
        let mut d = EntryData::default();
        d.title = secrets.title.clone();
        d.password = secrets.entry_password.clone();
        d.notes = secrets.notes.clone();
        d.otp = format!("otpauth://totp/x?secret={}", secrets.totp_secret);
        let id = vault.modify(|db| model::add_entry(db, None, &d)).unwrap();
        let blob = std::mem::take(&mut secrets.attachment);
        vault
            .modify(|db| model::add_attachment(db, id, "file.txt", blob))
            .unwrap();
        vault.save().unwrap();
    }
    {
        let mut vault = Vault::unlock(paths.clone(), &password).unwrap();
        // exercise the read paths the apps use: list, read, TOTP, attachment
        let list = model::list_entries(vault.db(), false);
        let id = list.iter().find(|e| e.title == secrets.title).unwrap().id.clone();
        let id = model::parse_entry_id(&id).unwrap();
        let entry = vault.db().entry(id).unwrap();
        let data = model::read_entry(&entry);
        assert_eq!(data.password, secrets.entry_password);
        let code = sandiq_core::totp::totp_of(&entry).unwrap().code_now();
        assert!(!code.code.is_empty());
        drop(code);
        let bytes = model::attachment_bytes(vault.db(), id, "file.txt").unwrap();
        assert!(bytes.starts_with(b"attach"));
        drop((list, data, bytes));
        vault.modify(|db| model::add_entry(db, None, &EntryData::default())).unwrap();
        vault.save().unwrap();
        // locking = dropping the vault
    }
    password.zeroize();
    drop(password);
    secrets.title.zeroize();
    secrets.entry_password.zeroize();
    secrets.notes.zeroize();
    secrets.totp_secret.zeroize();
    drop(secrets);
    sandiq_core::wipe::scrub_stack();

    let found = scan(&patterns);
    assert!(found.is_empty(), "still in memory after lock: {found:?}");
}
