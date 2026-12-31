//! Every text of the interface, in English.
//!
//! Nothing else in the crate spells out a sentence for the user, so a
//! translation only has to touch this file.

use std::time::Duration;

use crate::{
    core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode, Shortcut},
    },
    providers::KeyCheck,
};

pub const READY: &str = "Talkmeter is ready";
pub const OR_TAP_TWICE: &str = "Or tap it twice, then speak";
pub const ACCESSIBILITY_OFF: &str = "Accessibility is off";
pub const ACCESSIBILITY_USE: &str = "Shortcut and paste need it";
pub const TURN_ACCESSIBILITY_ON: &str = "Turn it on for Talkmeter";
/// The settings of Talkmeter.
pub const OPEN_SETTINGS: &str = "Open settings";
/// The settings of macOS, by the name they have there.
pub const SYSTEM_SETTINGS: &str = "System Settings";
pub const SHORTCUT_FAILED: &str = "The shortcut is not working";
pub const SHORTCUT_RETRYING: &str = "Talkmeter keeps trying to turn it on";
pub const LISTENING: &str = "Listening";
pub const TRANSCRIBING: &str = "Transcribing";
pub const SHORTCUT_IGNORED: &str = "Shortcut ignored until this is done";
pub const PASTED: &str = "Pasted";
pub const COPIED: &str = "Text copied. Paste with Cmd+V";
pub const NOTHING_RECOGNIZED: &str = "Nothing recognized";
pub const AUDIO_KEPT: &str = "Your audio is still in memory";
pub const TEXT_KEPT: &str = "Your text is still in memory";
pub const NOT_SENT_AGAIN: &str = "Trying again has no extra cost";
pub const TRY_AGAIN: &str = "Try again";
/// These say what is lost, because there is no way back.
pub const ERASE_AUDIO: &str = "Erase audio";
pub const ERASE_TEXT: &str = "Erase text";

pub const SETTINGS_TITLE: &str = "Talkmeter Settings";
pub const API_KEY: &str = "ElevenLabs API key";
/// Says where the audio goes before the user hands over a key.
pub const AUDIO_NOTICE: &str = "Your audio goes to ElevenLabs to be transcribed, under your own \
    account. Only Enterprise accounts can turn off its logs.";
pub const KEYCHAIN_NOTICE: &str = "Talkmeter keeps the key in the macOS Keychain only.";
pub const API_KEY_PLACEHOLDER: &str = "Paste your key here";
pub const CREATE_KEY: &str = "Create a key on elevenlabs.io";
pub const CREATE_KEY_URL: &str = "https://elevenlabs.io/app/api/api-keys";
pub const SAVE: &str = "Save";
pub const SAVING: &str = "Saving...";
pub const TEST_KEY: &str = "Test key";
pub const TESTING_KEY: &str = "Testing...";
pub const REPLACE: &str = "Replace";
pub const REMOVE: &str = "Remove";
pub const REMOVING: &str = "Removing...";
pub const CANCEL: &str = "Cancel";
pub const KEEP_KEY: &str = "Keep it";
pub const REMOVE_QUESTION: &str = "Remove this key? You will need to paste it again to dictate.";
/// A test sends no audio, so it must never sound like a promise.
const NOT_A_PROMISE: &str =
    "This test sends no audio, so it cannot tell if the key may transcribe.";

pub fn saved_key(last4: Option<&str>) -> String {
    match last4 {
        Some(last4) => format!("Saved key ending in {last4}"),
        None => "A key is saved".into(),
    }
}

/// A short title and a line that explains it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: &'static str,
    pub detail: String,
}

impl Notice {
    fn new(title: &'static str, detail: impl Into<String>) -> Self {
        Self {
            title,
            detail: detail.into(),
        }
    }
}

