use serde::Serialize;
use sqlx::query_scalar;

use crate::trip::{
    Result, Summary, Trip,
    list::{Range, find_summaries},
};

/// One page of the trips that a user owns.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedPage {
    items: Vec<Summary>,
    page: u32,
    page_size: u32,
    total: i64,
    page_count: u32,
    offset: u64,
}

impl Trip {
    /// Lists the trips that a user owns, from the latest. A page after the last one is taken for the last one.
    pub async fn owned_trips(&self, user_id: &str, page: u32, page_size: u32) -> Result<OwnedPage> {
        let mut snapshot = self.snapshot().await?;
        let total = query_scalar!("SELECT COUNT(*) FROM trip_trip WHERE owner_id = ?", user_id)
            .fetch_one(&mut *snapshot)
            .await?;
        let page_count = (total + i64::from(page_size) - 1) / i64::from(page_size);
        let page_count = u32::try_from(page_count).unwrap_or(u32::MAX).max(1);
        let page = page.min(page_count);
        let offset = u64::from(page - 1) * u64::from(page_size);
        let range = Range::Owned {
            limit: page_size.into(),
            offset,
        };
        Ok(OwnedPage {
            items: find_summaries(&mut snapshot, user_id, range).await?,
            page,
            page_size,
            total,
            page_count,
            offset,
        })
    }
}
