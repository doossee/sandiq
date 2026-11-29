//! Vault core: the encrypted KDBX 4 file, entries, search, generator, TOTP,
//! record-level merge and git synchronisation. Shared by the CLI and the app.

pub mod error;
pub mod generator;
pub mod key;
pub mod merge;
pub mod model;
pub mod search;
pub mod store;
pub mod totp;
pub mod urlmatch;

pub use error::{Error, Result};
pub use keepass;
pub use key::MasterKey;
