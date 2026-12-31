//! What the settings can do with the API key, without ever seeing it again.

use futures::future::BoxFuture;

use super::ApiKey;
use crate::core::balance::Balance;

/// What a look at the account says about an API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    Valid {
        balance: Balance,
    },
    /// The key works, but may not read the balance.
    ValidWithoutBalance,
    Invalid,
    /// The key may be good, but not from here. ElevenLabs lets a key accept
    /// only some addresses.
    NetworkBlocked,
    RateLimited,
    Offline,
    ServiceDown,
    Unexpected,
    /// The saved key was to be tested and there is none.
    NoKey,
    /// The saved key was to be tested and the keychain did not hand it over.
    KeychainFailed,
}

/// All that is shown of a saved key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedKey {
    /// `None` when the key is too short to show a part of it.
    pub last4: Option<String>,
}

impl From<&ApiKey> for SavedKey {
    fn from(key: &ApiKey) -> Self {
        Self { last4: key.last4() }
    }
}

/// The keychain did not do what was asked: it is locked, the user said no, or
/// what is saved there is not an API key.
///
/// It leaves out what the system said, because some of those errors carry the
/// saved bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the keychain could not be used")]
pub struct KeyStoreError;

/// Keeps the API key of the user.
///
/// Every method but [`KeyStore::check`] may block for as long as the system
/// asks the user to allow it, so keep them off the UI thread.
pub trait KeyStore: Send + Sync {
    fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError>;

    /// Replaces an older key.
    fn save(&self, key: ApiKey) -> Result<SavedKey, KeyStoreError>;

    /// It is fine when there is no key.
    fn remove(&self) -> Result<(), KeyStoreError>;

    /// Tests a key just typed or, with `None`, the saved one.
    ///
    /// It starts at once, on a thread of its own, so any executor can wait for
    /// the answer. Dropping the future gives up on the request.
    fn check(&self, key: Option<ApiKey>) -> BoxFuture<'static, KeyCheck>;
}
