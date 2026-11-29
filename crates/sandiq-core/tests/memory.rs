//! Acceptance criterion 8: after locking, the key is not in memory.
//!
//! Scans this process's readable memory (Linux, /proc/self/mem) for the master
//! password, its SHA-256 (the stored key component) and the composite key.
//! The patterns are kept XOR-masked so the scan itself never puts them in memory.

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
                eprintln!("found {} in {range} {perms} {path}", p.name);
                if !found.contains(&p.name) {
                    found.push(p.name);
                }
            }
        }
        buf.zeroize();
    }
    found
}

#[inline(never)]
fn make_patterns(password: &str) -> Vec<Masked> {
    let component = Sha256::digest(password.as_bytes()).to_vec();
    let composite = Sha256::digest(&component).to_vec();
    vec![
        Masked::new("master password", password.as_bytes().to_vec()),
        Masked::new("password hash (key component)", component),
        Masked::new("composite key", composite),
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
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("v"));
    let mut password = generator::generate_passphrase(&PassphraseSpec {
        words: 6,
        ..Default::default()
    })
    .unwrap();

    let patterns = make_patterns(&password);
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
        d.title = "x".into();
        d.password = "entry secret".into();
        vault.modify(|db| model::add_entry(db, None, &d)).unwrap();
        vault.save().unwrap();
    }
    {
        let mut vault = Vault::unlock(paths.clone(), &password).unwrap();
        vault.modify(|db| model::add_entry(db, None, &EntryData::default())).unwrap();
        vault.save().unwrap();
        // locking = dropping the vault
    }
    password.zeroize();
    drop(password);

    let found = scan(&patterns);
    assert!(found.is_empty(), "still in memory after lock: {found:?}");
}
