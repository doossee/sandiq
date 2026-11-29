//! The master key.
//!
//! The master password itself is never stored. What we keep in memory (and, for
//! Touch ID, in the Keychain) is the KDBX password component `SHA-256(password)`:
//! KeePass computes the composite key as `SHA-256(SHA-256(password))` for a
//! password-only database, so handing this hash to the KDBX code as a ready
//! key component opens the database exactly like the password does (see the
//! `password_hash_opens_like_password` test), without revealing the password.

use keepass::DatabaseKey;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// The 32 key bytes live in one heap allocation: moving a `MasterKey` copies
/// only the pointer, so no stray copies of the key are left on the stack.
pub struct MasterKey {
    component: Box<[u8; 32]>,
}

impl Clone for MasterKey {
    fn clone(&self) -> Self {
        let mut component = Box::new([0u8; 32]);
        component.copy_from_slice(&self.component[..]);
        MasterKey { component }
    }
}

impl Drop for MasterKey {
    fn drop(&mut self) {
        self.component.zeroize();
    }
}

impl ZeroizeOnDrop for MasterKey {}

impl MasterKey {
    pub fn from_password(password: &str) -> Self {
        let key = Self::hash(password);
        crate::wipe::scrub_stack();
        key
    }

    #[inline(never)]
    fn hash(password: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(password.as_bytes());
        let mut digest = hasher.finalize();
        let mut component = Box::new([0u8; 32]);
        component.copy_from_slice(&digest);
        digest.as_mut_slice().zeroize();
        MasterKey { component }
    }

    /// Restores a key previously exported with [MasterKey::component_bytes]
    /// (e.g. from the Keychain after Touch ID).
    pub fn from_component(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 32 {
            return None;
        }
        let mut component = Box::new([0u8; 32]);
        component.copy_from_slice(bytes);
        Some(MasterKey { component })
    }

    /// The 32-byte password component; handle with care (zeroized on drop).
    pub fn component_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(self.component.to_vec())
    }

    pub(crate) fn database_key(&self) -> DatabaseKey {
        // The DatabaseKey wipes its copy when dropped.
        DatabaseKey::new().with_raw_component(self.component.to_vec())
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
