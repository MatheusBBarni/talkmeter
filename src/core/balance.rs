//! Cost worked out from the account balance or from the length of the audio.

use std::time::Duration;

/// Credits of the account in the current billing period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Balance {
    pub used: i64,
    pub limit: i64,
    /// When the used credits go back to zero, in Unix seconds.
    pub renews_at: Option<i64>,
}

impl Balance {
    pub fn remaining(&self) -> i64 {
        self.limit - self.used
    }

    /// Credits spent since `before`, or `None` when the two cannot be compared
    /// or nothing was spent yet.
    ///
    /// Everything else that uses the same account counts too, so this is never
    /// better than approximate.
    pub fn spent_since(&self, before: &Balance) -> Option<f64> {
        let same_period = self.renews_at == before.renews_at;
        let spent = self.used - before.used;
        (same_period && spent > 0).then_some(spent as f64)
    }
}

/// Credits for a recording of this length.
///
/// ElevenLabs charges at least one credit per request, according to its
/// [changelog](https://elevenlabs.io/docs/changelog).
pub fn estimate(audio: Duration, credits_per_hour: f64) -> f64 {
    (audio.as_secs_f64() / 3_600.0 * credits_per_hour).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: Balance = Balance {
        used: 1_000,
        limit: 10_000,
        renews_at: Some(1_738_356_858),
    };

    #[test]
    fn the_balance_is_the_limit_minus_what_was_used() {
        assert_eq!(BEFORE.remaining(), 9_000);
    }

    #[test]
    fn the_difference_between_two_balances_is_what_was_spent() {
        let after = Balance {
            used: 1_012,
            ..BEFORE
        };
        assert_eq!(after.spent_since(&BEFORE), Some(12.0));
    }

    #[test]
    fn an_unchanged_balance_does_not_mean_free() {
        assert_eq!(BEFORE.spent_since(&BEFORE), None);
    }

    #[test]
    fn balances_of_different_periods_are_not_compared() {
        let renewed = Balance {
            used: 5_000,
            renews_at: Some(1_741_000_000),
            ..BEFORE
        };
        assert_eq!(renewed.spent_since(&BEFORE), None);
        let reset = Balance { used: 3, ..BEFORE };
        assert_eq!(reset.spent_since(&BEFORE), None);
    }

    #[test]
    fn the_estimate_follows_the_length_with_a_floor_of_one_credit() {
        assert_eq!(estimate(Duration::from_secs(1_800), 1_000.0), 500.0);
        assert_eq!(estimate(Duration::from_secs(1), 1_000.0), 1.0);
    }
}
