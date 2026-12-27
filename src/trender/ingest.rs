use std::collections::HashSet;

use chrono::{DateTime, Datelike, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::QueryBuilder;
use url::Url;

use super::{Lang, Trender, filter::STORABLE_YEARS};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const MAX_URL_LENGTH: usize = 768;
const MAX_TITLE_LENGTH: usize = 512;
pub const MAX_CONTENT_BYTES: usize = 1024 * 1024;
/// An article dated further ahead was given the wrong time zone, and would lead every list until that time.
pub const MAX_LEAD: TimeDelta = TimeDelta::minutes(10);

/// What became of the items in a request.
#[derive(Serialize)]
pub struct Ingested {
    pub inserted: u64,
    /// Items whose address was already stored.
    skipped: u64,
    pub rejected: Vec<Rejected>,
}

#[derive(Serialize)]
pub struct Rejected {
    /// The position in the request.
    index: usize,
    pub field: ItemField,
}

/// The parts of an item, in the order they are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::IntoStaticStr)]
#[serde(rename_all = "camelCase")]
#[strum(serialize_all = "camelCase")]
pub enum ItemField {
    /// The item as a whole.
    Item,
    Url,
    TitleOriginal,
    Lang,
    PublishedAt,
    ContentOriginal,
}

/// An item that can be stored as it is.
#[derive(Debug, PartialEq, Eq)]
struct NewArticle<'a> {
    url: &'a str,
    title: &'a str,
    lang: Lang,
    published_at: Option<Timestamp>,
    content: Option<&'a str>,
}

/// Readers follow the address as a link, so nothing but websites may be stored. The parser alone is not enough: it also
/// takes `https:path`, which browsers look for on the site that shows the link, and ignores line breaks.
fn is_web_address(address: &str) -> bool {
    let starts_with = |prefix: &str| address.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    address.chars().count() <= MAX_URL_LENGTH
        && (starts_with("https://") || starts_with("http://"))
        && !address.contains(char::is_control)
        && Url::parse(address).is_ok()
}

/// Reads when an article was published. A time without an offset is refused, because it could be hours off.
fn publication_time(text: &str, now: Timestamp) -> Option<Timestamp> {
    let instant = DateTime::parse_from_rfc3339(text).ok()?;
    Timestamp::from_millis(instant.timestamp_millis())
        .filter(|published_at| STORABLE_YEARS.contains(&published_at.utc().year()) && *published_at <= now + MAX_LEAD)
}

fn shortened(title: &str) -> &str {
    title.char_indices().nth(MAX_TITLE_LENGTH).map_or(title, |(end, _)| &title[..end])
}

impl<'a> NewArticle<'a> {
    /// Checks an item by itself, so that a mistake in it does not hold back the others. The error is the first field
    /// with a mistake.
    fn read(item: &'a Value, now: Timestamp) -> Result<Self, ItemField> {
        let item = item.as_object().ok_or(ItemField::Item)?;
        let text = |field: ItemField| {
            let value = item.get(field.into()).unwrap_or(&Value::Null);
            Option::<&str>::deserialize(value).map_err(|_| field)
        };

        let url = text(ItemField::Url)?.map(str::trim).filter(|url| is_web_address(url));
        let url = url.ok_or(ItemField::Url)?;
        let title = text(ItemField::TitleOriginal)?.map(str::trim).filter(|title| !title.is_empty());
        let title = shortened(title.ok_or(ItemField::TitleOriginal)?);
        let lang = text(ItemField::Lang)?.and_then(|lang| lang.parse().ok()).ok_or(ItemField::Lang)?;
        let published_at = text(ItemField::PublishedAt)?
            .map(|time| publication_time(time, now).ok_or(ItemField::PublishedAt))
            .transpose()?;
        let content = text(ItemField::ContentOriginal)?;
        if content.is_some_and(|content| content.len() > MAX_CONTENT_BYTES) {
            return Err(ItemField::ContentOriginal);
        }
        Ok(Self {
            url,
            title,
            lang,
            published_at,
            content,
        })
    }
}

impl Trender {
    /// Stores the articles that the collector found at a source. Those that are already stored stay as they are.
    pub async fn ingest(&self, provider_id: String, items: Vec<Value>) -> Result<Ingested> {
        let trender = self.clone();
        self.background
            .complete("trender ingest", async move { trender.ingest_owned(&provider_id, &items).await })
            .await
    }

    async fn ingest_owned(&self, provider_id: &str, items: &[Value]) -> Result<Ingested> {
        let source_id = sqlx::query_scalar!("SELECT id FROM trender_sources WHERE provider_key = ?", provider_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::TrenderProviderNotFound)?;

        let now = Timestamp::now();
        let mut articles = Vec::new();
        let mut rejected = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match NewArticle::read(item, now) {
                Ok(article) => articles.push(article),
                Err(field) => rejected.push(Rejected { index, field }),
            }
        }

