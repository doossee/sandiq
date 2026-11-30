//! Security audit M4 / M1: what Sandiq writes and what it accepts from a remote.
//! A separate test binary: it must never call `KdfParams::insecure_for_tests`,
//! which switches the KDF floor off for the whole process.

use sandiq_core::{
    keepass::Database,
    store::{self, KdfParams, MIN_ITERATIONS, MIN_MEMORY},
    Error, MasterKey,
};

/// A file that arrived with weak Argon2 parameters (an import, another
/// client) is written back with at least Sandiq's minimum.
#[test]
fn weak_kdf_is_raised_on_save() {
    let weak = KdfParams {
        iterations: 1,
        memory_bytes: 1024 * 1024,
        parallelism: 1,
    };
    let mut db = Database::with_config(store::new_database_config(weak));
    let key = MasterKey::from_password("correct horse battery staple tavern");
    let bytes = store::encrypt(&mut db, &key).unwrap();
    let back = store::decrypt(&bytes, &key).unwrap();
    let p = KdfParams::from_config(&back.config).expect("Argon2id");
    assert!(p.iterations >= MIN_ITERATIONS, "iterations {}", p.iterations);
    assert!(p.memory_bytes >= MIN_MEMORY, "memory {}", p.memory_bytes);
}

/// Sync opens only KDBX 4: KeePass 1 files authenticate with a 16-bit check,
/// KDBX 3 is older; both only through an import the person starts.
#[test]
fn sync_refuses_files_that_are_not_kdbx4() {
    let key = MasterKey::from_password("correct horse battery staple tavern");
    let sig1 = 0x9AA2_D903u32.to_le_bytes();
    for (sig2, major) in [(0xB54B_FB65u32, 1u16), (0xB54B_FB67, 3)] {
        let mut file = Vec::new();
        file.extend_from_slice(&sig1);
        file.extend_from_slice(&sig2.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&major.to_le_bytes());
        file.extend_from_slice(&[0u8; 256]);
        match store::decrypt(&file, &key) {
            Err(Error::Corrupt(msg)) => assert!(msg.contains("KDBX 4"), "{msg}"),
            other => panic!("version {major}: expected a refusal, got {:?}", other.map(|_| ())),
        }
    }
}
