//! A private clipboard and a fake paste key, for tests.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use super::clipboard::TEXT;
use super::{Clipboard, KeyError, PasteKey};

type RawItem = Vec<(String, Vec<u8>)>;

/// A pasteboard with a name of its own. The general one is the user's.
pub(crate) struct Board(String);

impl Board {
    pub(crate) fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let board = Self(format!("talkmeter.test.{}.{n}", std::process::id()));
        board.open().clear();
        board
    }

    pub(crate) fn open(&self) -> Clipboard {
        Clipboard::Named(self.0.clone())
    }

    pub(crate) fn put(&self, items: &[&[(&str, &[u8])]]) {
        let items = items.iter().map(|item| {
            item.iter()
                .map(|(kind, data)| ((*kind).to_owned(), data.to_vec()))
                .collect()
        });
        assert!(self.open().put_raw(items.collect()));
    }

    pub(crate) fn read(&self) -> Vec<RawItem> {
        self.open().read_raw()
    }

    pub(crate) fn text(&self) -> Option<String> {
        let items = self.read();
        let (_, data) = items.first()?.iter().find(|(kind, _)| kind == TEXT)?;
        Some(String::from_utf8(data.clone()).unwrap())
    }

    pub(crate) fn has(&self, kind: &str) -> bool {
        self.read().iter().flatten().any(|(k, _)| k == kind)
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        self.open().release();
    }
}

/// Stands in for the app in front: on the key press it reads the clipboard.
#[derive(Clone, Default)]
pub(crate) struct FakeKey {
    seen: Arc<Mutex<Vec<Option<String>>>>,
    board: String,
    result: Option<KeyError>,
}

impl FakeKey {
    pub(crate) fn reading(board: &Board, result: Option<KeyError>) -> Self {
        Self {
            board: board.0.clone(),
            result,
            ..Self::default()
        }
    }

    /// The text found in the clipboard on each press.
    pub(crate) fn seen(&self) -> Vec<Option<String>> {
        self.seen.lock().unwrap().clone()
    }
}

impl PasteKey for FakeKey {
    fn press(&self) -> Result<(), KeyError> {
        let board = std::mem::ManuallyDrop::new(Board(self.board.clone()));
        self.seen.lock().unwrap().push(board.text());
        self.result.map_or(Ok(()), Err)
    }
}
