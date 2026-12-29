mod article;
mod filter;
mod ingest;
mod legacy;
mod link;
mod mark;
mod refill;
mod report;
mod signature;
mod source;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::{MySql, MySqlPool, Type, mysql::MySqlTypeInfo};
use tokio::sync::Mutex;

use crate::{background::Background, outbound::Outbound};

pub use article::{ArticleDetail, ArticleLabel, ArticlePage, Summary};
pub use filter::{ArticleFilter, Paging};
pub use ingest::Ingested;
pub use link::link_previous_users;
pub use mark::{MarkFilter, Marks};
pub use refill::refill_articles;
use report::ReportKind;
pub use report::{ReportDetail, ReportFilter, ReportItem};
pub use signature::SignedHeaders;
pub use source::{SourceOption, SourceStatus};

/// Stores the articles that come from news sites and the blogs of companies.
#[derive(Clone)]
pub struct Trender {
    database: MySqlPool,
    background: Background,
    outbound: Outbound,
    /// Shared with whoever sends articles. Nothing can be received without it.
    webhook_secret: Option<Arc<str>>,
    /// Held while articles are stored. MySQL deadlocks when two transactions add the same ones, in whatever order. One
    /// that was started has to end before the next, even when the collector no longer waits for it.
    storing: Arc<Mutex<()>>,
}

/// The language of an article or a report.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, sqlx::Encode, sqlx::Decode, strum::EnumString, strum::IntoStaticStr,
)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Lang {
    Ko,
    Ja,
    En,
}

/// A company whose own announcements are collected. Other sources have none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Encode, sqlx::Decode, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Vendor {
    Openai,
    Anthropic,
    Google,
    Naver,
    Kakao,
}

/// The type that sqlx derives for an enum only reads columns of the type `enum`. These are stored as text.
macro_rules! stored_as_text {
    ($($name:ty),+) => {
        $(impl Type<MySql> for $name {
            fn type_info() -> MySqlTypeInfo {
                <str as Type<MySql>>::type_info()
            }

            fn compatible(column: &MySqlTypeInfo) -> bool {
                <str as Type<MySql>>::compatible(column)
            }
        })+
    };
}

stored_as_text!(Lang, Vendor, ReportKind);

impl Trender {
    pub fn new(database: MySqlPool, background: Background, outbound: Outbound, webhook_secret: Option<String>) -> Self {
        Self {
            database,
            background,
            outbound,
            webhook_secret: webhook_secret.map(Arc::from),
            storing: Arc::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::TestServer;

    #[tokio::test]
    async fn deleting_a_user_deletes_only_their_marks() {
        let server = TestServer::start("user_deletion").await;
        for statement in [
            sqlx::query!("UPDATE trender_legacy_users SET user_id = 'compare-user-normal' WHERE id = 'legacy-user-0001'"),
            sqlx::query!("DELETE FROM user WHERE id = 'compare-user-normal'"),
        ] {
            assert_eq!(statement.execute(&server.database).await.unwrap().rows_affected(), 1);
        }

        let owners = sqlx::query_scalar!(
            r#"SELECT user_id AS "user_id!" FROM trender_article_bookmarks
               UNION ALL SELECT user_id FROM trender_report_bookmarks
               UNION ALL SELECT user_id FROM trender_article_views"#
        )
        .fetch_all(&server.database)
        .await
        .unwrap();
        assert_eq!(owners, ["compare-user-admin"; 5]);
        let legacy = sqlx::query!(
            "SELECT l.user_id, COUNT(*) AS marks FROM trender_legacy_users AS l JOIN trender_legacy_marks AS m ON m.legacy_user_id = l.id
             GROUP BY l.id ORDER BY l.id"
        )
        .fetch_all(&server.database)
        .await
        .unwrap();
        let legacy: Vec<_> = legacy.into_iter().map(|user| (user.user_id, user.marks)).collect();
        assert_eq!(legacy, [(None, 6), (None, 3)]);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_addresses_apart_by_every_character() {
        let server = TestServer::start("addresses").await;
        let insert = async |url: &str| {
            let article = sqlx::query!(
                "INSERT INTO trender_articles (source_id, url, lang, title_original, sort_at) VALUES (1, ?, 'ko', '제목', NOW(3))",
                url
            );
            article.execute(&server.database).await
        };
        for path in ["a", "A", "á", "a ", "a/"] {
            assert!(insert(&format!("https://news.example.test/{path}")).await.is_ok(), "{path}");
        }
        let error = insert("https://news.example.test/1").await.unwrap_err();
        assert!(error.as_database_error().unwrap().is_unique_violation());

        let longest = "가".repeat(768);
        assert!(insert(&longest).await.is_ok());
        assert!(insert(&format!("{longest}가")).await.is_err());
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_articles_that_reports_cite() {
        let server = TestServer::start("citations").await;
        for refused in [
            sqlx::query!("DELETE FROM trender_articles WHERE id = 1"),
            sqlx::query!("DELETE FROM trender_sources WHERE id = 1"),
            sqlx::query!("INSERT INTO trender_report_items (report_id, citation_number, article_id) VALUES (2, 1, 99)"),
        ] {
            let error = refused.execute(&server.database).await.unwrap_err();
            assert!(error.as_database_error().unwrap().is_foreign_key_violation(), "{error}");
        }
        let repeated = sqlx::query!("INSERT INTO trender_report_items (report_id, citation_number, article_id) VALUES (1, 1, 4)");
        let error = repeated.execute(&server.database).await.unwrap_err();
        assert!(error.as_database_error().unwrap().is_unique_violation());

        for accepted in [
            sqlx::query!("DELETE FROM trender_reports WHERE id = 1"),
            sqlx::query!("DELETE FROM trender_articles WHERE id = 1"),
        ] {
            assert_eq!(accepted.execute(&server.database).await.unwrap().rows_affected(), 1);
        }
        let left = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM trender_report_items WHERE report_id = 1) AS "citations!",
                      (SELECT COUNT(*) FROM trender_report_bookmarks WHERE report_id = 1) AS "report_bookmarks!",
                      (SELECT COUNT(*) FROM trender_article_bookmarks WHERE article_id = 1) AS "article_bookmarks!",
                      (SELECT COUNT(*) FROM trender_article_views WHERE article_id = 1) AS "views!",
                      (SELECT COUNT(*) FROM trender_article_keywords WHERE article_id = 1) AS "keywords!",
                      (SELECT COUNT(*) FROM trender_legacy_marks) AS "legacy_marks!""#
        )
        .fetch_one(&server.database)
        .await
        .unwrap();
        let deleted = [
            left.citations,
            left.report_bookmarks,
            left.article_bookmarks,
            left.views,
            left.keywords,
        ];
        assert_eq!(deleted, [0; 5]);
        assert_eq!(left.legacy_marks, 9);
        server.stop().await;
    }
}
