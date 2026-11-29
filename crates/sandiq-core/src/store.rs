//! Reading and writing the encrypted file.
//!
//! Writes are atomic: the new file is encrypted in memory, opened again with the
//! same key (read-back check), written to a temporary file next to the target
//! (mode 600), flushed to disk and then renamed over the target. A crash at any
//! point leaves either the old or the new complete file. Nothing is ever written
//! to disk unencrypted.

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use keepass::{
    config::{CompressionConfig, DatabaseConfig, InnerCipherConfig, KdfConfig, OuterCipherConfig},
    db::DatabaseOpenError,
    Database,
};

use crate::{
    error::{Error, Result},
    key::MasterKey,
};

/// Argon2id parameters. Defaults are not below KeePassXC's defaults
/// (64 MiB, ≥ 10 iterations, tuned to ~1 s on the creating machine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub iterations: u64,
    pub memory_bytes: u64,
    pub parallelism: u32,
}

pub const MIN_ITERATIONS: u64 = 10;
pub const MIN_MEMORY: u64 = 64 * 1024 * 1024;

impl Default for KdfParams {
    fn default() -> Self {
        KdfParams {
            iterations: MIN_ITERATIONS,
            memory_bytes: MIN_MEMORY,
            parallelism: default_parallelism(),
        }
    }
}

fn default_parallelism() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(2)
        .clamp(2, 8)
}

impl KdfParams {
    /// Small parameters for tests only. Never used for real databases.
    #[doc(hidden)]
    pub fn insecure_for_tests() -> Self {
        KdfParams {
            iterations: 1,
            memory_bytes: 1024 * 1024,
            parallelism: 1,
        }
    }

    /// Picks the number of iterations so that unlocking takes about `target` on
    /// this machine, never fewer than [MIN_ITERATIONS].
    pub fn calibrate(target: Duration) -> Self {
        let mut params = KdfParams::default();
        let probe_iterations = 2u32;
        let config = argon2::Config {
            variant: argon2::Variant::Argon2id,
            version: argon2::Version::Version13,
            mem_cost: (params.memory_bytes / 1024) as u32,
            time_cost: probe_iterations,
            lanes: params.parallelism,
            hash_length: 32,
            ..argon2::Config::default()
        };
        let start = Instant::now();
        let _ = argon2::hash_raw(b"calibration", &[0u8; 32], &config);
        let per_iteration = start.elapsed().as_secs_f64() / probe_iterations as f64;
        if per_iteration > 0.0 {
            let n = (target.as_secs_f64() / per_iteration).floor() as u64;
            params.iterations = n.clamp(MIN_ITERATIONS, 1000);
        }
        params
    }

    pub fn from_config(config: &DatabaseConfig) -> Option<Self> {
        match &config.kdf_config {
            KdfConfig::Argon2id {
                iterations,
                memory,
                parallelism,
                ..
            } => Some(KdfParams {
                iterations: *iterations,
                memory_bytes: *memory,
                parallelism: *parallelism,
            }),
            _ => None,
        }
    }
}

/// The configuration for databases created by Sandiq: KDBX 4, Argon2id,
/// ChaCha20 for the file and for protected fields, GZip.
pub fn new_database_config(kdf: KdfParams) -> DatabaseConfig {
    let mut config = DatabaseConfig::default();
    config.outer_cipher_config = OuterCipherConfig::ChaCha20;
    config.inner_cipher_config = InnerCipherConfig::ChaCha20;
    config.compression_config = CompressionConfig::GZip;
    config.kdf_config = KdfConfig::Argon2id {
        iterations: kdf.iterations,
        memory: kdf.memory_bytes,
        parallelism: kdf.parallelism,
        version: argon2::Version::Version13,
    };
    config
}

/// Decrypts a database from bytes.
pub fn decrypt(bytes: &[u8], key: &MasterKey) -> Result<Database> {
    let result = decrypt_inner(bytes, key);
    crate::wipe::scrub_stack();
    result
}

#[inline(never)]
fn decrypt_inner(bytes: &[u8], key: &MasterKey) -> Result<Database> {
    Database::parse(bytes, key.database_key()).map_err(map_open_error)
}

/// Reads and decrypts a database file.
pub fn read_file(path: &Path, key: &MasterKey) -> Result<Database> {
    let bytes = fs::read(path)?;
    decrypt(&bytes, key)
}

fn map_open_error(e: DatabaseOpenError) -> Error {
    match e {
        DatabaseOpenError::Key(_) => Error::WrongKeyOrCorrupt,
        DatabaseOpenError::Io(e) => Error::Io(e),
        other => Error::Corrupt(other.to_string()),
    }
}

/// Encrypts the database and checks that the result opens again with the same
/// key and holds the same number of entries and groups.
pub fn encrypt(db: &mut Database, key: &MasterKey) -> Result<Vec<u8>> {
    db.rebuild_references();
    db.meta.generator = Some("Sandiq".to_string());
    let bytes = encrypt_inner(db, key);
    crate::wipe::scrub_stack();
    let bytes = bytes?;
    verify(&bytes, key, db)?;
    Ok(bytes)
}

#[inline(never)]
fn encrypt_inner(db: &Database, key: &MasterKey) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    db.save(&mut bytes, key.database_key())
        .map_err(|e| Error::Save(e.to_string()))?;
    Ok(bytes)
}

/// Read-back check used before writing or pushing a file.
pub fn verify(bytes: &[u8], key: &MasterKey, expected: &Database) -> Result<()> {
    let reopened = decrypt(bytes, key).map_err(|_| Error::VerifyFailed)?;
    if reopened.num_entries() != expected.num_entries() || reopened.num_groups() != expected.num_groups() {
        return Err(Error::VerifyFailed);
    }
    Ok(())
}

/// Writes `bytes` to `path` atomically (temp file + fsync + rename), mode 600.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::Invalid("путь к файлу без имени".into()))?
        .to_string_lossy()
        .to_string();
    let mut suffix = [0u8; 6];
    getrandom::fill(&mut suffix).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    let tmp: PathBuf = dir.join(format!(".{file_name}.tmp-{}", hex::encode(suffix)));

    let result = (|| -> Result<()> {
        let mut file = open_private(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        sync_dir(dir);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn open_private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Removes temporary files left behind by an interrupted write.
pub fn cleanup_temp_files(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && name.contains(".tmp-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// Makes a file readable and writable by its owner only.
pub fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
