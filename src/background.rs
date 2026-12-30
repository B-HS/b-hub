use std::{
    collections::BTreeMap,
    future::Future,
    panic::{AssertUnwindSafe, resume_unwind},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use futures_util::FutureExt;
use sentry::{Hub, SentryFutureExt};
use tokio::{
    sync::SetOnce,
    task::JoinHandle,
    time::{Instant, timeout},
};
use tokio_util::task::TaskTracker;
use tracing::Instrument;

use crate::panic;

/// Runs work that a response does not need to wait for, such as usage records. Its records name the request that started it.
#[derive(Clone, Default)]
pub struct Background {
    tasks: TaskTracker,
    running: Running,
    closed_at: Arc<SetOnce<Instant>>,
}

/// Locks something that stays right whatever happened to those who had locked it before.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How often each kind of work is running.
#[derive(Clone, Default)]
struct Running(Arc<Mutex<BTreeMap<&'static str, usize>>>);

/// Counts work until it ends, however that happens.
struct Counted {
    name: &'static str,
    running: Running,
}

impl Running {
    fn counts(&self) -> MutexGuard<'_, BTreeMap<&'static str, usize>> {
        lock(&self.0)
    }

    fn begin(&self, name: &'static str) -> Counted {
        *self.counts().entry(name).or_default() += 1;
        Counted {
            name,
            running: self.clone(),
        }
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let mut counts = self.running.counts();
        match counts.get_mut(self.name) {
            Some(count) if *count > 1 => *count -= 1,
            _ => drop(counts.remove(self.name)),
        }
    }
}

impl Background {
    /// Runs a database write whose failure is logged instead of reported to the client.
    pub fn write(&self, name: &'static str, write: impl Future<Output = sqlx::Result<()>> + Send + 'static) {
        self.spawn(name, async move {
            if let Err(error) = write.await {
                tracing::error!(%error, name, "background write failed");
            }
        });
    }

    pub fn spawn(&self, name: &'static str, work: impl Future<Output = ()> + Send + 'static) {
        self.start(name, async move {
            if let Err(panic) = AssertUnwindSafe(work).catch_unwind().await {
                tracing::error!(name, panic = panic::message(&*panic), "background work panicked");
            }
        });
    }

    /// Runs work to its end, even when the client that waits for the result disconnects.
    pub async fn complete<T: Send + 'static>(&self, name: &'static str, work: impl Future<Output = T> + Send + 'static) -> T {
        match self.start(name, work).await {
            Ok(result) => result,
            // Whoever waits for the work reports its panic, as if it had been part of the request.
            Err(error) => resume_unwind(error.into_panic()),
        }
    }

    fn start<T: Send + 'static>(&self, name: &'static str, work: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
        let counted = self.running.begin(name);
        let work = async move {
            let _counted = counted;
            work.await
        };
        self.tasks.spawn(work.in_current_span().bind_hub(Hub::current()))
    }

    /// How often each kind of work is running now.
    pub fn running(&self) -> BTreeMap<&'static str, usize> {
        self.running.counts().clone()
    }

    /// Says that the server is about to end. What takes long should not begin anymore.
    pub fn close(&self) {
        self.tasks.close();
        // The first time counts.
        drop(self.closed_at.set(Instant::now()));
    }

    /// Waits until the server is about to end, and tells since when.
    pub async fn closed_at(&self) -> Instant {
        *self.closed_at.wait().await
    }

    pub fn is_closing(&self) -> bool {
        self.tasks.is_closed()
    }

    /// Waits until everything that was started has finished, but no longer than this. What is left is named in the log.
    pub async fn finish(&self, limit: Duration) {
        self.close();
        if timeout(limit, self.tasks.wait()).await.is_err() {
            tracing::warn!(running = ?self.running(), "background work was cut off");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    #[tokio::test]
    async fn forgets_work_that_ended_or_panicked() {
        let background = Background::default();
        background.spawn("ends", async {});
        background.spawn("panics", async { panic!("on purpose") });
        assert_eq!(background.running(), BTreeMap::from([("ends", 1), ("panics", 1)]));
        background.finish(LONG).await;
        assert!(background.running().is_empty());
    }

    #[tokio::test]
    async fn finishes_what_was_started_before_and_after_it_closed() {
        let background = Background::default();
        assert!(!background.is_closing());
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        background.spawn("before", async { finished.await.unwrap() });
        background.close();
        assert!(background.is_closing());
        background.spawn("after", async { finish.send(()).unwrap() });
        background.finish(LONG).await;
        assert!(background.running().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_wait_forever() {
        let background = Background::default();
        background.spawn("never ends", pending());
        background.finish(LONG).await;
        assert_eq!(background.running(), BTreeMap::from([("never ends", 1)]));
    }

    #[tokio::test]
    async fn hands_a_panic_to_whoever_waits() {
        let background = Background::default();
        let waiting = background.complete("panics", async { panic!("on purpose") });
        let panic = AssertUnwindSafe(waiting).catch_unwind().await.unwrap_err();
        assert_eq!(panic::message(&*panic), "on purpose");
    }
}
