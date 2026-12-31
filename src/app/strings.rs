//! Every text of the interface, in English.
//!
//! Nothing else in the crate spells out a sentence for the user, so a
//! translation only has to touch this file.

use std::time::Duration;

use crate::{
    core::{
        cost::Cost,
        overlay::{FailureKind, FieldStatus, ListenMode},
    },
    session::StartError,
};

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
        FailureKind::OutOfCredits => "Out of credits",
        FailureKind::RateLimited => "Too many requests",
        FailureKind::Offline => "No internet connection",
        FailureKind::TimedOut => "No response in 30 seconds",
        FailureKind::NotDelivered => "Could not copy the text",
        FailureKind::Other => "Transcription failed",
    }
}

/// Printed in the terminal, because there is no window yet.
pub fn start_error(error: &StartError) -> String {
    match error {
        StartError::AccessibilityNotGranted => "Talkmeter needs the Accessibility permission. \
            Turn it on in System Settings > Privacy & Security > Accessibility, \
            for the app you started Talkmeter from, and run it again."
            .into(),
        StartError::Listener(reason) => format!("The shortcut could not start: {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn elapsed_time_counts_minutes_and_whole_seconds() {
        assert_eq!(elapsed(Duration::ZERO), "0:00");
        assert_eq!(elapsed(Duration::from_millis(7_999)), "0:07");
        assert_eq!(elapsed(Duration::from_secs(65)), "1:05");
        assert_eq!(elapsed(Duration::from_secs(600)), "10:00");
    }

    #[test]
    fn every_failure_has_its_own_text() {
        assert_eq!(failure(FailureKind::InvalidApiKey), "Invalid API key");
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
