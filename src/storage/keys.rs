//! The API key of the user, from the settings to the keychain.

use std::sync::Arc;

use futures::FutureExt;
use futures::future::BoxFuture;

use super::Vault;
use crate::providers::{ApiKey, KeyCheck, KeyStore, KeyStoreError, SavedKey, on_own_thread};

/// Asks the provider about a key. It runs inside a Tokio runtime.
pub type CheckKey = Arc<dyn Fn(ApiKey) -> BoxFuture<'static, KeyCheck> + Send + Sync>;

/// The [`KeyStore`] of the app.
#[derive(Clone)]
pub struct Keys {
    vault: Arc<dyn Vault>,
    check: CheckKey,
}

impl Keys {
    pub fn new(vault: Arc<dyn Vault>, check: CheckKey) -> Self {
        Self { vault, check }
    }

    /// The key saved right now. Ask again for every request, so that a new key
    /// also counts for "Try again".
    pub(crate) fn current(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        self.vault.read()
    }
}

impl KeyStore for Keys {
    fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError> {
        Ok(self.current()?.as_ref().map(SavedKey::from))
    }

    fn save(&self, key: ApiKey) -> Result<SavedKey, KeyStoreError> {
        self.vault.write(&key)?;
        Ok(SavedKey::from(&key))
    }

    fn remove(&self) -> Result<(), KeyStoreError> {
        self.vault.erase()
    }

    fn check(&self, key: Option<ApiKey>) -> BoxFuture<'static, KeyCheck> {
        let keys = self.clone();
        on_own_thread(move || async move {
            let key = match key {
                Some(key) => key,
                None => match keys.current() {
                    Ok(Some(key)) => key,
                    Ok(None) => return KeyCheck::NoKey,
                    Err(_) => return KeyCheck::KeychainFailed,
                },
            };
            (keys.check)(key).await
        })
        .map(|answer| answer.unwrap_or(KeyCheck::Unexpected))
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use futures::executor::block_on;

    use super::*;
    use crate::storage::testing::FakeVault;

    fn key(typed: &str) -> ApiKey {
        ApiKey::new(typed).unwrap()
    }

    /// Accepts every key and keeps the ones it was asked about.
    fn keys(vault: &FakeVault) -> (Keys, Arc<Mutex<Vec<ApiKey>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        let check: CheckKey = Arc::new(move |key| {
            seen.lock().unwrap().push(key);
            async { KeyCheck::ValidWithoutBalance }.boxed()
        });
        (Keys::new(Arc::new(vault.clone()), check), asked)
    }

    #[test]
    fn only_the_end_of_the_saved_key_comes_back() {
        let (keys, _) = keys(&FakeVault::default());
        assert_eq!(keys.saved(), Ok(None));
        let saved = keys.save(key("fake-key-not-real-1234")).unwrap();
        assert_eq!(keys.saved(), Ok(Some(saved.clone())));
        assert_eq!(saved.last4.as_deref(), Some("1234"));
        assert!(!format!("{saved:?}").contains("fake"));
    }

    #[test]
    fn a_new_key_replaces_the_old_one_and_removing_twice_is_fine() {
        let (keys, _) = keys(&FakeVault::default());
        keys.save(key("fake-key-not-real-1234")).unwrap();
        keys.save(key("fake-key-not-real-5678")).unwrap();
        assert_eq!(keys.current(), Ok(Some(key("fake-key-not-real-5678"))));
        keys.remove().unwrap();
        keys.remove().unwrap();
        assert_eq!(keys.saved(), Ok(None));
    }

    #[test]
    fn a_typed_key_is_tested_without_being_saved() {
        let (keys, asked) = keys(&FakeVault::default());
        let typed = key("fake-key-not-real-1234");
        let answer = block_on(keys.check(Some(typed.clone())));
        assert_eq!(answer, KeyCheck::ValidWithoutBalance);
        assert_eq!(*asked.lock().unwrap(), [typed]);
        assert_eq!(keys.saved(), Ok(None));
    }

    #[test]
    fn without_a_typed_key_the_saved_one_is_tested() {
        let (keys, asked) = keys(&FakeVault::default());
        assert_eq!(block_on(keys.check(None)), KeyCheck::NoKey);
        assert!(asked.lock().unwrap().is_empty());

        let saved = key("fake-key-not-real-1234");
        keys.save(saved.clone()).unwrap();
        block_on(keys.check(None));
        assert_eq!(*asked.lock().unwrap(), [saved]);
    }

    #[test]
    fn a_keychain_that_fails_is_told_apart_from_a_missing_key() {
        let vault = FakeVault::default();
        let (keys, asked) = keys(&vault);
        vault.fail();
        assert_eq!(keys.saved(), Err(KeyStoreError));
        assert_eq!(keys.save(key("fake-key-not-real-1234")), Err(KeyStoreError));
        assert_eq!(keys.remove(), Err(KeyStoreError));
        assert_eq!(block_on(keys.check(None)), KeyCheck::KeychainFailed);
        assert!(asked.lock().unwrap().is_empty());
    }
}
