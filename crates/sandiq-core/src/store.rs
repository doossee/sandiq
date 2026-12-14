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
    /// Fast parameters for tests. Calling it also lets weak parameters through
    /// [encrypt] for the rest of the process (tests save thousands of times).
    pub fn insecure_for_tests() -> Self {
        WEAK_KDF_ALLOWED.store(true, std::sync::atomic::Ordering::Relaxed);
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
/// Opens a Sandiq database: KDBX 4 only. Files from elsewhere (KDBX 3.1,
/// KeePass 1) go through [decrypt_import], which the person starts on purpose.
pub fn decrypt(bytes: &[u8], key: &MasterKey) -> Result<Database> {
    let result = decrypt_inner(bytes, key, false);
    crate::wipe::scrub_stack();
    result
}

/// Opens a file the person chose to import: older KeePass formats too.
pub fn decrypt_import(bytes: &[u8], key: &MasterKey) -> Result<Database> {
    let result = decrypt_inner(bytes, key, true);
    crate::wipe::scrub_stack();
    result
}

#[inline(never)]
fn decrypt_inner(bytes: &[u8], key: &MasterKey, legacy: bool) -> Result<Database> {
    check_kdf_cost(bytes)?;
    if !legacy && !is_kdbx4(bytes) {
        // KeePass 1 files authenticate with a 16-bit check: never take one from a remote
        return Err(Error::Corrupt("это не файл KDBX 4".into()));
    }
    // a malformed header must not take the app down (the parser can panic on it)
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Database::parse(bytes, key.database_key())));
    match parsed {
        Ok(r) => r.map_err(map_open_error),
        Err(_) => Err(Error::Corrupt("файл повреждён".into())),
    }
}

fn is_kdbx4(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && bytes[0..4] == 0x9AA2_D903u32.to_le_bytes()
        && bytes[4..8] == 0xB54B_FB67u32.to_le_bytes()
        && u16::from_le_bytes([bytes[10], bytes[11]]) == 4
}

/// Upper bounds for the key derivation a file asks for. The KDF parameters sit in
/// the header and are only authenticated after the KDF has run, so a tampered
/// file (from a remote repository or an import) could otherwise ask for days of
/// work or terabytes of memory. Generous: KeePassXC's own maximums are far below.
const MAX_ARGON2_MEMORY: u64 = 1024 * 1024 * 1024;
/// memory in MiB × iterations: 64 MiB × 1024, or 1 GiB × 64 — a few seconds at
/// most on a slow machine (Sandiq itself calibrates to about one second)
const MAX_ARGON2_WORK: u64 = 65_536;
const MAX_ARGON2_PARALLELISM: u64 = 64;
const MAX_AES_ROUNDS: u64 = 100_000_000;

const AES_KDF: [u8; 16] = [0xc9, 0xd9, 0xf3, 0x9a, 0x62, 0x8a, 0x44, 0x60, 0xbf, 0x74, 0x0d, 0x08, 0xc1, 0x8a, 0x4f, 0xea];

