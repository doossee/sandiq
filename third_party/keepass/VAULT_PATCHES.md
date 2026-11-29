# Vault patches to keepass 0.17.0

This directory is keepass-rs 0.17.0 as published on crates.io
(https://crates.io/crates/keepass/0.17.0, MIT license, see LICENSE), with these changes:

1. `src/db/types/vault_ext.rs` (new) and one line in `src/db/types/mod.rs` registering it.
   Adds public helpers to copy entries and groups between two databases together with
   their attachments and custom icons (`import_entry_from`, `put_entry`, `take_entry`,
   `import_group_from`, `put_group`, `rebuild_references`, ...). Vault's record-level merge
   needs them; upstream only exposes this inside its experimental `_merge` feature, which
   copies attachment IDs between databases without the attachment data.
2. `Cargo.toml`: the `[[bin]]` utility targets were removed (their sources were never
   used by Vault), `Cargo.lock` was removed (the workspace lock file pins versions).

Nothing in the cryptography, KDF or file-format code was changed. To check:

    diff -r <(cargo download keepass==0.17.0) third_party/keepass
