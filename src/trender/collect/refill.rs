//! Reads articles again whose text was missing when they were collected. The collector does so for a few that are still in the list of
//! their source, and a command for all of them.

use std::{error::Error, io::Write, time::Duration};

use chrono::TimeDelta;
use sqlx::{MySqlPool, QueryBuilder};
use tokio::time::sleep;

use super::{Body, Failure, Found, MAX_CONTENT_BYTES, PROVIDERS, Provider, Visit};
use crate::{background::Background, outbound::Outbound, time::Timestamp, trender::Trender};

/// Whatever is shorter may be only what the feed says about an article.
const MAX_SUMMARY_LENGTH: u32 = 400;
/// The site has others to serve as well.
const PAUSE: Duration = Duration::from_secs(1);
/// After so many failures in a row, the site does not want to be asked anymore.
const MAX_FAILURES: u32 = 10;
/// How many pages the collector reads again at once.
const MAX_AGAIN: usize = 3;
/// Pages that had no text for so long will hardly get one.
const MAX_AGAIN_AGE: TimeDelta = TimeDelta::days(2);
const SHOWN_EVERY: usize = 50;

struct Short {
    id: i64,
    url: String,
    length: i64,
}

/// A stored article of which there may be more than what the list of its source says.
pub struct Incomplete<'a> {
    id: i64,
    stored: Option<String>,
    listed: &'a Found,
}

/// What became of the articles that were read again.
#[derive(Debug, Default, PartialEq, Eq)]
struct Refilled {
    found: usize,
    filled: usize,
    /// Those that are as short on their page.
    unchanged: usize,
    failed: usize,
    has_given_up: bool,
}

/// Fills the articles of a source that have no text, or not more than a summary. A check only counts them.
pub async fn refill_articles(database: MySqlPool, provider_id: &str, is_check: bool, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let provider = PROVIDERS.iter().find(|provider| provider.id == provider_id);
    let provider = provider.ok_or_else(|| format!("{provider_id} 라는 소스가 없습니다"))?;
    let trender = Trender::new(database, Background::default(), Outbound::new(None), None);
    let refilled = trender.refill(provider, is_check, PAUSE, &mut output).await?;
    if is_check {
        writeln!(output, "본문이 없거나 짧은 기사 {}건. 아무것도 바꾸지 않았습니다.", refilled.found)?;
        return Ok(());
    }
    writeln!(
        output,
        "본문이 없거나 짧은 기사 {}건: 채움 {}, 원래 짧음 {}, 읽지 못함 {}",
        refilled.found, refilled.filled, refilled.unchanged, refilled.failed
    )?;
    if refilled.has_given_up {
        return Err("연달아 읽지 못해 멈췄습니다. 다시 실행하면 남은 기사부터 이어서 합니다".into());
    }
    Ok(())
}

