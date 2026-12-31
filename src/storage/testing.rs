//! A keychain that lives in memory, for tests.

use std::sync::{Arc, Mutex};

use super::Vault;
use crate::providers::{ApiKey, KeyStoreError};

#[derive(Clone, Default)]
pub(crate) struct FakeVault(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    key: Option<ApiKey>,
    failing: bool,
}

impl FakeVault {
    /// Every call fails from now on.
    pub(crate) fn fail(&self) {
        self.0.lock().unwrap().failing = true;
    }

    fn with<T>(&self, work: impl FnOnce(&mut State) -> T) -> Result<T, KeyStoreError> {
        let mut state = self.0.lock().unwrap();
        if state.failing {
            return Err(KeyStoreError);
        }
        Ok(work(&mut state))
    }
}

impl Vault for FakeVault {
    fn read(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        self.with(|state| state.key.clone())
    }

    fn write(&self, key: &ApiKey) -> Result<(), KeyStoreError> {
        self.with(|state| state.key = Some(key.clone()))
    }

    fn erase(&self) -> Result<(), KeyStoreError> {
        self.with(|state| state.key = None)
    }
}
