//! Sandiq core: the encrypted KDBX 4 file, entries, search, generator, TOTP,
//! record-level merge and git synchronisation. Shared by the CLI and the app.

pub mod alloc;
pub mod config;
pub mod error;
pub mod generator;
pub mod github;
pub mod hashivault;
pub mod health;
pub mod import;
pub mod key;
pub mod merge;
pub mod model;
pub mod projects;
pub mod vaults;
pub mod repo;
pub mod search;
pub mod servers;
pub mod store;
pub mod totp;
pub mod urlmatch;
pub mod vault;
pub mod wipe;

pub use error::{Error, Result};
pub use keepass;
pub use key::MasterKey;
pub use vault::{SyncOutcome, SyncStatus, Vault};
