//! Counts how often published pages are opened. Nobody is told who has opened them.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{NaiveDate, TimeDelta};
use garde::Validate;
use serde::{Deserialize, Serialize};
use tokio::{select, time::sleep};
use uuid::Uuid;

use super::{Memo, access::Role};
use crate::{background::Background, error::Result};

/// How long views are only in memory. Pages that many people open cost one write in this time.
const PATIENCE: Duration = Duration::from_mins(1);
/// Anybody can make up addresses, so there is an end to how many are remembered.
const MAX_WAITING: usize = 1000;
const MAX_DAYS: u16 = 366;
const DEFAULT_DAYS: u16 = 30;

/// A page that somebody has opened.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Opened {
    slug: String,
    /// Missing for the published page itself.
    page_id: Option<Uuid>,
    /// Only whoever is signed in. The owner does not count, and it is forgotten after that.
    user_id: Option<String>,
}

/// What has been opened since the last write.
#[derive(Clone)]
pub struct Tally {
    background: Background,
    waiting: Arc<Mutex<HashMap<Opened, u32>>>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct Opening {
    /// The page below the published one, if it is not that one.
    #[garde(skip)]
    page_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ViewQuery {
    #[garde(inner(range(min = 1, max = MAX_DAYS)))]
    days: Option<u16>,
}

#[derive(Debug, Serialize)]
pub struct ViewCounts {
    /// Since it was first published.
    total: u64,
    /// The latest days of the owner on which somebody has opened it, from the first to the last.
    days: Vec<DayCount>,
}

#[derive(Debug, Serialize)]
struct DayCount {
    date: NaiveDate,
    count: u32,
}

impl Tally {
    pub fn new(background: Background) -> Self {
        Self {
            background,
            waiting: Arc::default(),
        }
    }

    fn waiting(&self) -> MutexGuard<'_, HashMap<Opened, u32>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes a view, and tells whether it is the first one that waits.
    fn add(&self, opened: Opened) -> bool {
        let mut waiting = self.waiting();
        let is_first = waiting.is_empty();
        if waiting.len() < MAX_WAITING || waiting.contains_key(&opened) {
            let count = waiting.entry(opened).or_default();
            *count = count.saturating_add(1);
        }
        is_first
    }
}

impl Memo {
    /// Counts that somebody has opened a published page. The database hears of it later, together with other views.
    pub fn count_view(&self, slug: String, view: &Opening, user_id: Option<String>) {
        let is_first = self.tally.add(Opened {
            slug,
            page_id: view.page_id,
            user_id,
        });
        if is_first {
            let memo = self.clone();
            self.tally.background.spawn("memo-views", async move {
                select! {
                    () = sleep(PATIENCE) => {}
                    // Nobody would do it later.
                    _ = memo.tally.background.closed_at() => {}
                }
                memo.write_views().await;
            });
        }
    }

    /// Writes down what has been opened since the last time.
    pub async fn write_views(&self) {
        let waiting = std::mem::take(&mut *self.tally.waiting());
        for (opened, count) in waiting {
            if let Err(error) = self.write_view(&opened, count).await {
                tracing::warn!(%error, "some views of a published page are lost");
            }
        }
    }

    async fn write_view(&self, opened: &Opened, count: u32) -> Result<()> {
        let Some((page_id, owner_id)) = self.shown_page(&opened.slug, opened.page_id, opened.user_id.is_some()).await? else {
            return Ok(());
        };
        if opened.user_id.as_ref() == Some(&owner_id) {
            return Ok(());
        }
        let today = self.calendar(&owner_id, None).await?.today();
        sqlx::query!(
            "INSERT INTO memo_page_view (page_id, day, count) VALUES (?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE count = memo_page_view.count + new.count",
            page_id,
            today,
            count
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// How often a page of the user was opened. Those whom they share it with do not learn that.
    pub async fn view_counts(&self, user_id: &str, page_id: Uuid, query: &ViewQuery) -> Result<ViewCounts> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Owner).await?;
        let today = self.calendar(user_id, None).await?.today();
        let first = today - TimeDelta::days(i64::from(query.days.unwrap_or(DEFAULT_DAYS)) - 1);
        let total = sqlx::query_scalar!(
            r#"SELECT CAST(COALESCE(SUM(count), 0) AS UNSIGNED) AS "total!: u64" FROM memo_page_view WHERE page_id = ?"#,
            page.id
        );
        let days = sqlx::query_as!(
            DayCount,
            "SELECT day AS date, count FROM memo_page_view WHERE page_id = ? AND day >= ? ORDER BY day",
            page.id,
            first
        );
        Ok(ViewCounts {
            total: total.fetch_one(&self.database).await?,
            days: days.fetch_all(&self.database).await?,
        })
    }
}
