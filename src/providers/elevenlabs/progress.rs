//! Tells a slow upload from a silent server.
//!
//! Ten minutes of speech are 19 MB, which can take more than 30 seconds to
//! send. A plain timeout would give up on it, so the time counts from the last
//! sign of life instead.

use std::convert::Infallible;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::stream;
use reqwest::Body;
use tokio::time::{Instant, timeout_at};

const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub(super) struct Progress(Arc<Mutex<Instant>>);

impl Progress {
    pub(super) fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    pub(super) fn touch(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn last(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A body that marks progress each time the connection takes a piece.
    pub(super) fn body(&self, bytes: Vec<u8>) -> Body {
        let progress = self.clone();
        let chunks: Vec<_> = bytes.chunks(CHUNK).map(<[u8]>::to_vec).collect();
        Body::wrap_stream(stream::iter(chunks.into_iter().map(move |chunk| {
            progress.touch();
            Ok::<_, Infallible>(chunk)
        })))
    }

    /// Runs `work`, or returns `None` after `patience` without progress.
    pub(super) async fn guard<T>(
        &self,
        patience: Duration,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        let mut work = pin!(work);
        loop {
            let deadline = self.last() + patience;
            if let Ok(done) = timeout_at(deadline, &mut work).await {
                return Some(done);
            }
            if self.last() + patience <= deadline {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(30);

    #[tokio::test(start_paused = true)]
    async fn silence_ends_the_wait() {
        let start = Instant::now();
        let never = std::future::pending::<()>();
        assert_eq!(Progress::new().guard(PATIENCE, never).await, None);
        assert_eq!(start.elapsed().as_secs(), 30);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_upload_that_moves_is_not_silence() {
        let progress = Progress::new();
        let upload = async {
            for _ in 0..10 {
                sleep(Duration::from_secs(20)).await;
                progress.touch();
            }
            sleep(Duration::from_secs(29)).await;
        };
        assert_eq!(progress.guard(PATIENCE, upload).await, Some(()));
    }
}
