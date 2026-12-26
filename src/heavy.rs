//! Turns for work that keeps a processor busy, so that no application takes all of them from the others.

use std::{collections::HashMap, num::NonZero, panic::resume_unwind, sync::LazyLock, thread::available_parallelism, time::Duration};

use tokio::{
    sync::{Semaphore, SemaphorePermit},
    task::spawn_blocking,
    time::timeout,
};
use tracing::Span;

use crate::{domain::Domain, error::AppError};

/// How long work may wait for its turn.
const PATIENCE: Duration = Duration::from_secs(3);
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(3);
/// With fewer turns, one application could take all of them.
const MIN_TURNS: usize = 2;
/// Each takes much memory on purpose.
const PASSWORDS_AT_ONCE: usize = 2;
const PAGES_AT_ONCE: usize = 1;
const LARGE_AT_ONCE: usize = 1;

/// What kind of work waits for its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// As many as there are processors. Each application leaves one of them to the others.
    Shared,
    /// Work that takes much memory. Only one of these runs at a time, next to those that are shared.
    Large,
    /// Deriving a key from a password with which a game signs in. These have turns of their own, so that games do not wait for other work.
    Password,
    /// Deriving a key from a password that came from a page, whatever the page does with it. These take the turns of `Password`, but
    /// only one at a time for all applications together, so that games can always sign in.
    Page,
}

/// Nobody had time for the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl From<Busy> for AppError {
    fn from(_: Busy) -> Self {
        Self::ServiceUnavailable(RETRY_AFTER)
    }
}

struct Turns {
    all: Semaphore,
    large: Semaphore,
    passwords: Semaphore,
    pages: Semaphore,
    /// How much each application may do at once.
    apps: HashMap<Domain, Semaphore>,
}

static TURNS: LazyLock<Turns> = LazyLock::new(|| Turns::new(available_parallelism().map_or(1, NonZero::get)));

/// Does something that takes longer than a millisecond in the background, as soon as it is its turn. The work ends even when nobody
/// waits for it anymore, and keeps its turn until then.
pub async fn run<T: Send + 'static>(domain: Domain, lane: Lane, work: impl FnOnce() -> T + Send + 'static) -> Result<T, Busy> {
    TURNS.run(domain, lane, work).await
}

impl Turns {
    fn new(processors: usize) -> Self {
        let all = processors.max(MIN_TURNS);
        Self {
            all: Semaphore::new(all),
            large: Semaphore::new(LARGE_AT_ONCE),
            passwords: Semaphore::new(PASSWORDS_AT_ONCE),
            pages: Semaphore::new(PAGES_AT_ONCE),
            apps: <Domain as strum::IntoEnumIterator>::iter()
                .map(|domain| (domain, Semaphore::new(all - 1)))
                .collect(),
        }
    }

    async fn run<T: Send + 'static>(
        &'static self,
        domain: Domain,
        lane: Lane,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Busy> {
        let Ok(turn) = timeout(PATIENCE, self.turn(domain, lane)).await else {
            tracing::warn!(app = domain.name(), ?lane, "work waited too long for its turn");
            return Err(Busy);
        };
        let span = Span::current();
        let work = move || {
            let _turn = turn;
            span.in_scope(work)
        };
        match spawn_blocking(work).await {
            Ok(result) => Ok(result),
            Err(error) => resume_unwind(error.into_panic()),
        }
    }

    /// Waits for the application first, so that what waits for it does not hold what others need.
    async fn turn(&self, domain: Domain, lane: Lane) -> [Option<SemaphorePermit<'_>>; 3] {
        if matches!(lane, Lane::Password | Lane::Page) {
            let page = if lane == Lane::Page { Some(take(&self.pages).await) } else { None };
            return [page, Some(take(&self.passwords).await), None];
        }
        let own = take(&self.apps[&domain]).await;
        let large = if lane == Lane::Large { Some(take(&self.large).await) } else { None };
        [Some(own), large, Some(take(&self.all).await)]
    }
}

async fn take(semaphore: &Semaphore) -> SemaphorePermit<'_> {
    semaphore.acquire().await.expect("nothing closes this")
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};

    use tokio::task::JoinHandle;

    use super::*;

    const LANES: [Lane; 4] = [Lane::Shared, Lane::Large, Lane::Password, Lane::Page];

    /// Work that goes on until the sender is dropped.
    fn occupy(turns: &'static Turns, domain: Domain, lane: Lane) -> (Sender<()>, JoinHandle<Result<(), Busy>>) {
        let (finish, finished) = channel::<()>();
        let work = tokio::spawn(turns.run(domain, lane, move || {
            let _ = finished.recv();
        }));
        (finish, work)
    }

    #[tokio::test]
    async fn leaves_a_turn_to_the_other_applications() {
        for processors in [1, 2] {
            let turns: &Turns = Box::leak(Box::new(Turns::new(processors)));
            let (finish, first) = occupy(turns, Domain::Rbms, Lane::Shared);
            tokio::task::yield_now().await;
            assert_eq!(turns.run(Domain::Trip, Lane::Shared, || 1).await, Ok(1));
            assert_eq!(turns.run(Domain::Rbms, Lane::Shared, || 1).await, Err(Busy));
            drop(finish);
            assert_eq!(first.await.unwrap(), Ok(()));
            assert_eq!(turns.run(Domain::Rbms, Lane::Shared, || 1).await, Ok(1));
        }
    }

    #[tokio::test]
    async fn games_sign_in_while_pages_wait() {
        let turns: &Turns = Box::leak(Box::new(Turns::new(1)));
        let (finish, _) = occupy(turns, Domain::Iidx, Lane::Page);
        tokio::task::yield_now().await;
        assert_eq!(turns.run(Domain::Rbms, Lane::Page, || 1).await, Err(Busy));
        assert_eq!(turns.run(Domain::Rbms, Lane::Password, || 1).await, Ok(1));
        drop(finish);
        assert_eq!(turns.run(Domain::Rbms, Lane::Page, || 1).await, Ok(1));

        // Games may use both turns.
        let (_first, _) = occupy(turns, Domain::Rbms, Lane::Password);
        let (_second, _) = occupy(turns, Domain::Rbms, Lane::Password);
        tokio::task::yield_now().await;
        assert_eq!(turns.run(Domain::Rbms, Lane::Page, || 1).await, Err(Busy));
    }

    #[tokio::test]
    async fn signs_in_while_other_work_is_going_on() {
        let turns: &Turns = Box::leak(Box::new(Turns::new(2)));
        let (_first, _) = occupy(turns, Domain::Rbms, Lane::Large);
        let (_second, _) = occupy(turns, Domain::Trip, Lane::Shared);
        tokio::task::yield_now().await;
        assert_eq!(turns.run(Domain::Rbms, Lane::Password, || 1).await, Ok(1));
        assert_eq!(turns.run(Domain::Iidx, Lane::Shared, || 1).await, Err(Busy));
    }

    #[tokio::test]
    async fn gives_a_turn_back_after_a_panic() {
        let turns: &Turns = Box::leak(Box::new(Turns::new(1)));
        for lane in LANES {
            let work = tokio::spawn(turns.run(Domain::Iidx, lane, || panic!("on purpose")));
            assert!(work.await.unwrap_err().is_panic());
            assert_eq!(turns.run(Domain::Iidx, lane, || 1).await, Ok(1));
        }
    }
}
