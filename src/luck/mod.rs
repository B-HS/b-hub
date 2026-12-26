mod copy;
mod dhlottery;
mod schedule;
mod store;
#[cfg(test)]
pub mod testing;

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    ops::RangeInclusive,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::TimeDelta;
use futures_util::{
    FutureExt,
    future::{BoxFuture, Shared, try_join_all},
};
use moka::sync::Cache;
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    error::{AppError, Result},
    services::Services,
    time::Timestamp,
};

pub use copy::{ResultSource, copy_results};
pub use store::{Episode, LuckResult};

/// The draws that visitors may ask for.
pub const EPISODES: RangeInclusive<i32> = 1..=9999;
/// How many results a page shows.
pub const RECENT_DRAWS: i32 = 20;

/// More than there will be for years.
const MAX_KEPT_RESULTS: u64 = 2000;
/// Results do not change, except when somebody corrects one in the database.
const KEPT_FOR: Duration = Duration::from_hours(1);
const MAX_CONCURRENT_QUESTIONS: usize = 5;
const MAX_FILLED_DRAWS: usize = 5;
/// How long the lottery is not asked for the same draw again.
const RETRY_INTERVAL: TimeDelta = TimeDelta::seconds(30);

type Clock = Arc<dyn Fn() -> Timestamp + Send + Sync>;
type Found = Result<Option<LuckResult>, Arc<sqlx::Error>>;
type Search = Shared<BoxFuture<'static, Found>>;

/// The results of the lottery. Those that are missing are fetched from its operator when somebody asks for them.
#[derive(Clone)]
pub struct Luck(Arc<Inner>);

struct Inner {
    services: Services,
    clock: Clock,
    kept: Cache<i32, LuckResult>,
    /// What several requests wait for together.
    searches: Mutex<HashMap<i32, Search>>,
    /// When the lottery was asked for draws that are still missing.
    asked_at: Mutex<HashMap<i32, Timestamp>>,
    turns: Arc<Semaphore>,
}

/// What a page shows.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draws {
    /// The draw whose result should be known by now, even if it is not.
    pub latest_episode: i32,
    pub result: Option<LuckResult>,
    /// The results up to that one, which comes first.
    pub recent_results: Vec<LuckResult>,
}

/// Which of the recent results are still missing.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingDraws {
    latest_episode: i32,
    missing: Vec<i32>,
}

/// Ends a search, however it goes.
struct Searching {
    luck: Luck,
    episode: i32,
}

