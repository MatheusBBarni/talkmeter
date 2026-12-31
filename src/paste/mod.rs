//! Puts the text in the field with the focus, or only in the clipboard.

mod clipboard;
mod key;
mod layout;

use std::time::Duration;

pub use clipboard::Clipboard;
pub use key::CommandV;

use crate::core::machine::Delivery;

/// The simulated paste shortcut.
pub trait PasteKey: Send {
    fn press(&self) -> Result<(), KeyError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("the Accessibility permission is missing")]
    PermissionDenied,
    #[error("the system did not create the key event")]
    Failed,
}

/// The content the clipboard had before a paste.
#[derive(Debug)]
#[must_use = "dropping it loses what the user had in the clipboard"]
pub struct Previous {
    content: clipboard::Content,
    /// State of the clipboard right after our text went in.
    ours: isize,
}

pub struct Paster {
    clipboard: Clipboard,
    key: Box<dyn PasteKey>,
    /// How long the app in front has to read the clipboard.
    pub restore_delay: Duration,
}

impl Paster {
    pub fn new(clipboard: Clipboard, key: Box<dyn PasteKey>, restore_delay: Duration) -> Self {
        Self {
            clipboard,
            key,
            restore_delay,
        }
    }

    /// Pastes the text. With a [`Previous`] in return, wait for
    /// `restore_delay` and call [`Paster::restore`].
    pub fn paste(&self, text: &str, keep_in_clipboard: bool) -> (Delivery, Option<Previous>) {
        let saved = if keep_in_clipboard {
            None
        } else {
            self.clipboard.save()
        };
        if !self.clipboard.write_text(text, saved.is_some()) {
            if let Some(content) = &saved {
                self.clipboard.write(content);
            }
            return (Delivery::ClipboardFailed, None);
        }
        let ours = self.clipboard.change_count();
        let delivery = match self.key.press() {
            Ok(()) => {
                return (
                    Delivery::Done,
                    saved.map(|content| Previous { content, ours }),
                );
            }
            Err(KeyError::PermissionDenied) => Delivery::PermissionDenied,
            Err(KeyError::Failed) => Delivery::KeyFailed,
        };
        // The user has to paste it now, so it is not temporary any more.
        match self.copy(text) {
            Delivery::Done => (delivery, None),
            failed => (failed, None),
        }
    }

    /// Leaves the text in the clipboard and presses nothing.
    pub fn copy(&self, text: &str) -> Delivery {
        if self.clipboard.write_text(text, false) {
            Delivery::Done
        } else {
            Delivery::ClipboardFailed
        }
    }

    /// Puts the old content back, unless something else was copied since.
    pub fn restore(&self, previous: Previous) {
        if self.clipboard.change_count() != previous.ours {
            return;
        }
        if !self.clipboard.write(&previous.content) {
            log::error!("the previous clipboard content could not be restored");
        }
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