        // A source of which nothing can be stored has to look silent. One without news does not.
        let mut inserted = 0;
        if !articles.is_empty() || items.is_empty() {
            inserted = self.store(source_id, &articles, now).await?;
        }
        Ok(Ingested {
            inserted,
            skipped: articles.len() as u64 - inserted,
            rejected,
        })
    }

    /// Returns the number of articles that were not stored before.
    async fn store(&self, source_id: i64, articles: &[NewArticle<'_>], now: Timestamp) -> Result<u64> {
        let _turn = self.storing.lock().await;
        let mut transaction = self.database.begin().await?;
        let received = sqlx::query!("UPDATE trender_sources SET last_received_at = ? WHERE id = ?", now, source_id)
            .execute(&mut *transaction)
            .await?;
        // The source can have been deleted since it was looked up, and `IGNORE` would hide that nothing is stored.
        if received.rows_affected() == 0 {
            return Err(AppError::TrenderProviderNotFound);
        }
        let mut inserted = 0;
        if !articles.is_empty() {
            let mut query = QueryBuilder::new(
                "INSERT IGNORE INTO trender_articles \
                 (source_id, url, lang, title_original, content_original, published_at, fetched_at, sort_at) ",
            );
            query.push_values(articles, |mut row, article| {
                row.push_bind(source_id)
                    .push_bind(article.url)
                    .push_bind(article.lang)
                    .push_bind(article.title)
                    .push_bind(article.content)
                    .push_bind(article.published_at)
                    .push_bind(now)
                    .push_bind(article.published_at.unwrap_or(now));
            });
            inserted = query.build().execute(&mut *transaction).await?.rows_affected();
        }
        transaction.commit().await?;
        Ok(inserted)
    }

    /// Picks the addresses that are not stored yet. They keep their order, and none is repeated.
    pub async fn missing_urls(&self, urls: &[String]) -> sqlx::Result<Vec<String>> {
        let mut query = QueryBuilder::new("SELECT url FROM trender_articles WHERE url IN (");
        let mut list = query.separated(", ");
        for url in urls {
            list.push_bind(url.trim());
        }
        query.push(")");
        let stored: Vec<String> = query.build_query_scalar().fetch_all(&self.database).await?;
        let mut seen: HashSet<_> = stored.iter().map(String::as_str).collect();
        let missing = urls.iter().map(|url| url.trim()).filter(|url| seen.insert(url));
        Ok(missing.map(str::to_owned).collect())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const URL: &str = "https://example.test/post";

    fn now() -> Timestamp {
        "2026-12-24T03:00:00Z".parse().unwrap()
    }

    /// A valid item with one field replaced.
    fn item(field: &str, value: impl Into<Value>) -> Value {
        let mut item = json!({
            "url": URL,
            "titleOriginal": "제목",
            "lang": "ko",
            "publishedAt": "2026-12-24T03:00:00Z",
            "contentOriginal": "<p>본문</p>",
        });
        item[field] = value.into();
        item
    }

    #[test]
    fn keeps_what_can_be_stored() {
        let complete = item("other", 1);
        let expected = NewArticle {
            url: URL,
            title: "제목",
            lang: Lang::Ko,
            published_at: Some(now()),
            content: Some("<p>본문</p>"),
        };
        assert_eq!(NewArticle::read(&complete, now()), Ok(expected));

        for sparse in [
            json!({ "url": format!(" {URL}\n"), "titleOriginal": "\t제목 ", "lang": "ja" }),
            json!({ "url": URL, "titleOriginal": "제목", "lang": "ja", "publishedAt": null, "contentOriginal": null }),
        ] {
            let expected = NewArticle {
                url: URL,
                title: "제목",
                lang: Lang::Ja,
                published_at: None,
                content: None,
            };
            assert_eq!(NewArticle::read(&sparse, now()), Ok(expected), "{sparse}");
        }
    }

    #[test]
    fn names_the_field_with_a_mistake() {
        let longest_url = format!("https://example.test/{}", "가".repeat(747));
        assert_eq!(longest_url.chars().count(), MAX_URL_LENGTH);
        let longest_content = "가".repeat(MAX_CONTENT_BYTES / 3) + "a";
        assert_eq!(longest_content.len(), MAX_CONTENT_BYTES);
        for (field, value) in [
            ("url", longest_url.as_str()),
            ("url", "HTTP://example.test"),
            ("url", "hTTps://example.test/가 나"),
            ("lang", "en"),
            ("publishedAt", "2026-12-24T03:10:00Z"),
            ("publishedAt", "1000-01-01T00:00:00Z"),
            ("contentOriginal", ""),
            ("contentOriginal", &longest_content),
        ] {
            assert!(NewArticle::read(&item(field, value), now()).is_ok(), "{field} {value:.40}");
        }

        for value in [
            json!(null),
            json!("https://example.test"),
            json!(1),
            json!([]),
            json!([item("lang", "ko")]),
        ] {
            assert_eq!(NewArticle::read(&value, now()), Err(ItemField::Item), "{value}");
        }
        for (field, name, value) in [
            (ItemField::Url, "url", json!(null)),
            (ItemField::Url, "url", json!(1)),
            (ItemField::Url, "url", json!([URL])),
            (ItemField::Url, "url", json!("")),
            (ItemField::Url, "url", json!("example.test/post")),
            (ItemField::Url, "url", json!("//example.test/post")),
            (ItemField::Url, "url", json!("https://")),
            (ItemField::Url, "url", json!("https:example.test/post")),
            (ItemField::Url, "url", json!("https:/example.test/post")),
            (ItemField::Url, "url", json!("ht\ntps://example.test/post")),
            (ItemField::Url, "url", json!("https://example.test/a\nb")),
            (ItemField::Url, "url", json!("https://exa\tmple.test/post")),
            (ItemField::Url, "url", json!("javascript:alert(1)")),
            (ItemField::Url, "url", json!(" java\nscript:alert(1)")),
            (ItemField::Url, "url", json!("data:text/html,a")),
            (ItemField::Url, "url", json!("ftp://example.test/post")),
            (ItemField::Url, "url", json!(format!("{longest_url}a"))),
            (ItemField::TitleOriginal, "titleOriginal", json!(null)),
            (ItemField::TitleOriginal, "titleOriginal", json!(1)),
            (ItemField::TitleOriginal, "titleOriginal", json!(" \n")),
            (ItemField::Lang, "lang", json!(null)),
            (ItemField::Lang, "lang", json!("KO")),
            (ItemField::Lang, "lang", json!("fr")),
            (ItemField::Lang, "lang", json!({ "ko": null })),
            (ItemField::PublishedAt, "publishedAt", json!("")),
            (ItemField::PublishedAt, "publishedAt", json!(1_798_081_200_000_i64)),
            (ItemField::PublishedAt, "publishedAt", json!("2026-12-24")),
            (ItemField::PublishedAt, "publishedAt", json!("2026-12-24T03:00:00")),
            (ItemField::PublishedAt, "publishedAt", json!("2026-12-24 03:00:00")),
            (ItemField::PublishedAt, "publishedAt", json!("Thu, 24 Dec 2026 03:00:00 GMT")),
            (ItemField::PublishedAt, "publishedAt", json!("2026-12-24T03:10:00.001Z")),
            (ItemField::PublishedAt, "publishedAt", json!("2026-12-24T12:00:00Z")),
            (ItemField::PublishedAt, "publishedAt", json!("0001-01-01T00:00:00Z")),
            (ItemField::ContentOriginal, "contentOriginal", json!(1)),
            (ItemField::ContentOriginal, "contentOriginal", json!({})),
            (ItemField::ContentOriginal, "contentOriginal", json!(format!("{longest_content}a"))),
        ] {
            let item = item(name, value);
            assert_eq!(NewArticle::read(&item, now()), Err(field), "{:.80}", item[name].to_string());
        }
    }

    #[test]
    fn reports_only_the_first_mistake() {
        let mut item = json!({ "url": 1, "titleOriginal": 1, "lang": 1, "publishedAt": 1, "contentOriginal": 1 });
        for (field, valid) in [
            (ItemField::Url, URL),
            (ItemField::TitleOriginal, "제목"),
            (ItemField::Lang, "ko"),
            (ItemField::PublishedAt, "2026-12-24T03:00:00Z"),
            (ItemField::ContentOriginal, "본문"),
        ] {
            assert_eq!(NewArticle::read(&item, now()), Err(field));
            item[<&str>::from(field)] = valid.into();
        }
        assert!(NewArticle::read(&item, now()).is_ok());
    }

    #[test]
    fn shortens_long_titles_by_characters() {
        let title = "가".repeat(MAX_TITLE_LENGTH);
        for (given, expected) in [
            (title.clone(), &title),
            (format!(" {title}"), &title),
            (format!("{title}나"), &title),
        ] {
            assert_eq!(NewArticle::read(&item("titleOriginal", given), now()).unwrap().title, expected);
        }
    }

    #[test]
    fn converts_publication_times_to_utc() {
        for (text, expected) in [
            ("2026-12-24T12:00:00+09:00", "2026-12-24T03:00:00.000Z"),
            ("2026-12-23T22:00:00.123456-05:00", "2026-12-24T03:00:00.123Z"),
            ("2016-12-31T23:59:60Z", "2017-01-01T00:00:00.000Z"),
        ] {
            assert_eq!(publication_time(text, now()).unwrap().to_string(), expected, "{text}");
        }
    }
}
