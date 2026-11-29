# Sandiq patches to keepass 0.17.0

This directory is keepass-rs 0.17.0 as published on crates.io
(https://crates.io/crates/keepass/0.17.0, MIT license, see LICENSE), with the
changes below. Nothing in the encryption algorithms, KDF parameters or the file
format was changed; KeePassXC opens the files Sandiq writes (see the CLI tests).

1. **Moving entries between databases** — `src/db/types/sandiq_ext.rs` (new) and
   one line in `src/db/types/mod.rs`. Public helpers to copy entries and groups
   from one database into another together with their attachments and custom
   icons (`import_entry_from`, `put_entry`, `take_entry`, `import_group_from`,
   `put_group`, `rebuild_references`, ...). Sandiq's record-level merge needs
   them. Upstream only has this inside its experimental `_merge` feature, which
   copies attachment IDs between databases without the attachment data.

2. **Raw key component** — `src/key/mod.rs`: `DatabaseKey::with_raw_component`,
   a 32-byte key component used as is. Sandiq keeps `SHA-256(master password)`
   (what KeePass derives from a password anyway) instead of the password.

3. **Wiping key material** — `src/format/kdbx4/parse.rs`, `dump.rs`,
   `src/crypt/kdf.rs`: key elements, composite key, transformed key, master key
   and HMAC keys are held in `zeroize::Zeroizing` and wiped when no longer
   needed; `Cargo.toml` enables the `zeroize` feature of `sha2`, `hmac`,
   `hybrid-array`, `cipher`, `aes`, `cbc`, `chacha20`, `salsa20`, `twofish` so
   hash states and cipher keys are wiped on drop. Checked by
   `crates/sandiq-core/tests/memory.rs` (acceptance criterion 8).

4. **Build** — `Cargo.toml`: the `[[bin]]` utility targets were removed (Sandiq
   does not use them) and `Cargo.lock` was removed (the workspace lock pins
   versions).

To review the full difference against the published crate:

    cargo install cargo-download   # or download the .crate from crates.io
    cargo download keepass==0.17.0 > keepass-0.17.0.crate
    tar xzf keepass-0.17.0.crate && diff -ru keepass-0.17.0 third_party/keepass
