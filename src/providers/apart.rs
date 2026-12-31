//! Runs network code for callers that have no Tokio, such as the window.

use std::pin::pin;
use std::thread;

use futures::FutureExt;
use futures::channel::oneshot;
use futures::future::{BoxFuture, Either, select};

/// Starts the work at once on a thread of its own.
///
/// Dropping the future stops the work. The answer is `None` only when the
/// system refused the thread or the work panicked.
pub(crate) fn on_own_thread<T, F, W>(work: F) -> BoxFuture<'static, Option<T>>
where
    T: Send + 'static,
    F: FnOnce() -> W + Send + 'static,
    W: Future<Output = T>,
{
    let (mut sender, answer) = oneshot::channel();
    let spawned = thread::Builder::new().spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                log::error!("could not start the network runtime: {error}");
                return;
            }
        };
        let done = runtime.block_on(async {
            match select(pin!(work()), sender.cancellation()).await {
                Either::Left((done, _)) => Some(done),
                Either::Right(_) => None,
            }
        });
        if let Some(done) = done {
            // It only fails when nobody waits any more.
            let _ = sender.send(done);
        }
    });
    if let Err(error) = spawned {
        log::error!("could not start the network thread: {error}");
    }
    answer.map(Result::ok).boxed()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use futures::executor::block_on;

    use super::*;

    #[test]
    fn the_answer_reaches_a_caller_without_tokio() {
        let answer = on_own_thread(|| async {
            tokio::time::sleep(Duration::from_millis(1)).await;
            7
        });
        assert_eq!(block_on(answer), Some(7));
    }

    #[test]
    fn giving_up_stops_the_work() {
        struct Tell(mpsc::Sender<()>);
        impl Drop for Tell {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let (stopped, wait_for_stop) = mpsc::channel();
        let (started, wait_for_start) = mpsc::channel();
        let answer = on_own_thread(move || async move {
            let _tell = Tell(stopped);
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        });
        let patience = Duration::from_secs(20);
        wait_for_start.recv_timeout(patience).unwrap();
        drop(answer);
        wait_for_stop.recv_timeout(patience).unwrap();
    }
}
