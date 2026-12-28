//! Reads articles again whose text was missing when they were stored, for the command that fills them.

mod fetch;
mod page;
mod provider;

use std::{error::Error, io::Write, time::Duration};

use sqlx::MySqlPool;
use tokio::time::sleep;

use self::{
    fetch::Failure,
    provider::{PROVIDERS, Provider},
};
use super::{Trender, ingest::MAX_CONTENT_BYTES};
use crate::{background::Background, outbound::Outbound};

/// Whatever is shorter may be only the summary of an article.
const MAX_SUMMARY_LENGTH: u32 = 400;
/// The site has others to serve as well.
const PAUSE: Duration = Duration::from_secs(1);
/// After so many failures in a row, the site does not want to be asked anymore.
const MAX_FAILURES: u32 = 10;
const SHOWN_EVERY: usize = 50;

struct Short {
    id: i64,
    url: String,
    length: i64,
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
    let provider = provider.ok_or_else(|| format!("{provider_id} 는 본문을 다시 받을 수 있는 소스가 아닙니다"))?;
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
        let content = match self.content(provider, &article.url).await {
            Ok(content) => content,
            Err(failure) => return Ok(Err(failure)),
        };
        let is_longer = |content: &String| i64::try_from(content.chars().count()).is_ok_and(|length| length > article.length);
        if !is_longer(&content) || content.len() > MAX_CONTENT_BYTES {
            return Ok(Ok(false));
        }
        sqlx::query!("UPDATE trender_articles SET content_original = ? WHERE id = ?", content, article.id)
            .execute(&self.database)
            .await?;
        Ok(Ok(true))
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, net::Ipv4Addr, sync::Arc};

    use axum::{
        Router,
        extract::State,
        http::{HeaderValue, StatusCode, Uri, header::LOCATION},
        response::{Html, IntoResponse, Response},
    };
    use tokio::net::TcpListener;

    use super::{provider::Body, *};
    use crate::testing::TestServer;

    const SOURCE: Provider = Provider {
        id: "news-test",
        body: Body::Within(&["article"]),
    };

    type Pages = BTreeMap<String, (StatusCode, String)>;

    /// Answers like the other sites would. Redirects have the address in their content.
    async fn answer(State(pages): State<Arc<Pages>>, uri: Uri) -> Response {
        let Some((status, content)) = pages.get(&uri.to_string()) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if status.is_redirection() {
            return (*status, [(LOCATION, HeaderValue::from_str(content).unwrap())]).into_response();
        }
        (*status, Html(content.clone())).into_response()
    }

    async fn start(name: &str, pages: Pages) -> TestServer {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().fallback(answer).with_state(Arc::new(pages));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let server = TestServer::start_configured(name, |config| config.stand_in = Some(address.parse().unwrap())).await;
        let added = sqlx::query("INSERT INTO trender_sources (provider_key, value) VALUES (?, 'https://news.test/feed')").bind(SOURCE.id);
        added.execute(&server.database).await.unwrap();
        server
    }

    fn page(address: &str, status: StatusCode, content: impl Into<String>) -> (String, (StatusCode, String)) {
        (format!("/{address}"), (status, content.into()))
    }

    #[tokio::test]
    async fn fills_only_what_is_too_short() {
        let long = "가".repeat(400);
        let pages = Pages::from([
            page("news.test/none", StatusCode::OK, "<article><p>Whole</p></article>"),
            page("news.test/summary", StatusCode::OK, format!("<article><p>{long}</p></article>")),
            page("news.test/short", StatusCode::OK, "<article>Short</article>"),
            page("news.test/long", StatusCode::OK, "<article>Other</article>"),
            page("news.test/refused", StatusCode::OK, "<main>Are you a person?</main>"),
            page("news.test/gone", StatusCode::GONE, ""),
            page("news.test/moved", StatusCode::FOUND, "/moved/here"),
            page("news.test/moved/here", StatusCode::OK, "<article>Moved</article>"),
            page("news.test/inside", StatusCode::FOUND, "http://127.0.0.1/secret"),
        ]);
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
            ("moved", None),
            ("inside", None),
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
        let refill = async |is_check: bool| trender.refill(&SOURCE, is_check, Duration::ZERO, &mut Vec::new()).await.unwrap();
        let checked = refill(true).await;
        assert_eq!((checked.found, checked.filled), (7, 0));
        assert_eq!(stored().await, before);

        let refilled = refill(false).await;
        let expected = Refilled {
            found: 7,
            filled: 3,
            unchanged: 1,
            failed: 3,
            has_given_up: false,
        };
        assert_eq!(refilled, expected);
        let expected = [
            ("none", Some("<p>Whole</p>".to_owned())),
            ("summary", Some(format!("<p>{long}</p>"))),
            ("short", Some("Short".to_owned())),
            ("gone", None),
            ("refused", None),
            ("moved", Some("Moved".to_owned())),
            ("inside", None),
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
        let refilled = trender.refill(&SOURCE, false, Duration::ZERO, &mut Vec::new()).await.unwrap();
        assert_eq!((refilled.found, refilled.failed, refilled.has_given_up), (12, 10, true));
        server.stop().await;
    }
}
