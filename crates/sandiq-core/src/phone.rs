//! The copy of the vault a phone works with: a second file, normally in iCloud
//! Drive, that a KeePass app on the phone opens, fills passwords from and
//! edits. Sandiq keeps it equal to the vault and merges the phone's edits back
//! record by record, so neither side overwrites the other.
//!
//! The file is read and written without holding the unlocked vault: a file in
//! iCloud may have to be downloaded first.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use chrono::Utc;
use sha2::{Digest, Sha256};

use crate::{
    config::{log_event, Paths, State},
    error::{Error, Result},
    store,
};

/// What lies in the phone's folder now.
#[derive(Default)]
pub struct Found {
    /// The file itself; None: not there yet (or deleted on the phone).
    pub main: Option<Vec<u8>>,
    /// Versions iCloud set aside because two devices wrote at the same time.
    pub conflicts: Vec<(PathBuf, Vec<u8>)>,
}

/// What [crate::Vault::phone_integrate] decided.
pub struct Plan {
    /// The bytes to put into the file; None: it already holds the same entries.
    pub write: Option<Vec<u8>>,
    /// The phone had edits, and they are in the vault now.
    pub changed: bool,
    /// Conflict versions whose contents are in the vault now.
    pub absorbed: Vec<PathBuf>,
    /// Conflict versions that do not open with the master password.
    pub unreadable_conflicts: usize,
    pub(crate) seen: Seen,
}

/// The state of the file after this run, for `state.json`.
#[derive(Clone)]
pub(crate) struct Seen {
    pub hash: String,
    pub commit: Option<String>,
    /// Set only when the file is exactly that commit: a phone edit made from it
    /// can then be merged with it as the common ancestor.
    pub generation: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The vault got the phone's edits.
    pub changed: bool,
    /// The file got a new version of the vault.
    pub written: bool,
    /// Conflict versions that can be marked as resolved.
    pub absorbed: Vec<PathBuf>,
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_optional(file: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(file) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn read(file: &Path, conflicts: &[PathBuf]) -> Result<Found> {
    let dir = file.parent().unwrap_or(Path::new("."));
    if !dir.is_dir() {
        return Err(Error::Invalid(format!("нет папки для телефона: {}", dir.display())));
    }
    let main = read_optional(file)?;
    if main.is_none() {
        // before macOS 14 iCloud replaces a file it removed from the disk with a stub
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if dir.join(format!(".{name}.icloud")).exists() {
            return Err(Error::Invalid(
                "файл для телефона ещё не скачан из iCloud — откройте его папку в Finder и нажмите на облачко".into(),
            ));
        }
    }
    let mut versions = Vec::new();
    for path in conflicts {
        if let Some(bytes) = read_optional(path)? {
            versions.push((path.clone(), bytes));
        }
    }
    Ok(Found { main, conflicts: versions })
}

/// One run: reads the file, lets `integrate` merge it into the vault, writes
/// the result back. If the phone wrote in the meantime, starts over instead of
/// overwriting it. Records the outcome in `state.json`.
pub fn sync(
    paths: &Paths,
    file: &Path,
    conflicts: &[PathBuf],
    mut integrate: impl FnMut(&Found) -> Result<Plan>,
) -> Result<Outcome> {
    let result = (|| {
        let mut out = Outcome::default();
        for _ in 0..5 {
            let found = read(file, conflicts)?;
            let plan = integrate(&found)?;
            out.changed |= plan.changed;
            if let Some(bytes) = &plan.write {
                if read_optional(file)? != found.main {
                    continue;
                }
                store::write_atomic(file, bytes)?;
                out.written = true;
            }
            out.absorbed = plan.absorbed;
            let mut state = State::load(paths);
            state.phone_hash = Some(plan.seen.hash);
            state.phone_commit = plan.seen.commit;
            state.phone_generation = plan.seen.generation;
            state.save(paths)?;
            if plan.unreadable_conflicts > 0 {
                return Err(Error::Invalid(
                    "в iCloud есть ещё одна версия файла для телефона, и она не открывается мастер-паролем — её правки не учтены".into(),
                ));
            }
            return Ok(out);
        }
        Err(Error::Invalid("файл для телефона всё время меняется, повторите позже".into()))
    })();
    let mut state = State::load(paths);
    match &result {
        Ok(out) => {
            state.last_phone = Some(Utc::now());
            state.phone_error = None;
            if out.changed || out.written {
                log_event(paths, if out.changed { "phone: edits merged" } else { "phone: file updated" });
            }
        }
        Err(e) => {
            let text = e.to_string();
            if state.phone_error.as_deref() != Some(&text) {
                log_event(paths, "phone: error");
            }
            state.phone_error = Some(text);
        }
    }
    state.save(paths)?;
    result
}