pub fn key_check(check: KeyCheck) -> Notice {
    match check {
        KeyCheck::Valid { balance } => Notice::new(
            "ElevenLabs accepted this key",
            match credits(balance.remaining() as f64) {
                Some(credits) => format!("{credits} left. {NOT_A_PROMISE}"),
                None => NOT_A_PROMISE.into(),
            },
        ),
        KeyCheck::ValidWithoutBalance => Notice::new(
            "Key accepted, but it cannot read your balance",
            format!("Talkmeter will not show the balance. {NOT_A_PROMISE}"),
        ),
        KeyCheck::Invalid => Notice::new(
            "ElevenLabs rejected this key",
            "Check that you copied all of it, or create a new one.",
        ),
        KeyCheck::NetworkBlocked => Notice::new(
            "ElevenLabs refused this connection",
            "The key may only work from some networks. Check its settings on ElevenLabs.",
        ),
        KeyCheck::Offline => Notice::new(
            "Could not reach ElevenLabs",
            "Check your internet connection. We could not test the key.",
        ),
        KeyCheck::ServiceDown => Notice::new(
            "ElevenLabs is having problems",
            "We could not test the key. Try again in a few minutes.",
        ),
        KeyCheck::RateLimited => Notice::new(
            "Too many requests",
            "We could not test the key. Wait a moment and try again.",
        ),
        KeyCheck::Unexpected => Notice::new(
            "ElevenLabs sent an answer we did not expect",
            "We could not tell if the key works. Try again later.",
        ),
        KeyCheck::NoKey => key_missing(),
        KeyCheck::KeychainFailed => keychain_failed(),
    }
}

pub fn key_missing() -> Notice {
    Notice::new(
        "Add an API key to start dictating",
        "Paste a key from your ElevenLabs account.",
    )
}

/// ElevenLabs lets each key do only some things. The key itself is right.
pub fn key_cannot_transcribe() -> Notice {
    Notice::new(
        "This key cannot transcribe",
        "Allow speech to text for it on ElevenLabs and test it again, or replace it.",
    )
}

pub fn not_a_key() -> Notice {
    Notice::new(
        "This does not look like an API key",
        "A key has no spaces or accents. Copy it again from ElevenLabs.",
    )
}

pub fn key_saved() -> Notice {
    Notice::new("Key saved", "Test it to see if ElevenLabs accepts it.")
}

pub fn key_removed() -> Notice {
    Notice::new("Key removed", "Add another one to dictate again.")
}

pub fn keychain_failed() -> Notice {
    Notice::new(
        "Could not use the macOS Keychain",
        "Nothing was changed. Unlock the Keychain and try again, or paste your key again.",
    )
}

/// Only an exact cost is bare. An unknown one never becomes a number.
pub fn cost(cost: Cost) -> String {
    amount(cost).unwrap_or_else(|| "Cost unavailable".into())
}

/// The cost, and where it came from when it is not exact.
pub fn cost_with_origin(value: Cost) -> String {
    let text = cost(value);
    match value {
        _ if amount(value).is_none() => text,
        Cost::Approximate(_) => format!("{text}, from balance change"),
        Cost::Estimated(_) => format!("{text}, from audio length"),
        Cost::Exact(_) | Cost::Free | Cost::Unknown => text,
    }
}

pub fn today(total: Cost) -> String {
    match (total, amount(total)) {
        (Cost::Free, _) => "Today: free".into(),
        (_, Some(amount)) => format!("Today: {amount}"),
        (_, None) => "Today: cost unavailable".into(),
    }
}

/// `None` when there is no number that makes sense to show.
fn amount(cost: Cost) -> Option<String> {
    match cost {
        Cost::Exact(value) => credits(value),
        Cost::Approximate(value) | Cost::Estimated(value) => {
            credits(value).map(|credits| format!("~{credits}"))
        }
        Cost::Free => Some("Free".into()),
        Cost::Unknown => None,
    }
}

fn credits(value: f64) -> Option<String> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    if value > 0.0 && value < 0.01 {
        return Some("<0.01 credits".into());
    }
    let rounded = format!("{value:.2}");
    let (whole, cents) = rounded.split_once('.').unwrap_or((&rounded, ""));
    let mut number = with_thousands(whole);
    let cents = cents.trim_end_matches('0');
    if !cents.is_empty() {
        number = format!("{number}.{cents}");
    }
    let unit = if number == "1" { "credit" } else { "credits" };
    Some(format!("{number} {unit}"))
}

