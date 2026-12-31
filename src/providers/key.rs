//! The API key.

use std::fmt;

use zeroize::Zeroizing;

/// A key shorter than this has no last characters to show without giving a
/// good part of it away.
const SHORTEST_WITH_ENDING: usize = 16;

/// An API key that does not show up in `Debug` and is erased from memory when
/// dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// Takes what the user typed or pasted. `None` when it cannot be a key:
    /// empty, or with characters that do not fit in an HTTP header.
    pub fn new(typed: impl Into<String>) -> Option<Self> {
        let typed = Zeroizing::new(typed.into());
        let key = typed.trim();
        let is_valid = !key.is_empty() && key.bytes().all(|b| b.is_ascii_graphic());
        is_valid.then(|| Self(Zeroizing::new(key.to_owned())))
    }

    /// The last four characters, to tell one key from another on screen.
    pub fn last4(&self) -> Option<String> {
        (self.0.len() >= SHORTEST_WITH_ENDING).then(|| self.0[self.0.len() - 4..].to_owned())
    }

    /// The key itself. Only for the request header and the keychain.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_around_a_pasted_key_are_removed() {
        let key = ApiKey::new("  fake-key-not-real-1234\n").unwrap();
        assert_eq!(key.expose(), "fake-key-not-real-1234");
    }

    #[test]
    fn what_cannot_be_a_key_is_refused() {
        for typed in ["", "   ", "two words", "chave-não", "line\nbreak"] {
            assert_eq!(ApiKey::new(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn only_the_end_of_a_long_enough_key_is_shown() {
        let key = ApiKey::new("fake-key-not-real-1234").unwrap();
        assert_eq!(key.last4().as_deref(), Some("1234"));
        assert_eq!(ApiKey::new("fake-1234").unwrap().last4(), None);
        assert_eq!(format!("{key:?}"), "ApiKey(..)");
    }
}
