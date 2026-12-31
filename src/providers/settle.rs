//! Finds out what a phrase cost, after its text is already in place.

use std::time::Duration;

use super::Transcriber;
use crate::core::balance::{self, Balance};
use crate::core::cost::Cost;

/// Waits before each look at the balance. The documentation does not say how
/// long a request takes to show up there.
const LOOKS: [Duration; 4] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settled {
    pub cost: Cost,
    /// The balance after the phrase, when it could be read.
    pub balance: Option<Balance>,
}

/// Tries the sources from the most to the least certain: what the answer
/// reported, the change in the balance, and the length of the audio.
///
/// This can take several seconds, so call it after the paste.
pub async fn settle_cost(
    provider: &dyn Transcriber,
    reported: Cost,
    before: Option<Balance>,
    audio: Duration,
    credits_per_hour: Option<f64>,
) -> Settled {
    if reported != Cost::Unknown {
        let balance = provider.balance().await.ok().flatten();
        return Settled {
            cost: reported,
            balance,
        };
    }

    let mut balance = None;
    for wait in LOOKS {
        tokio::time::sleep(wait).await;
        let Ok(Some(now)) = provider.balance().await else {
            continue;
        };
        balance = Some(now);
        let Some(before) = before else {
            break;
        };
        if let Some(spent) = now.spent_since(&before) {
            return Settled {
                cost: Cost::Approximate(spent),
                balance,
            };
        }
    }

    let cost = credits_per_hour.map_or(Cost::Unknown, |rate| {
        Cost::Estimated(balance::estimate(audio, rate))
    });
    Settled { cost, balance }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use futures::FutureExt;
    use futures::future::BoxFuture;

    use super::*;
    use crate::core::audio::AudioClip;
    use crate::providers::{ProviderError, ProviderId, TranscribeOptions, Transcript};

    type Answer = Result<Option<Balance>, ProviderError>;

    /// Answers the balance from a list. The last answer repeats.
    struct Account(Mutex<Vec<Answer>>, Mutex<u32>);

    impl Account {
        fn new(answers: &[Answer]) -> Self {
            let mut answers = answers.to_vec();
            answers.reverse();
            Self(Mutex::new(answers), Mutex::new(0))
        }

        fn looks(&self) -> u32 {
            *self.1.lock().unwrap()
        }
    }

    impl Transcriber for Account {
        fn id(&self) -> ProviderId {
            ProviderId::ElevenLabs
        }

        fn transcribe<'a>(
            &'a self,
            _: &'a AudioClip,
            _: &'a TranscribeOptions,
        ) -> BoxFuture<'a, Result<Transcript, ProviderError>> {
            unreachable!("finding the cost must never send audio")
        }

        fn balance(&self) -> BoxFuture<'_, Answer> {
            *self.1.lock().unwrap() += 1;
            let mut answers = self.0.lock().unwrap();
            let next = if answers.len() > 1 {
                answers.pop().unwrap()
            } else {
                answers[0]
            };
            async move { next }.boxed()
        }
    }

    const HALF_HOUR: Duration = Duration::from_secs(1_800);
    const RATE: Option<f64> = Some(1_000.0);

    fn used(used: i64) -> Balance {
        Balance {
            used,
            limit: 10_000,
            renews_at: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_reported_cost_wins_and_the_balance_is_refreshed_once() {
        let account = Account::new(&[Ok(Some(used(20)))]);
        let settled =
            settle_cost(&account, Cost::Exact(7.0), Some(used(10)), HALF_HOUR, RATE).await;
        assert_eq!(settled.cost, Cost::Exact(7.0));
        assert_eq!(settled.balance, Some(used(20)));
        assert_eq!(account.looks(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_balance_is_read_until_it_changes() {
        let account = Account::new(&[
            Ok(Some(used(10))),
            Err(ProviderError::Offline),
            Ok(Some(used(22))),
        ]);
        let settled = settle_cost(&account, Cost::Unknown, Some(used(10)), HALF_HOUR, RATE).await;
        assert_eq!(settled.cost, Cost::Approximate(12.0));
        assert_eq!(settled.balance, Some(used(22)));
        assert_eq!(account.looks(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_balance_that_never_changes_falls_back_to_the_length() {
        let account = Account::new(&[Ok(Some(used(10)))]);
        let settled = settle_cost(&account, Cost::Unknown, Some(used(10)), HALF_HOUR, RATE).await;
        assert_eq!(settled.cost, Cost::Estimated(500.0));
        assert_eq!(account.looks(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_balance_from_before_there_is_nothing_to_compare() {
        let account = Account::new(&[Ok(Some(used(10)))]);
        let settled = settle_cost(&account, Cost::Unknown, None, HALF_HOUR, RATE).await;
        assert_eq!(settled.cost, Cost::Estimated(500.0));
        assert_eq!(settled.balance, Some(used(10)));
        assert_eq!(account.looks(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn when_no_source_works_the_cost_is_unknown_and_not_zero() {
        for answer in [Err(ProviderError::MissingPermission), Ok(None)] {
            let account = Account::new(&[answer]);
            let settled =
                settle_cost(&account, Cost::Unknown, Some(used(10)), HALF_HOUR, None).await;
            assert_eq!(settled.cost, Cost::Unknown);
            assert_eq!(settled.balance, None);
        }
    }
}