fn with_thousands(digits: &str) -> String {
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub fn elapsed(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// "Hold Command + Option". Three keys or more get short names, to fit in a line.
pub fn hold(shortcut: Shortcut) -> String {
    let keys: Vec<_> = [
        (shortcut.command, "Command", "Cmd"),
        (shortcut.control, "Control", "Ctrl"),
        (shortcut.option, "Option", "Opt"),
        (shortcut.shift, "Shift", "Shift"),
    ]
    .into_iter()
    .filter(|(held, ..)| *held)
    .collect();
    let names: Vec<_> = keys
        .iter()
        .map(|(_, name, short)| if keys.len() > 2 { *short } else { *name })
        .collect();
    format!("Hold {}", names.join(" + "))
}

pub fn field(field: FieldStatus) -> &'static str {
    match field {
        FieldStatus::Active => "Will paste in the active field",
        FieldStatus::Inactive => "No text field, will copy",
        FieldStatus::Uncertain => "Text field unknown, will paste and copy",
    }
}

pub fn how_to_finish(mode: ListenMode) -> &'static str {
    match mode {
        ListenMode::Hold => "Release to finish",
        ListenMode::HandsFree => "Tap to finish, Esc to cancel",
    }
}

pub fn failure(kind: FailureKind) -> &'static str {
    match kind {
        FailureKind::InvalidApiKey => "Invalid API key",
        FailureKind::MissingPermission => "Key cannot transcribe",
        FailureKind::OutOfCredits => "Out of credits",
        FailureKind::RateLimited => "Too many requests",
        FailureKind::Offline => "No internet connection",
        FailureKind::TimedOut => "No response in 30 seconds",
        FailureKind::NotDelivered => "Could not copy the text",
        FailureKind::Other => "Transcription failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::balance::Balance;

    #[test]
    fn only_an_exact_cost_is_shown_bare() {
        assert_eq!(cost(Cost::Exact(12.0)), "12 credits");
        assert_eq!(cost(Cost::Approximate(12.0)), "~12 credits");
        assert_eq!(cost(Cost::Estimated(12.0)), "~12 credits");
    }

    #[test]
    fn an_unknown_cost_is_unavailable_and_never_zero() {
        assert_eq!(cost(Cost::Unknown), "Cost unavailable");
        assert_eq!(cost_with_origin(Cost::Unknown), "Cost unavailable");
        assert_eq!(today(Cost::Unknown), "Today: cost unavailable");
    }

    #[test]
    fn a_number_that_makes_no_sense_is_unavailable() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            for cost_of in [Cost::Exact, Cost::Approximate, Cost::Estimated] {
                assert_eq!(cost(cost_of(value)), "Cost unavailable");
            }
        }
    }

    #[test]
    fn a_free_provider_says_so() {
        assert_eq!(cost(Cost::Free), "Free");
        assert_eq!(today(Cost::Free), "Today: free");
    }

    #[test]
    fn credits_read_naturally() {
        assert_eq!(cost(Cost::Exact(1.0)), "1 credit");
        assert_eq!(cost(Cost::Exact(0.0)), "0 credits");
        assert_eq!(cost(Cost::Exact(0.5)), "0.5 credits");
        assert_eq!(cost(Cost::Exact(0.1 + 0.2)), "0.3 credits");
        assert_eq!(cost(Cost::Exact(12.345)), "12.35 credits");
        assert_eq!(cost(Cost::Estimated(1_234_567.0)), "~1,234,567 credits");
        assert_eq!(cost(Cost::Exact(999.999)), "1,000 credits");
    }

    #[test]
    fn a_tiny_cost_is_not_rounded_down_to_zero() {
        assert_eq!(cost(Cost::Exact(0.004)), "<0.01 credits");
        assert_eq!(cost(Cost::Estimated(0.004)), "~<0.01 credits");
    }

    #[test]
    fn a_cost_that_is_not_exact_says_where_it_came_from() {
        assert_eq!(cost_with_origin(Cost::Exact(12.0)), "12 credits");
        assert_eq!(
            cost_with_origin(Cost::Approximate(12.0)),
            "~12 credits, from balance change"
        );
        assert_eq!(
            cost_with_origin(Cost::Estimated(12.0)),
            "~12 credits, from audio length"
        );
    }

    #[test]
    fn the_total_of_the_day_keeps_the_mark() {
        assert_eq!(today(Cost::Exact(34.0)), "Today: 34 credits");
        assert_eq!(today(Cost::Approximate(34.0)), "Today: ~34 credits");
        assert_eq!(today(Cost::Estimated(34.0)), "Today: ~34 credits");
    }

    #[test]
    fn a_shortcut_is_named_by_its_keys() {
        let none = Shortcut {
            control: false,
            option: false,
            shift: false,
            command: false,
        };
        assert_eq!(
            hold(Shortcut {
                command: true,
                option: true,
                ..none
            }),
            "Hold Command + Option"
        );
        assert_eq!(
            hold(Shortcut {
                control: true,
                shift: true,
                ..none
            }),
            "Hold Control + Shift"
        );
        assert_eq!(
            hold(Shortcut {
                control: true,
                option: true,
                shift: true,
                command: true,
            }),
            "Hold Cmd + Ctrl + Opt + Shift"
        );
    }

    #[test]
    fn elapsed_time_counts_minutes_and_whole_seconds() {
        assert_eq!(elapsed(Duration::ZERO), "0:00");
        assert_eq!(elapsed(Duration::from_millis(7_999)), "0:07");
        assert_eq!(elapsed(Duration::from_secs(65)), "1:05");
        assert_eq!(elapsed(Duration::from_secs(600)), "10:00");
    }

    const EVERY_CHECK: [KeyCheck; 10] = [
        KeyCheck::Valid { balance: BALANCE },
        KeyCheck::ValidWithoutBalance,
        KeyCheck::Invalid,
        KeyCheck::NetworkBlocked,
        KeyCheck::Offline,
        KeyCheck::ServiceDown,
        KeyCheck::RateLimited,
        KeyCheck::Unexpected,
        KeyCheck::NoKey,
        KeyCheck::KeychainFailed,
    ];
    const BALANCE: Balance = Balance {
        used: 1_000,
        limit: 13_345,
        renews_at: None,
    };

    #[test]
    fn every_key_check_has_its_own_text_and_only_one_says_rejected() {
        let mut titles: Vec<_> = EVERY_CHECK.map(|check| key_check(check).title).into();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), EVERY_CHECK.len());
        for check in EVERY_CHECK {
            let says_rejected = key_check(check).title.contains("rejected");
            assert_eq!(says_rejected, check == KeyCheck::Invalid, "{check:?}");
        }
    }

    #[test]
    fn an_accepted_key_shows_the_balance_and_promises_nothing_else() {
        let valid = key_check(KeyCheck::Valid { balance: BALANCE });
        assert!(valid.detail.starts_with("12,345 credits left. "));
        for accepted in [
            KeyCheck::Valid { balance: BALANCE },
            KeyCheck::ValidWithoutBalance,
        ] {
            assert!(
                key_check(accepted)
                    .detail
                    .contains("cannot tell if the key may transcribe")
            );
        }
        let overdrawn = Balance {
            used: 2,
            limit: 1,
            renews_at: None,
        };
        assert!(
            !key_check(KeyCheck::Valid { balance: overdrawn })
                .detail
                .contains("credit")
        );
    }

    #[test]
    fn a_saved_key_shows_only_how_it_ends() {
        assert_eq!(saved_key(Some("1234")), "Saved key ending in 1234");
        assert_eq!(saved_key(None), "A key is saved");
    }

    #[test]
    fn every_failure_has_its_own_text() {
        assert_eq!(failure(FailureKind::InvalidApiKey), "Invalid API key");
        assert_eq!(
            failure(FailureKind::MissingPermission),
            "Key cannot transcribe"
        );
        assert_eq!(
            failure(FailureKind::NotDelivered),
            "Could not copy the text"
        );
        assert_eq!(failure(FailureKind::OutOfCredits), "Out of credits");
        assert_eq!(failure(FailureKind::RateLimited), "Too many requests");
        assert_eq!(failure(FailureKind::Offline), "No internet connection");
        assert_eq!(failure(FailureKind::TimedOut), "No response in 30 seconds");
        assert_eq!(
            failure(FailureKind::NotDelivered),
            "Could not copy the text"
        );
        assert_eq!(failure(FailureKind::Other), "Transcription failed");
    }
}
