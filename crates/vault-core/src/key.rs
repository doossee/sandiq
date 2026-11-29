//! The master key.
//!
//! The master password itself is never stored. What we keep in memory (and, for
//! Touch ID, in the Keychain) is the KDBX password component `SHA-256(password)`:
//! KeePass computes the composite key as `SHA-256(SHA-256(password))` for a
//! password-only database, and KDBX accepts a raw 32-byte key component in the
//! same slot as a key file, so this hash opens the database exactly like the
//! password does (see the `hash_opens_like_password` test), without revealing
//! the password itself.

use keepass::DatabaseKey;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey {
    component: [u8; 32],
}

impl MasterKey {
    pub fn from_password(password: &str) -> Self {
        let digest = Sha256::digest(password.as_bytes());
        let mut component = [0u8; 32];
        component.copy_from_slice(&digest);
        MasterKey { component }
    }

    /// Restores a key previously exported with [MasterKey::component_bytes]
    /// (e.g. from the Keychain after Touch ID).
    pub fn from_component(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 32 {
            return None;
        }
        let mut component = [0u8; 32];
        component.copy_from_slice(bytes);
        Some(MasterKey { component })
    }

    /// The 32-byte password component; handle with care (zeroized on drop).
    pub fn component_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.component.to_vec())
    }

    pub(crate) fn database_key(&self) -> DatabaseKey {
        // A 32-byte key file is used verbatim as a key component.
        let bytes = Zeroizing::new(self.component.to_vec());
        DatabaseKey::new()
            .with_keyfile(&mut bytes.as_slice())
            .expect("reading from a slice cannot fail")
    }

    /// Constant-time equality.
    pub fn same_as(&self, other: &MasterKey) -> bool {
        let mut diff = 0u8;
        for (a, b) in self.component.iter().zip(other.component.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(..)")
    }
}