impl Trender {
    /// The newest first.
    pub(super) async fn incomplete<'a>(&self, provider: &Provider, found: &'a [Found]) -> sqlx::Result<Vec<Incomplete<'a>>> {
        if found.is_empty() || matches!(provider.body, Body::Listed) {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT id, url, content_original FROM trender_articles WHERE (content_original IS NULL OR ");
        query.push("CHAR_LENGTH(content_original) < ").push_bind(MAX_SUMMARY_LENGTH);
        query.push(") AND url IN (");
        let mut list = query.separated(", ");
        for article in found {
            list.push_bind(article.url.trim());
        }
        query.push(") ORDER BY id DESC");
        let stored: Vec<(i64, String, Option<String>)> = query.build_query_as().fetch_all(&self.database).await?;
        let incomplete = stored.into_iter().filter_map(|(id, url, stored)| {
            let listed = found.iter().find(|article| article.url.trim() == url)?;
            (stored.is_none() || stored.as_ref() == listed.description()).then_some(Incomplete { id, stored, listed })
        });
        Ok(incomplete.collect())
    }

    /// Reads a few articles again. The others get at least what the list says. Tells how many have more text than before.
    pub(super) async fn complete(&self, visit: &mut Visit<'_>, articles: Vec<Incomplete<'_>>) -> sqlx::Result<usize> {
        let oldest = Timestamp::now() - MAX_AGAIN_AGE;
        let mut asked = 0;
        let mut filled = 0;
        for article in articles {
            let is_recent = article.listed.published_at.is_some_and(|published_at| published_at >= oldest);
            let read = if is_recent && asked < MAX_AGAIN {
                asked += 1;
                visit.content(article.listed).await.ok()
            } else {
                None
            };
            let length = article.stored.as_ref().map_or(0, |stored| stored.chars().count());
            let is_longer = |content: &String| content.chars().count() > length && content.len() <= MAX_CONTENT_BYTES;
            let content = read
                .filter(is_longer)
                .or_else(|| article.listed.description().cloned().filter(is_longer));
            if let Some(content) = content {
                self.fill(article.id, &content).await?;
                filled += 1;
            }
        }
        Ok(filled)
    }

    async fn fill(&self, id: i64, content: &str) -> sqlx::Result<()> {
        sqlx::query!("UPDATE trender_articles SET content_original = ? WHERE id = ?", content, id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    async fn refill(
        &self,
        provider: &Provider,
        is_check: bool,
        pause: Duration,
        output: &mut impl Write,
    ) -> Result<Refilled, Box<dyn Error>> {
        let articles = sqlx::query_as!(
            Short,
            r#"SELECT article.id, article.url, COALESCE(CHAR_LENGTH(article.content_original), 0) AS "length!: i64"
               FROM trender_articles AS article JOIN trender_sources AS source ON source.id = article.source_id
               WHERE source.provider_key = ? AND (article.content_original IS NULL OR CHAR_LENGTH(article.content_original) < ?)
               ORDER BY article.id DESC"#,
            provider.id,
            MAX_SUMMARY_LENGTH
        );
        let articles = articles.fetch_all(&self.database).await?;
        let mut refilled = Refilled {
            found: articles.len(),
            ..Refilled::default()
        };
        if is_check {
            return Ok(refilled);
        }
        let mut failures = 0;
        for (index, article) in articles.into_iter().enumerate() {
            if index > 0 {
                sleep(pause).await;
            }
            if index > 0 && index % SHOWN_EVERY == 0 {
                writeln!(output, "{index}/{}", refilled.found)?;
            }
            if let Ok(is_filled) = self.refill_one(provider, article).await? {
                failures = 0;
                if is_filled {
                    refilled.filled += 1;
                } else {
                    refilled.unchanged += 1;
                }
            } else {
                failures += 1;
                refilled.failed += 1;
            }
            if failures == MAX_FAILURES {
                refilled.has_given_up = true;
                break;
            }
        }
        Ok(refilled)
    }

    /// Reads the page of an article and stores its text if there is more of it. Tells whether there was.
    async fn refill_one(&self, provider: &Provider, article: Short) -> sqlx::Result<Result<bool, Failure>> {
        let found = Found {
            url: article.url,
            ..Found::default()
        };
        let content = match self.content(provider, &found).await {
            Ok(content) => content,
            Err(failure) => return Ok(Err(failure)),
        };
        let is_longer = |content: &String| i64::try_from(content.chars().count()).is_ok_and(|length| length > article.length);
        if !is_longer(&content) || content.len() > MAX_CONTENT_BYTES {
            return Ok(Ok(false));
        }
        self.fill(article.id, &content).await?;
        Ok(Ok(true))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::{
        super::tests::{Pages, SOURCES, page, start},
        *,
    };

    #[tokio::test]
    async fn fills_only_what_is_too_short() {
        let long = "가".repeat(400);
        let mut pages = Pages::from([
            page("news.test/none", "<article><p>Whole</p></article>"),
            page("news.test/summary", format!("<article><p>{long}</p></article>")),
            page("news.test/short", "<article>Short</article>"),
            page("news.test/long", "<article>Other</article>"),
            page("news.test/refused", "<main>Are you a person?</main>"),
        ]);
        pages.insert("/news.test/gone".to_owned(), (StatusCode::GONE, "text/html", Vec::new()));
        let server = start("trender_refill", pages).await;
        let source_id: i64 = sqlx::query_scalar("SELECT id FROM trender_sources WHERE provider_key = 'news-test'")
            .fetch_one(&server.database)
            .await
            .unwrap();
        for (name, content) in [
            ("none", None),
            ("summary", Some("Whole in short")),
            ("short", Some("Short")),
            ("gone", None),
            ("refused", None),
            ("long", Some(long.as_str())),
        ] {
            let added = "INSERT INTO trender_articles (source_id, url, lang, title_original, content_original, sort_at) VALUES (?, ?, 'ko', ?, ?, NOW(3))";
            let added = sqlx::query(added)
                .bind(source_id)
                .bind(format!("https://news.test/{name}"))
                .bind(name)
                .bind(content);
            added.execute(&server.database).await.unwrap();
        }
        let stored = async || -> Vec<(String, Option<String>)> {
            sqlx::query_as("SELECT title_original, content_original FROM trender_articles WHERE source_id = ? ORDER BY id")
                .bind(source_id)
                .fetch_all(&server.database)
                .await
                .unwrap()
        };
        let before = stored().await;
        let trender = &server.state.trender;
        let refill = async |is_check: bool| {
            trender
                .refill(&SOURCES[0], is_check, Duration::ZERO, &mut Vec::new())
                .await
                .unwrap()
        };
        let checked = refill(true).await;
        assert_eq!((checked.found, checked.filled), (5, 0));
        assert_eq!(stored().await, before);

        let refilled = refill(false).await;
        let expected = Refilled {
            found: 5,
            filled: 2,
            unchanged: 1,
            failed: 2,
            has_given_up: false,
        };
        assert_eq!(refilled, expected);
        let expected = [
            ("none", Some("<p>Whole</p>".to_owned())),
            ("summary", Some(format!("<p>{long}</p>"))),
            ("short", Some("Short".to_owned())),
            ("gone", None),
            ("refused", None),
            ("long", Some(long)),
        ];
        assert_eq!(stored().await, expected.map(|(name, content)| (name.to_owned(), content)));
        server.stop().await;
    }

    #[tokio::test]
    async fn stops_when_the_site_refuses() {
        let server = start("trender_refill_refused", Pages::new()).await;
        sqlx::query(
            "INSERT INTO trender_articles (source_id, url, lang, title_original, sort_at)
             WITH RECURSIVE number AS (SELECT 1 AS value UNION ALL SELECT value + 1 FROM number WHERE value < 12)
             SELECT source.id, CONCAT('https://news.test/', number.value), 'ko', '제목', NOW(3)
             FROM number JOIN trender_sources AS source ON source.provider_key = 'news-test'",
        )
        .execute(&server.database)
        .await
        .unwrap();
        let trender = &server.state.trender;
        let refilled = trender.refill(&SOURCES[0], false, Duration::ZERO, &mut Vec::new()).await.unwrap();
        assert_eq!((refilled.found, refilled.failed, refilled.has_given_up), (12, 10, true));
        server.stop().await;
    }
}