/// Reads the KDF parameters from a KDBX 3.1/4 header without deriving anything
/// and refuses absurd ones. Files that are not KDBX are left to the parser.
pub fn check_kdf_cost(bytes: &[u8]) -> Result<()> {
    let too_costly = || Error::Corrupt("файл просит слишком дорогую защиту ключа — он повреждён или подделан".into());
    let u16_at = |i: usize| bytes.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u32_at(0) != Some(0x9AA2_D903) || u32_at(4) != Some(0xB54B_FB67) {
        return Ok(());
    }
    let Some(major) = u16_at(10) else { return Ok(()) };
    let mut i = 12usize;
    loop {
        let Some(&id) = bytes.get(i) else { return Ok(()) };
        let (len, start) = if major >= 4 {
            (u32_at(i + 1).unwrap_or(0) as usize, i + 5)
        } else {
            (u16_at(i + 1).unwrap_or(0) as usize, i + 3)
        };
        let Some(data) = start.checked_add(len).and_then(|end| bytes.get(start..end)) else {
            return Ok(());
        };
        match (major, id) {
            (_, 0) => return Ok(()),
            // KDBX 3.1: TransformRounds (AES-KDF)
            (3, 6) if data.len() == 8 => {
                let rounds = u64::from_le_bytes(data.try_into().expect("8 bytes"));
                if rounds > MAX_AES_ROUNDS {
                    return Err(too_costly());
                }
            }
            // KDBX 4: KdfParameters (a variant dictionary)
            (4.., 11) => {
                let p = variant_dictionary(data);
                let is_aes = p.uuid.as_deref() == Some(&AES_KDF[..]);
                if is_aes {
                    if p.rounds.unwrap_or(0) > MAX_AES_ROUNDS {
                        return Err(too_costly());
                    }
                } else {
                    let memory = p.memory.unwrap_or(0);
                    let iterations = p.iterations.unwrap_or(0);
                    let lanes = p.parallelism.unwrap_or(1);
                    if memory > MAX_ARGON2_MEMORY
                        || (memory / (1024 * 1024)).saturating_mul(iterations) > MAX_ARGON2_WORK
                        || iterations > MAX_ARGON2_WORK
                        || lanes > MAX_ARGON2_PARALLELISM
                    {
                        return Err(too_costly());
                    }
                }
            }
            _ => {}
        }
        i = start + len;
    }
}

#[derive(Default)]
struct KdfFields {
    uuid: Option<Vec<u8>>,
    rounds: Option<u64>,
    iterations: Option<u64>,
    memory: Option<u64>,
    parallelism: Option<u64>,
}

fn variant_dictionary(d: &[u8]) -> KdfFields {
    let mut out = KdfFields::default();
    let mut i = 2; // version
    while let Some(&kind) = d.get(i) {
        if kind == 0 {
            break;
        }
        let read_len = |at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let Some(klen) = read_len(i + 1) else { break };
        let Some(key) = d.get(i + 5..i + 5 + klen) else { break };
        let vstart = i + 5 + klen;
        let Some(vlen) = read_len(vstart) else { break };
        let Some(value) = d.get(vstart + 4..vstart + 4 + vlen) else { break };
        let number = match value.len() {
            4 => Some(u32::from_le_bytes(value.try_into().expect("4 bytes")) as u64),
            8 => Some(u64::from_le_bytes(value.try_into().expect("8 bytes"))),
            _ => None,
        };
        match key {
            b"$UUID" => out.uuid = Some(value.to_vec()),
            b"R" => out.rounds = number,
            b"I" => out.iterations = number,
            b"M" => out.memory = number,
            b"P" => out.parallelism = number,
            _ => {}
        }
        i = vstart + 4 + vlen;
    }
    out
}

/// A file that arrived with a weak or old key derivation (an import, another
/// client) is written back with at least Sandiq's minimum: the encrypted file on
/// GitHub is what an attacker would try to brute-force.
static WEAK_KDF_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn raise_kdf(db: &mut Database) {
    if WEAK_KDF_ALLOWED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let weak = match &db.config.kdf_config {
        KdfConfig::Argon2id { iterations, memory, .. } => *iterations < MIN_ITERATIONS || *memory < MIN_MEMORY,
        _ => true,
    };
    if weak {
        let p = KdfParams::from_config(&db.config).unwrap_or_default();
        let p = KdfParams {
            iterations: p.iterations.max(MIN_ITERATIONS),
            memory_bytes: p.memory_bytes.max(MIN_MEMORY),
            parallelism: p.parallelism.max(1),
        };
        db.config.kdf_config = KdfConfig::Argon2id {
            iterations: p.iterations,
            memory: p.memory_bytes,
            parallelism: p.parallelism,
            version: argon2::Version::Version13,
        };
    }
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
    raise_kdf(db);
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

/// Deletes a folder git wrote into (a clone, a vault's folder). On Windows git
/// makes its object files read-only, and Windows does not delete a read-only
/// file: they are made writable first. A folder that is not there is fine.
pub fn remove_tree(dir: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(first) => {
            #[cfg(windows)]
            make_writable(dir);
            fs::remove_dir_all(dir).map_err(|_| first)
        }
    }
}

#[cfg(windows)]
fn make_writable(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            make_writable(&path);
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            // Windows: clears the read-only attribute, nothing more
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(&path, perms);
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
