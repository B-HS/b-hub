use serde::Serialize;

use super::{Lang, Trender, Vendor};
use crate::time::Timestamp;

/// A source that readers may limit the list of articles to.
#[derive(Serialize)]
pub struct SourceOption {
    id: i64,
    value: String,
}

/// When the collector last delivered something from a source.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    provider_id: String,
    value: String,
    vendor: Option<Vendor>,
    last_received_at: Option<Timestamp>,
}

impl Trender {
    /// Lists the sources with articles in a language. Those of companies have lists of their own.
    pub async fn source_options(&self, lang: Lang) -> sqlx::Result<Vec<SourceOption>> {
        sqlx::query_as!(
            SourceOption,
            "SELECT s.id, s.value
             FROM trender_sources AS s
             WHERE s.vendor IS NULL AND EXISTS (SELECT 1 FROM trender_articles AS a WHERE a.source_id = s.id AND a.lang = ?)
             ORDER BY s.value, s.id",
            lang
        )
        .fetch_all(&self.database)
        .await
    }

    /// Lists the sources that are still collected, starting with those that have been silent for the longest time.
    pub async fn source_statuses(&self) -> sqlx::Result<Vec<SourceStatus>> {
        sqlx::query_as!(
            SourceStatus,
            r#"SELECT provider_key AS "provider_id!", value, vendor AS "vendor: Vendor", last_received_at
               FROM trender_sources
               WHERE provider_key IS NOT NULL
               ORDER BY last_received_at, id"#
        )
        .fetch_all(&self.database)
        .await
    }
}
