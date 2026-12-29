use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{FromRow, MySql, QueryBuilder, types::Json};

use super::{
    Lang, Trender, Vendor,
    filter::{ArticleFilter, Cursor, Paging},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Both hints are needed to read articles in the order of an index. Otherwise MySQL starts with the few sources, or
/// joins them by hashing, and sorts every article of a language.
const SELECT_ARTICLES: &str = "SELECT /*+ NO_BNL(s) */ a.id, a.lang, a.title_original AS title, s.value AS source_value, s.vendor, \
     a.published_at, a.sort_at FROM trender_articles AS a STRAIGHT_JOIN trender_sources AS s ON s.id = a.source_id";
const SUMMARY_DAYS: u8 = 7;

/// An article in a list.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ArticleItem {
    id: i64,
    lang: Lang,
    title: String,
    source_value: String,
    vendor: Option<Vendor>,
    published_at: Option<Timestamp>,
    /// When the article was published, or when it was received if that is unknown.
    #[serde(skip)]
    sort_at: Timestamp,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticlePage {
    articles: Vec<ArticleItem>,
    next_cursor: Option<Cursor>,
}

/// An article with its content, which is stored as it was received. Whoever shows it has to sanitize it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleDetail {
    id: i64,
    lang: Lang,
    title: String,
    content: Option<String>,
    url: String,
    vendor: Option<Vendor>,
    published_at: Option<Timestamp>,
    keywords: Vec<String>,
}

/// What an article is called, and where it comes from.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleLabel {
    #[serde(skip)]
    pub id: i64,
    #[serde(skip)]
    pub title: String,
    pub url: String,
    pub source_value: String,
    pub published_at: Option<Timestamp>,
}

impl ArticleDetail {
    /// What there is of its content, as it was received.
    pub fn content(&self) -> Option<&str> {
        self.content.as_deref()
    }
}

/// What has been received recently.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    days: u8,
    last_fetched_at: Option<Timestamp>,
    vendor_counts: Vec<VendorCount>,
}

#[derive(Serialize)]
struct VendorCount {
    vendor: Vendor,
    count: i64,
}

fn push_bookmarked(query: &mut QueryBuilder<MySql>, user_id: &str) {
    query
        .push(" WHERE a.id IN (SELECT article_id FROM trender_article_bookmarks WHERE user_id = ")
        .push_bind(user_id)
        .push(")");
}

impl ArticlePage {
    /// Creates a page from its articles, followed by another one unless this is the last page.
    fn new(mut articles: Vec<ArticleItem>, limit: u8) -> Self {
        let has_more = articles.len() > usize::from(limit);
        articles.truncate(limit.into());
        let last = articles.last().filter(|_| has_more);
        Self {
            next_cursor: last.map(|article| Cursor {
                sort_at: article.sort_at,
                id: article.id,
            }),
            articles,
        }
    }
}

impl Trender {
    /// Lists articles, starting with the latest.
    pub async fn articles(&self, filter: &ArticleFilter, now: Timestamp) -> sqlx::Result<ArticlePage> {
        let mut company_sources = None;
        if let Some(vendor) = filter.vendor {
            let sources = self.company_sources(vendor).await?;
            if sources.is_empty() {
                return Ok(ArticlePage::default());
            }
            company_sources = Some(sources);
        }
        let mut query = QueryBuilder::new(SELECT_ARTICLES);
        filter.push_to(&mut query, company_sources.as_deref(), now);
        let articles = query.build_query_as().fetch_all(&self.database).await?;
        Ok(ArticlePage::new(articles, filter.paging.limit()))
    }

    /// Lists the articles that a user has bookmarked, in the same order as all other lists.
    pub async fn bookmarks(&self, user_id: &str, paging: &Paging) -> sqlx::Result<ArticlePage> {
        let mut query = QueryBuilder::new(SELECT_ARTICLES);
        push_bookmarked(&mut query, user_id);
        paging.push_to(&mut query);
        let articles = query.build_query_as().fetch_all(&self.database).await?;
        Ok(ArticlePage::new(articles, paging.limit()))
    }

