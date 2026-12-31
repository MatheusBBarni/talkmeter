//! The system keychain, through the
//! [`keyring`](https://docs.rs/keyring/4.2.0/keyring/) crate.

use keyring::{Entry, Error};
use zeroize::Zeroize;

use super::Vault;
use crate::providers::{ApiKey, KeyStoreError};

/// The same as the bundle identifier, so the entry is easy to find in Keychain
/// Access.
const SERVICE: &str = "io.github.matheusbbarni.talkmeter";
const ACCOUNT: &str = "elevenlabs-api-key";

/// The login keychain of the user.
#[derive(Debug, Clone)]
pub struct Keychain {
    service: &'static str,
}

impl Default for Keychain {
    fn default() -> Self {
        Self { service: SERVICE }
    }
}

impl Keychain {
    fn entry(&self) -> Result<Entry, KeyStoreError> {
        Entry::new(self.service, ACCOUNT).map_err(explain)
    }
}

impl Vault for Keychain {
    fn read(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        match self.entry()?.get_password() {
            Ok(saved) => ApiKey::new(saved).map(Some).ok_or(KeyStoreError),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(explain(error)),
        }
    }

    fn write(&self, key: &ApiKey) -> Result<(), KeyStoreError> {
        self.entry()?.set_password(key.expose()).map_err(explain)
    }

    fn erase(&self) -> Result<(), KeyStoreError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(explain(error)),
        }
    }
}

/// Reduces an error to one that is safe to show. The original must not be
/// printed: `BadEncoding` and `BadDataFormat` carry what was saved.
fn explain(error: Error) -> KeyStoreError {
    match error {
        Error::BadEncoding(mut saved) | Error::BadDataFormat(mut saved, _) => {
            saved.zeroize();
            log::warn!("what is saved in the keychain is not an API key");
        }
        _ => log::warn!("the keychain refused the request"),
    }
    KeyStoreError
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logs;

    #[test]
    fn an_error_of_the_keychain_does_not_repeat_what_was_saved() {
        logs::capture();
        let saved = b"fake-key-not-real-1234\xFF".to_vec();
        for error in [
            Error::BadEncoding(saved.clone()),
            Error::BadDataFormat(saved, "fake-key-not-real-1234".into()),
        ] {
            let error = explain(error);
            assert!(!format!("{error} {error:?}").contains("fake"));
        }
        let logs = logs::captured();
        assert!(logs.contains("is not an API key"), "the log is not kept");
        assert!(!logs.contains("fake-key"));
    }

    /// Writes to the keychain of whoever runs it, under a name of its own, and
    /// erases it at the end. The system may ask for permission on screen.
    #[test]
    #[ignore = "uses the real keychain"]
    fn the_real_keychain_keeps_replaces_and_erases_a_key() {
        let keychain = Keychain {
            service: "io.github.matheusbbarni.talkmeter.test",
        };
        keychain.erase().unwrap();
        assert_eq!(keychain.read(), Ok(None));
        for typed in ["fake-key-not-real-1234", "fake-key-not-real-5678"] {
            let key = ApiKey::new(typed).unwrap();
            keychain.write(&key).unwrap();
            assert_eq!(keychain.read(), Ok(Some(key)));
        }
        keychain.erase().unwrap();
        keychain.erase().unwrap();
        assert_eq!(keychain.read(), Ok(None));
    }
}
