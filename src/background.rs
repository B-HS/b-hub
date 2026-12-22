use std::future::Future;

use tokio_util::task::TaskTracker;

/// Runs work that a response does not need to wait for, such as usage records.
#[derive(Clone, Default)]
pub struct Background(TaskTracker);

impl Background {
    /// Runs a database write whose failure is logged instead of reported to the client.
    pub fn write(&self, name: &'static str, write: impl Future<Output = sqlx::Result<()>> + Send + 'static) {
        self.0.spawn(async move {
            if let Err(error) = write.await {
                tracing::error!(%error, name, "background write failed");
            }
        });
    }

    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn(work);
    }

    /// Runs work to its end, even when the client that waits for the result disconnects.
    pub async fn complete<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> T {
        self.0.spawn(work).await.expect("the work neither panics nor is cancelled")
    }

    /// Waits until everything that was started has finished.
    pub async fn finish(&self) {
        self.0.close();
        self.0.wait().await;
    }
}