    /// Finds those of some articles that are still there.
    pub async fn article_labels(&self, ids: &[i64]) -> sqlx::Result<Vec<ArticleLabel>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let labels = sqlx::query_as!(
            ArticleLabel,
            r#"SELECT article.id, article.title_original AS title, article.url, source.value AS source_value, article.published_at
               FROM trender_articles AS article JOIN trender_sources AS source ON source.id = article.source_id
               JOIN JSON_TABLE(?, '$[*]' COLUMNS (id bigint PATH '$')) AS wanted ON wanted.id = article.id"#,
            Json(ids)
        );
        labels.fetch_all(&self.database).await
    }

    pub async fn article(&self, id: i64) -> Result<ArticleDetail> {
        let article = sqlx::query!(
            r#"SELECT a.lang AS "lang: Lang", a.title_original, a.content_original, a.url, s.vendor AS "vendor: Vendor", a.published_at
               FROM trender_articles AS a
               JOIN trender_sources AS s ON s.id = a.source_id
               WHERE a.id = ?"#,
            id
        );
        let keywords = sqlx::query_scalar!("SELECT keyword FROM trender_article_keywords WHERE article_id = ? ORDER BY id", id);
        let (article, keywords) = tokio::try_join!(article.fetch_optional(&self.database), keywords.fetch_all(&self.database))?;
        let article = article.ok_or(AppError::TrenderArticleNotFound)?;
        Ok(ArticleDetail {
            id,
            lang: article.lang,
            title: article.title_original,
            content: article.content_original,
            url: article.url,
            vendor: article.vendor,
            published_at: article.published_at,
            keywords,
        })
    }

    /// Counts the articles of each company that were received lately. Companies without any are left out.
    pub async fn summary(&self) -> sqlx::Result<Summary> {
        let since = Timestamp::now() - TimeDelta::days(SUMMARY_DAYS.into());
        let last_fetched_at = sqlx::query_scalar!("SELECT MAX(fetched_at) FROM trender_articles");
        let vendor_counts = sqlx::query_as!(
            VendorCount,
            r#"SELECT s.vendor AS "vendor!: Vendor", COUNT(*) AS count
               FROM trender_articles AS a
               JOIN trender_sources AS s ON s.id = a.source_id
               WHERE a.fetched_at >= ? AND s.vendor IS NOT NULL
               GROUP BY s.vendor
               ORDER BY s.vendor"#,
            since
        );
        let (last_fetched_at, vendor_counts) =
            tokio::try_join!(last_fetched_at.fetch_one(&self.database), vendor_counts.fetch_all(&self.database))?;
        Ok(Summary {
            days: SUMMARY_DAYS,
            last_fetched_at,
            vendor_counts,
        })
    }

    async fn company_sources(&self, vendor: Vendor) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar!("SELECT id FROM trender_sources WHERE vendor = ?", vendor)
            .fetch_all(&self.database)
            .await
    }
}

#[cfg(test)]
mod tests {
    use axum::extract::Query;

    use super::*;
    use crate::{background::Background, outbound::Outbound, testing::TestServer};

    fn filter(query: &str) -> ArticleFilter {
        let Query(filter) = Query::try_from_uri(&format!("/?{query}").parse().unwrap()).unwrap();
        filter
    }

