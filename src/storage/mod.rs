//! What the app keeps between two runs.

mod keychain;
mod keys;
#[cfg(test)]
pub(crate) mod testing;

pub use keychain::Keychain;
pub use keys::{CheckKey, Keys};

use crate::providers::{ApiKey, KeyStoreError};

/// Where the API key is kept. Tests use a fake one, never the user's keychain.
pub trait Vault: Send + Sync {
    fn read(&self) -> Result<Option<ApiKey>, KeyStoreError>;
    fn write(&self, key: &ApiKey) -> Result<(), KeyStoreError>;
    /// It is fine when there is nothing to erase.
    fn erase(&self) -> Result<(), KeyStoreError>;
}