impl Drop for Searching {
    fn drop(&mut self) {
        self.luck.searches().remove(&self.episode);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(error: Arc<sqlx::Error>) -> AppError {
    AppError::InternalError(error.into())
}

impl Luck {
    pub fn new(services: Services) -> Self {
        Self::with_clock(services, Arc::new(Timestamp::now))
    }

    fn with_clock(services: Services, clock: Clock) -> Self {
        Self(Arc::new(Inner {
            services,
            clock,
            kept: Cache::builder().max_capacity(MAX_KEPT_RESULTS).time_to_live(KEPT_FOR).build(),
            searches: Mutex::default(),
            asked_at: Mutex::default(),
            turns: Arc::new(Semaphore::new(MAX_CONCURRENT_QUESTIONS)),
        }))
    }

    /// The result of a draw and the recent ones up to it.
    pub async fn draws(&self, episode: i32, recent: i32) -> Result<Draws> {
        let result = self.result(episode).await?;
        self.with_recent(self.latest_episode(), result, recent).await
    }

    /// The latest result, which is the one before until the lottery publishes the next.
    pub async fn latest_draws(&self, recent: i32) -> Result<Draws> {
        let latest_episode = self.latest_episode();
        let result = match self.result(latest_episode).await? {
            Some(result) => Some(result),
            None => self.result(latest_episode - 1).await?,
        };
        self.with_recent(latest_episode, result, recent).await
    }

    async fn with_recent(&self, latest_episode: i32, result: Option<LuckResult>, recent: i32) -> Result<Draws> {
        let recent_results = match &result {
            Some(result) if recent > 0 => self.results_until(result.episode_id, recent).await?,
            _ => Vec::new(),
        };
        Ok(Draws {
            latest_episode,
            result,
            recent_results,
        })
    }

    pub async fn episodes(&self, limit: u32, offset: u32) -> Result<Vec<Episode>> {
        Ok(store::episodes(&self.0.services.database, limit, offset).await?)
    }

    /// Fetches missing results before anybody asks for them, as many as a visit to the first page would.
    #[allow(dead_code, reason = "the scheduled jobs that call this are not part of this server yet")]
    pub async fn fill(&self) -> Result<MissingDraws> {
        self.latest_draws(RECENT_DRAWS).await?;
        self.missing().await
    }

    /// Finds out which of the recent results are missing without asking the lottery.
    pub async fn missing(&self) -> Result<MissingDraws> {
        let latest_episode = self.latest_episode();
        let first = first_of(latest_episode, RECENT_DRAWS);
        let stored = store::results(&self.0.services.database, first, latest_episode).await?;
        Ok(MissingDraws {
            latest_episode,
            missing: missing_between(first, latest_episode, &stored).collect(),
        })
    }

    fn latest_episode(&self) -> i32 {
        schedule::latest_episode((self.0.clock)())
    }

    async fn result(&self, episode: i32) -> Result<Option<LuckResult>> {
        if !EPISODES.contains(&episode) {
            return Ok(None);
        }
        let search = {
            let mut searches = self.searches();
            match self.known(episode, &searches) {
                Some(known) => known,
                None => self.search(&mut searches, episode, self.clone().find(episode)),
            }
        };
        search.await.map_err(failed)
    }

    /// Lists the results of so many draws up to this one, and fetches some of those that are missing.
    async fn results_until(&self, episode: i32, count: i32) -> Result<Vec<LuckResult>> {
        let first = first_of(episode, count);
        let mut results = store::results(&self.0.services.database, first, episode).await?;
        let missing = missing_between(first, episode, &results).take(MAX_FILLED_DRAWS);
        let searches: Vec<_> = missing.filter_map(|episode| self.fill_in(episode)).collect();
        let found = try_join_all(searches).await.map_err(failed)?;
        results.extend(found.into_iter().flatten());
        results.sort_by_key(|result| std::cmp::Reverse(result.episode_id));
        Ok(results)
    }

    /// Fetches a result that is not stored, unless the lottery is busy with other questions already.
    fn fill_in(&self, episode: i32) -> Option<Search> {
        let mut searches = self.searches();
        if let Some(known) = self.known(episode, &searches) {
            return Some(known);
        }
        if !self.may_ask(episode) {
            return None;
        }
        let turn = self.0.turns.clone().try_acquire_owned().ok()?;
        Some(self.search(&mut searches, episode, self.clone().fetch(episode, turn).map(Ok)))
    }

    /// What is in memory or what others wait for.
    fn known(&self, episode: i32, searches: &HashMap<i32, Search>) -> Option<Search> {
        match self.0.kept.get(&episode) {
            Some(result) => Some(async { Ok(Some(result)) }.boxed().shared()),
            None => searches.get(&episode).cloned(),
        }
    }

    /// Starts a search that others may wait for as well. It goes on when all of them are gone, so that nothing is fetched in vain.
    fn search(&self, searches: &mut HashMap<i32, Search>, episode: i32, find: impl Future<Output = Found> + Send + 'static) -> Search {
        let (luck, background) = (self.clone(), self.0.services.background.clone());
        let work = async move {
            let _searching = Searching { luck, episode };
            find.await
        };
        let search = async move { background.complete("luck-result", work).await }.boxed().shared();
        searches.insert(episode, search.clone());
        // It starts when it is first asked, which must not depend on what else the caller waits for.
        drop(search.clone().now_or_never());
        search
    }

    async fn find(self, episode: i32) -> Found {
        let stored = store::results(&self.0.services.database, episode, episode).await?;
        if let Some(stored) = stored.into_iter().next() {
            return Ok(Some(self.keep(stored)));
        }
        if !self.may_ask(episode) {
            return Ok(None);
        }
        let turn = self.0.turns.clone().acquire_owned().await.expect("the turns never end");
        Ok(self.fetch(episode, turn).await)
    }

    /// Asks the lottery and stores its answer. A failure means that there is no result yet.
    async fn fetch(self, episode: i32, turn: OwnedSemaphorePermit) -> Option<LuckResult> {
        self.note_question(episode);
        let answer = dhlottery::fetch(&self.0.services.outbound, episode).await;
        drop(turn);
        let result = match answer {
            Ok(result) => result?,
            Err(error) if error.is_lasting() => {
                tracing::error!(%error, episode, "a lottery result could not be read");
                return None;
            }
            Err(error) => {
                tracing::warn!(%error, episode, "a lottery result could not be fetched");
                return None;
            }
        };
        match store::save(&self.0.services.database, &result).await {
            Ok(saved) => {
                lock(&self.0.asked_at).remove(&episode);
                Some(self.keep(saved))
            }
            Err(error) => {
                tracing::error!(%error, episode, "a lottery result could not be stored");
                None
            }
        }
    }

    fn keep(&self, result: LuckResult) -> LuckResult {
        self.0.kept.insert(result.episode_id, result.clone());
        result
    }

    fn may_ask(&self, episode: i32) -> bool {
        let now = (self.0.clock)();
        let was_asked = lock(&self.0.asked_at)
            .get(&episode)
            .is_some_and(|asked_at| now - *asked_at < RETRY_INTERVAL);
        schedule::has_draw_started(episode, now) && !was_asked
    }

    fn note_question(&self, episode: i32) {
        let now = (self.0.clock)();
        let mut asked_at = lock(&self.0.asked_at);
        asked_at.retain(|_, asked_at| now - *asked_at < RETRY_INTERVAL);
        asked_at.insert(episode, now);
    }

    fn searches(&self) -> MutexGuard<'_, HashMap<i32, Search>> {
        lock(&self.0.searches)
    }
}

fn first_of(last: i32, count: i32) -> i32 {
    (last - count + 1).max(*EPISODES.start())
}

/// The draws without a result, the latest first.
fn missing_between(first: i32, last: i32, results: &[LuckResult]) -> impl Iterator<Item = i32> + use<> {
    let stored: BTreeSet<_> = results.iter().map(|result| result.episode_id).collect();
    (first..=last).rev().filter(move |episode| !stored.contains(episode))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use chrono::DateTime;

    use super::{
        testing::{Lottery, services, store_results},
        *,
    };
    use crate::testing::TestServer;

    /// A Friday, on which this is the latest draw.
    const NOW: &str = "2026-12-25T12:00:00+09:00";
    const LATEST: i32 = 1255;
    const NOTHING: [i32; 0] = [];

    struct Setting {
        server: TestServer,
        lottery: Lottery,
        luck: Luck,
        now: Arc<AtomicI64>,
    }

    impl Setting {
        /// Starts with some stored results.
        async fn new(name: &str, stored: impl IntoIterator<Item = i32>) -> Self {
            let server = TestServer::start(&format!("luck_{name}")).await;
            store_results(&server, stored).await;
            let lottery = Lottery::start().await;
            let now = Arc::new(AtomicI64::new(DateTime::parse_from_rfc3339(NOW).unwrap().timestamp_millis()));
            let clock = now.clone();
            let clock = move || Timestamp::from_millis(clock.load(Ordering::Relaxed)).unwrap();
            let luck = Luck::with_clock(services(&server, lottery.outbound()), Arc::new(clock));
            Self {
                server,
                lottery,
                luck,
                now,
            }
        }

        async fn find(&self, episode: i32) -> Option<i32> {
            let result = self.luck.result(episode).await.unwrap();
            result.map(|result| result.episode_id)
        }

        async fn list(&self, episode: i32, count: i32) -> Vec<i32> {
            let results = self.luck.results_until(episode, count).await.unwrap();
            results.into_iter().map(|result| result.episode_id).collect()
        }

        async fn is_stored(&self, episode: i32) -> bool {
            !store::results(&self.server.database, episode, episode).await.unwrap().is_empty()
        }

        async fn rename_results(&self, from: &str, to: &str) {
            let rename = format!("RENAME TABLE {from} TO {to}");
            sqlx::raw_sql(sqlx::AssertSqlSafe(rename))
                .execute(&self.server.database)
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn answers_from_the_database_and_then_from_memory() {
        let setting = Setting::new("memory", [1210]).await;
        assert_eq!(setting.find(1210).await, Some(1210));
        setting.rename_results("luck_results", "luck_results_gone").await;
        assert_eq!(setting.find(1210).await, Some(1210));
        assert_eq!(setting.lottery.questions(), NOTHING);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn fetches_and_stores_what_is_missing() {
        let setting = Setting::new("fetch", []).await;
        setting.lottery.publish(1209);
        assert_eq!(setting.find(1209).await, Some(1209));
        assert_eq!(setting.find(1209).await, Some(1209));
        assert_eq!(setting.lottery.questions(), [1209]);
        assert!(setting.is_stored(1209).await);
        assert_eq!(setting.find(1208).await, None);
        assert!(!setting.is_stored(1208).await);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn does_not_ask_for_draws_that_are_not_over() {
        let setting = Setting::new("future", []).await;
        for episode in [LATEST + 1, LATEST + 5, 0, -1, 10_000] {
            setting.lottery.publish(episode);
            assert_eq!(setting.find(episode).await, None);
        }
        assert_eq!(setting.lottery.questions(), NOTHING);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn waits_before_it_asks_again() {
        let setting = Setting::new("retry", []).await;
        let interval = RETRY_INTERVAL.num_milliseconds();
        assert_eq!(setting.find(LATEST).await, None);
        setting.now.fetch_add(interval - 1, Ordering::Relaxed);
        assert_eq!(setting.find(LATEST).await, None);
        assert_eq!(setting.lottery.questions(), [LATEST]);
        setting.now.fetch_add(1, Ordering::Relaxed);
        setting.lottery.publish(LATEST);
        assert_eq!(setting.find(LATEST).await, Some(LATEST));
        assert_eq!(setting.lottery.questions(), [LATEST, LATEST]);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn answers_requests_for_the_same_draw_together() {
        let setting = Setting::new("together", []).await;
        setting.lottery.publish(1209);
        let found = futures_util::future::join_all((0..10).map(|_| setting.find(1209))).await;
        assert_eq!(found, [Some(1209); 10]);
        assert_eq!(setting.lottery.questions(), [1209]);

        setting.lottery.answer_with(500, "");
        let found = futures_util::future::join_all((0..10).map(|_| setting.find(1208))).await;
        assert_eq!(found, [None; 10]);
        assert_eq!(setting.lottery.questions(), [1209, 1208]);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn a_database_that_fails_is_not_a_missing_result() {
        let setting = Setting::new("failure", []).await;
        setting.lottery.publish(1209);
        setting.rename_results("luck_results", "luck_results_gone").await;
        let (first, second) = tokio::join!(setting.luck.result(1209), setting.luck.result(1209));
        assert!(first.is_err() && second.is_err());
        assert!(setting.luck.results_until(1209, 1).await.is_err());
        assert_eq!(setting.lottery.questions(), NOTHING);

        setting.rename_results("luck_results_gone", "luck_results").await;
        assert_eq!(setting.find(1209).await, Some(1209));
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn a_result_that_cannot_be_stored_counts_as_missing() {
        let setting = Setting::new("unstored", []).await;
        setting.lottery.publish(1209);
        setting.rename_results("luck_episodes", "luck_episodes_gone").await;
        assert_eq!(setting.find(1209).await, None);
        assert_eq!(setting.lottery.questions(), [1209]);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn a_search_that_fails_does_not_keep_others_from_starting() {
        let setting = Setting::new("others", []).await;
        let failure: Found = Err(Arc::new(sqlx::Error::PoolClosed));
        let failed = async { failure }.boxed().shared();
        setting.luck.searches().insert(100, failed);
        assert!(setting.luck.results_until(100, 5).await.is_err());
        setting.server.settle().await;
        let mut questions = setting.lottery.questions();
        questions.sort_unstable();
        assert_eq!(questions, [96, 97, 98, 99]);
        assert_eq!(setting.luck.0.turns.available_permits(), MAX_CONCURRENT_QUESTIONS);
        assert_eq!(setting.luck.searches().keys().copied().collect::<Vec<_>>(), [100]);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn asks_a_few_questions_at_once() {
        let setting = Setting::new("turns", []).await;
        setting.lottery.hold();
        let requests: Vec<_> = (1..=6)
            .map(|episode| {
                let luck = setting.luck.clone();
                tokio::spawn(async move { luck.result(episode).await.unwrap() })
            })
            .collect();
        setting.lottery.wait_for_questions(5).await;
        // The table does not wait for its turn.
        assert_eq!(setting.list(20, 5).await, NOTHING);
        assert_eq!(setting.lottery.questions().len(), 5);

        setting.lottery.release();
        for request in requests {
            assert_eq!(request.await.unwrap(), None);
        }
        assert_eq!(setting.lottery.questions().len(), 6);
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn stores_what_arrives_after_the_visitor_has_left() {
        let setting = Setting::new("left", []).await;
        setting.lottery.publish(1209);
        setting.lottery.hold();
        let luck = setting.luck.clone();
        let visitor = tokio::spawn(async move { luck.result(1209).await });
        setting.lottery.wait_for_questions(1).await;
        visitor.abort();
        assert!(visitor.await.unwrap_err().is_cancelled());
        setting.lottery.release();
        setting.server.settle().await;
        assert!(setting.is_stored(1209).await);
        assert_eq!(setting.lottery.questions(), [1209]);
        assert!(setting.luck.searches().is_empty());
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn lists_recent_results_and_fills_some_gaps() {
        let setting = Setting::new("recent", (1..=2).chain(50..=69).chain([100])).await;
        assert_eq!(setting.list(69, 20).await, (50..=69).rev().collect::<Vec<_>>());
        assert_eq!(setting.list(2, 20).await, [2, 1]);
        assert_eq!(setting.lottery.questions(), NOTHING);

        (93..=99).for_each(|episode| setting.lottery.publish(episode));
        assert_eq!(setting.list(100, 8).await, [100, 99, 98, 97, 96, 95]);
        let mut asked = setting.lottery.questions();
        asked.sort_unstable();
        assert_eq!(asked, [95, 96, 97, 98, 99]);
        assert_eq!(setting.list(100, 8).await, (93..=100).rev().collect::<Vec<_>>());
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn shows_the_draw_before_until_the_latest_is_published() {
        let setting = Setting::new("latest", [LATEST - 1]).await;
        let draws = setting.luck.latest_draws(0).await.unwrap();
        assert_eq!(draws.latest_episode, LATEST);
        assert_eq!(draws.result.unwrap().episode_id, LATEST - 1);
        assert_eq!(draws.recent_results, []);
        assert_eq!(setting.lottery.questions(), [LATEST]);

        let draws = setting.luck.latest_draws(2).await.unwrap();
        let recent: Vec<_> = draws.recent_results.iter().map(|result| result.episode_id).collect();
        assert_eq!(recent, [LATEST - 1]);
        assert_eq!(draws.result.as_ref(), draws.recent_results.first());
        setting.server.stop().await;
    }

    #[tokio::test]
    async fn fills_the_gaps_a_few_at_a_time() {
        let setting = Setting::new("fill", LATEST - 14..LATEST).await;
        ((LATEST - 19)..=LATEST).for_each(|episode| setting.lottery.publish(episode));
        let missing = |missing: &[i32]| MissingDraws {
            latest_episode: LATEST,
            missing: missing.iter().map(|distance| LATEST - distance).collect(),
        };
        assert_eq!(setting.luck.missing().await.unwrap(), missing(&[0, 15, 16, 17, 18, 19]));
        assert_eq!(setting.lottery.questions(), NOTHING);
        assert_eq!(setting.luck.fill().await.unwrap(), missing(&[]));
        assert_eq!(setting.lottery.questions().len(), 6);
        setting.server.stop().await;
    }
}