    #[tokio::test]
    async fn lists_what_was_published_today_in_korea() {
        let server = TestServer::start("article_days").await;
        sqlx::query!(
            "INSERT INTO trender_articles (id, source_id, url, lang, title_original, sort_at) VALUES
                 (101, 1, 'https://news.example.test/101', 'ko', '전날', '2026-06-30 14:59:59.999'),
                 (102, 1, 'https://news.example.test/102', 'ko', '처음', '2026-06-30 15:00:00.000'),
                 (103, 1, 'https://news.example.test/103', 'ko', '끝', '2026-07-01 14:59:59.999'),
                 (104, 1, 'https://news.example.test/104', 'ko', '다음 날', '2026-07-01 15:00:00.000')"
        )
        .execute(&server.database)
        .await
        .unwrap();
        let trender = Trender::new(server.database.clone(), Background::default(), Outbound::new(None), None);
        for (now, expected) in [
            ("2026-07-01T14:59:59Z", [103, 102].as_slice()),
            ("2026-07-01T15:00:00Z", [104].as_slice()),
        ] {
            let page = trender
                .articles(&filter("lang=ko&period=today"), now.parse().unwrap())
                .await
                .unwrap();
            let ids: Vec<_> = page.articles.iter().map(|article| article.id).collect();
            assert_eq!(ids, expected, "{now}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn reads_lists_in_the_order_of_an_index() {
        let server = TestServer::start("article_plans").await;
        for statement in [
            "INSERT INTO trender_articles (source_id, url, lang, title_original, fetched_at, sort_at)
             WITH RECURSIVE numbers AS (SELECT 1 AS number UNION ALL SELECT number + 1 FROM numbers WHERE number < 800)
             SELECT s.id, CONCAT('https://many.example.test/', s.id, '/', number), ELT(1 + number % 3, 'ko', 'ja', 'en'), '제목',
                    '2026-01-01' + INTERVAL number HOUR, '2026-01-01' + INTERVAL number HOUR
             FROM numbers JOIN trender_sources AS s",
            "ANALYZE TABLE trender_articles, trender_sources",
        ] {
            sqlx::raw_sql(statement).execute(&server.database).await.unwrap();
        }
        for (query, company_sources, index) in [
            ("lang=ko", None, "idx_trender_articles_lang_sort"),
            ("lang=ko&cursor=1768000000000_100", None, "idx_trender_articles_lang_sort"),
            ("lang=en&period=7d", None, "idx_trender_articles_lang_sort"),
            ("lang=ko&q=x", None, "idx_trender_articles_lang_sort"),
            ("lang=ko&sourceIds=1", None, "idx_trender_articles_source_lang_sort"),
            ("vendor=openai", Some([6].as_slice()), "idx_trender_articles_source_sort"),
            (
                "vendor=openai&cursor=1768000000000_100",
                Some([6].as_slice()),
                "idx_trender_articles_source_sort",
            ),
        ] {
            let mut explain = QueryBuilder::new("EXPLAIN FORMAT=TREE ");
            explain.push(SELECT_ARTICLES);
            filter(query).push_to(&mut explain, company_sources, Timestamp::now());
            let plan: String = explain.build_query_scalar().fetch_one(&server.database).await.unwrap();
            assert!(plan.contains(index), "{query}: {plan}");
            assert!(!plan.contains("Sort"), "{query}: {plan}");
            assert!(!plan.contains("hash join"), "{query}: {plan}");
        }

        // Bookmarks are few, so sorting them is fine as long as no other articles are read.
        let mut explain = QueryBuilder::new("EXPLAIN FORMAT=TREE ");
        explain.push(SELECT_ARTICLES);
        push_bookmarked(&mut explain, "compare-user-normal");
        let Query(paging) = Query::<Paging>::try_from_uri(&"/?cursor=1768000000000_100".parse().unwrap()).unwrap();
        paging.push_to(&mut explain);
        let plan: String = explain.build_query_scalar().fetch_one(&server.database).await.unwrap();
        assert!(plan.contains("trender_article_bookmarks_user_id_article_id_unique"), "{plan}");
        assert!(plan.contains("Single-row index lookup on a using PRIMARY"), "{plan}");
        assert!(!plan.contains("Table scan"), "{plan}");
        server.stop().await;
    }
}
