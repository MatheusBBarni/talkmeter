//! What the floating window shows.
//!
//! This is the contract between `core` and `app`: the core produces an
//! [`Overlay`] and the app only draws it.

use std::time::Duration;

use super::cost::Cost;

/// Answer to "is there a text field with the focus?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldStatus {
    /// A text field that accepts a paste.
    Active,
    /// No text field, or a password field, which never gets a paste.
    Inactive,
    /// The app in front does not say.
    Uncertain,
}

/// How the current recording ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenMode {
    /// The user holds the shortcut and lets go to finish.
    Hold,
    /// Started with a double tap. One more tap finishes and `Esc` cancels.
    HandsFree,
}

/// The keys that start a dictation, on either side of the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

/// Why there is no text in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    InvalidApiKey,
    /// The key works, but may not transcribe.
    MissingPermission,
    OutOfCredits,
    RateLimited,
    Offline,
    TimedOut,
    /// The text is ready and paid for, but the clipboard did not take it. "Try
    /// again" only delivers it, and the audio is already gone.
    NotDelivered,
    Other,
}

/// State of the floating window.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Hidden,
    /// The shortcut works from now on. It goes away by itself.
    Ready {
        shortcut: Shortcut,
    },
    /// The shortcut cannot work without the Accessibility permission. It stays
    /// until the permission arrives, because nothing else on screen would say
    /// that the app is open.
    NeedsAccessibility,
    /// The shortcut does not work for another reason, which is in the log. It
    /// stays for as long as that lasts.
    ShortcutFailed,
    Listening {
        mode: ListenMode,
        elapsed: Duration,
        /// Microphone level, from 0.0 to 1.0.
        level: f32,
        /// First field check. Only a hint, the second check decides.
        field: FieldStatus,
    },
    Transcribing {
        /// The shortcut was pressed while busy, so say it was ignored.
        shortcut_ignored: bool,
    },
    /// The text was pasted.
    Pasted {
        cost: Cost,
        /// `None` until the history exists.
        today: Option<Cost>,
    },
    /// The text is in the clipboard and the user has to paste it.
    Copied {
        cost: Cost,
        today: Option<Cost>,
    },
    NothingRecognized {
        cost: Cost,
    },
    /// Unless [`FailureKind`] says otherwise, the audio is still in memory.
    Failed {
        kind: FailureKind,
        /// Offer "Try again". While it is `false` the API key is the problem, and
        /// what helps is to open the settings.
        can_try_again: bool,
    },
}
