//! Gathers the new articles of news sites and the blogs of companies.

mod feed;
mod page;
mod provider;
mod refill;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, io::Read, time::Duration};

use chrono::TimeDelta;
use encoding_rs::{Encoding, UTF_8};
use flate2::read::GzDecoder;
use futures_util::{StreamExt, stream};
use regex::Regex;
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION, USER_AGENT};
use serde::Serialize;
use serde_json::json;
use strum::IntoStaticStr;
use url::Url;

pub use self::refill::refill_articles;

use self::provider::{Body, Listing, PROVIDERS, Provider};
use super::{
    Lang, Trender,
    ingest::{MAX_CONTENT_BYTES, MAX_LEAD},
};
use crate::{
    domain::Domain,
    error::{AppError, Result},
    heavy::{self, Lane},
    outbound,
    public_host::is_public,
    time::Timestamp,
};

const AGENT: &str = "hub-trender/1.0 (+https://trend.gumyo.net)";
const ACCEPTED: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.9,*/*;q=0.8";
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
/// How everything starts that was compressed with gzip.
const GZIP: [u8; 2] = [0x1f, 0x8b];
/// Where a page names its encoding, unless the server did.
const HEAD_BYTES: usize = 2048;
/// Some feeds list everything that was ever published.
const MAX_AGE: TimeDelta = TimeDelta::days(14);
/// How many articles of a source are stored at once. The others follow the next time.
const MAX_NEW: usize = 15;
const SOURCES_AT_ONCE: usize = 4;
/// After so many pages in a row without a text, the site does not want to be asked for now.
const MAX_REFUSALS: usize = 3;

/// An article in the list of a source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Found {
    url: String,
    title: String,
    published_at: Option<Timestamp>,
    summary: Option<String>,
    content: Option<String>,
}

impl Found {
    /// What the list says about it, for when its page cannot be read. The content comes last, because at some sources it is only
    /// buttons around the summary.
    fn description(&self) -> Option<&String> {
        self.summary.as_ref().or(self.content.as_ref())
    }
}

/// Why something could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoStaticStr, Serialize)]
#[serde(rename_all = "camelCase")]
#[strum(serialize_all = "camelCase")]
enum Failure {
    /// The address leads to something that is not a website.
    Address,
    /// The server did not answer with a page that is small enough.
    Unavailable,
    /// The answer is not what the source used to send. Some sites ask for proof of a person instead.
    Unreadable,
    /// This server had no time to read it.
    Busy,
    NotStored,
}

/// What became of one source.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceReport {
    provider: &'static str,
    /// Articles that are not too old.
    recent: usize,
    /// Those that were not stored before.
    new: usize,
    inserted: u64,
    rejected: usize,
    /// New articles of which only the list could be read.
    unread: usize,
    /// Articles from before that got their text now.
    filled: usize,
    failure: Option<Failure>,
}

#[derive(Debug, Serialize)]
pub struct Collected {
    inserted: u64,
    sources: Vec<SourceReport>,
}

impl SourceReport {
    fn failed(provider: &Provider, failure: Failure) -> Self {
        tracing::warn!(
            provider = provider.id,
            reason = <&str>::from(failure),
            "the articles of a source could not be collected"
        );
        Self {
            failure: Some(failure),
            ..Self::of(provider)
        }
    }

    fn of(provider: &Provider) -> Self {
        Self {
            provider: provider.id,
            recent: 0,
            new: 0,
            inserted: 0,
            rejected: 0,
            unread: 0,
            filled: 0,
            failure: None,
        }
    }
}

/// Reads the articles of a source one after another. Sites that refuse are left alone until the next time.
struct Visit<'a> {
    trender: &'a Trender,
    provider: &'a Provider,
    /// How many pages in a row had no text, by the site that they are from.
    refusals: HashMap<String, usize>,
}

impl Visit<'_> {
    async fn content(&mut self, article: &Found) -> Result<String, Failure> {
        let url = Url::parse(article.url.trim()).map_err(|_| Failure::Address)?;
        let host = url.host_str().ok_or(Failure::Address)?;
        if self.refusals.get(host).is_some_and(|refusals| *refusals >= MAX_REFUSALS) {
            return Err(Failure::Unavailable);
        }
        let content = self.trender.content(self.provider, article).await;
        match content {
            Ok(_) => {
                self.refusals.remove(host);
            }
            Err(Failure::Unavailable | Failure::Unreadable) => {
                let refusals = self.refusals.entry(host.to_owned()).or_default();
                *refusals += 1;
                if *refusals == MAX_REFUSALS {
                    tracing::warn!(provider = self.provider.id, host, "a site refuses to show its articles");
                }
            }
            Err(_) => {}
        }
        content
    }
}

/// Some servers compress their answer although nobody asked for it.
fn unpack(content: &[u8]) -> Option<Vec<u8>> {
    if !content.starts_with(&GZIP) {
        return Some(content.to_vec());
    }
    let mut unpacked = Vec::new();
    let limit = MAX_PAGE_BYTES as u64 + 1;
    GzDecoder::new(content).take(limit).read_to_end(&mut unpacked).ok()?;
    (unpacked.len() <= MAX_PAGE_BYTES).then_some(unpacked)
}

/// Reads a page in the encoding that it names.
fn decode(content: &[u8], content_type: Option<&str>) -> String {
    let named = |text: &str, pattern: &str| {
        let label = Regex::new(pattern).expect("the pattern is valid").captures(text)?;
        Encoding::for_label(label[1].as_bytes())
    };
    let encoding = content_type
        .and_then(|content_type| named(content_type, r#"(?i)charset=["']?([\w-]+)"#))
        .or_else(|| {
            let head = String::from_utf8_lossy(&content[..content.len().min(HEAD_BYTES)]);
            named(&head, r#"(?i)<meta[^>]+charset=["']?([\w-]+)"#)
        });
    encoding.unwrap_or(UTF_8).decode(content).0.into_owned()
}

/// Does work that takes a while in the background.
async fn read<T: Send + 'static>(work: impl FnOnce() -> Option<T> + Send + 'static) -> Result<T, Failure> {
    let read = heavy::run(Domain::Trender, Lane::Shared, work).await;
    read.map_err(|_| Failure::Busy)?.ok_or(Failure::Unreadable)
}

impl Trender {
    /// Stores the articles that are new since the last time. A source that does not answer does not hold back the others.
    pub async fn collect(&self) -> Result<Collected> {
        self.collect_from(PROVIDERS, false).await
    }

    /// Tells how many articles [`Self::collect`] would store now, without storing any.
    pub async fn preview_collection(&self) -> Result<Collected> {
        self.collect_from(PROVIDERS, true).await
    }

    async fn collect_from(&self, providers: &'static [Provider], is_preview: bool) -> Result<Collected> {
        let sources: Vec<_> = stream::iter(0..providers.len())
            .map(|index| async move {
                let provider = &providers[index];
                let report = self.collect_source(provider, is_preview).await;
                report.unwrap_or_else(|failure| SourceReport::failed(provider, failure))
            })
            .buffered(SOURCES_AT_ONCE)
            .collect()
            .await;
        if sources.iter().all(|report| report.failure.is_some()) {
            return Err(AppError::InternalError("no source could be read".into()));
        }
        Ok(Collected {
            inserted: sources.iter().map(|report| report.inserted).sum(),
            sources,
        })
    }

    async fn collect_source(&self, provider: &'static Provider, is_preview: bool) -> Result<SourceReport, Failure> {
        let now = Timestamp::now();
        let mut found = self.list(provider).await?;
        found.retain(|article| article.published_at.is_none_or(|published_at| published_at >= now - MAX_AGE));
        let recent = found.len();
        let new = self.only_new(&found).await?;
        let report = SourceReport {
            recent,
            new: new.len(),
            ..SourceReport::of(provider)
        };
        if is_preview {
            return Ok(report);
        }

        let incomplete = self.incomplete(provider, &found).await.map_err(|error| {
            tracing::warn!(%error, "incomplete articles could not be looked up");
            Failure::NotStored
        })?;
        let mut visit = Visit {
            trender: self,
            provider,
            refusals: HashMap::new(),
        };
        let mut unread = 0;
        let mut items = Vec::new();
        for article in new.into_iter().take(MAX_NEW) {
            let content = match visit.content(article).await {
                Ok(content) => Some(content),
                // It is read the next time.
                Err(Failure::Busy) => continue,
                Err(_) => {
                    unread += 1;
                    article.description().cloned()
                }
            };
            // A site that is ahead of the time gave a wrong one.
            let published_at = article.published_at.filter(|published_at| *published_at <= now + MAX_LEAD);
            items.push(json!({
                "url": article.url,
                "titleOriginal": article.title,
                "lang": <&str>::from(provider.lang),
                "publishedAt": published_at,
                "contentOriginal": content.filter(|content| content.len() <= MAX_CONTENT_BYTES),
            }));
        }
        let stored = self.ingest(provider.id.to_owned(), items).await.map_err(|error| {
            tracing::warn!(%error, provider = provider.id, "collected articles could not be stored");
            Failure::NotStored
        })?;
        let filled = self.complete(&mut visit, incomplete).await.unwrap_or_else(|error| {
            tracing::warn!(%error, provider = provider.id, "incomplete articles could not be filled");
            0
        });
        Ok(SourceReport {
            inserted: stored.inserted,
            rejected: stored.rejected.len(),
            unread,
            filled,
            ..report
        })
    }

    /// Leaves out articles that are stored already, or are in the list twice.
    async fn only_new<'a>(&self, found: &'a [Found]) -> Result<Vec<&'a Found>, Failure> {
        if found.is_empty() {
            return Ok(Vec::new());
        }
        let urls: Vec<_> = found.iter().map(|article| article.url.clone()).collect();
        let missing = self.missing_urls(&urls).await.map_err(|error| {
            tracing::warn!(%error, "stored articles could not be looked up");
            Failure::NotStored
        })?;
        let found: HashMap<_, _> = found.iter().rev().map(|article| (article.url.trim(), article)).collect();
        Ok(missing.iter().filter_map(|url| found.get(url.as_str()).copied()).collect())
    }

    async fn list(&self, provider: &Provider) -> Result<Vec<Found>, Failure> {
        let list = self.fetch(&provider.listing.address()).await?;
        let (listing, zone) = (provider.listing, provider.lang.zone());
        read(move || match listing {
            Listing::Feed(_) => feed::read(&list, zone),
            Listing::Zenn(_) => provider::read_zenn_list(&list, zone),
            Listing::Qiita(_) => provider::read_qiita_list(&list, zone),
        })
        .await
    }

    /// The text of an article. A page that has none where it used to be is not the page of an article.
    async fn content(&self, provider: &Provider, article: &Found) -> Result<String, Failure> {
        let body = provider.body;
        let address = match body {
            Body::Listed => return article.content.clone().ok_or(Failure::Unreadable),
            Body::Within(_) | Body::Nuxt => article.url.clone(),
            Body::Zenn => provider::zenn_article(&article.url).ok_or(Failure::Address)?,
        };
        let page = self.fetch(&address).await?;
        read(move || match body {
            Body::Listed => None,
            Body::Within(selectors) => page::longest(&page, selectors),
            Body::Nuxt => page::nuxt_body(&page),
            Body::Zenn => provider::read_zenn_article(&page),
        })
        .await
    }

    /// Asks for a page. The addresses come from other sites, so none may lead into the network of this server, however often it is
    /// redirected.
    async fn fetch(&self, address: &str) -> Result<String, Failure> {
        let mut url = Url::parse(address.trim()).map_err(|_| Failure::Address)?;
        for _ in 0..=MAX_REDIRECTS {
            let is_website = matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(is_public);
            if !is_website || !url.username().is_empty() || url.password().is_some() {
                return Err(Failure::Address);
            }
            let request = self.outbound.get_guarded(&url).timeout(FETCH_TIMEOUT);
            let request = request.header(USER_AGENT, AGENT).header(ACCEPT, ACCEPTED);
            let response = request.send().await.map_err(|_| Failure::Unavailable)?;
            let header = |name| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            if response.status().is_redirection() {
                let target = header(LOCATION).ok_or(Failure::Unavailable)?;
                url = url.join(&target).map_err(|_| Failure::Address)?;
                continue;
            }
            let content_type = header(CONTENT_TYPE);
            let content = outbound::read(response, MAX_PAGE_BYTES).await.ok_or(Failure::Unavailable)?;
            let content = unpack(&content).ok_or(Failure::Unreadable)?;
            return Ok(decode(&content, content_type.as_deref()));
        }
        Err(Failure::Unavailable)
    }
}

impl Lang {
    /// Where the clocks of its sites are, for times that do not say it.
    fn zone(self) -> chrono_tz::Tz {
        match self {
            Self::Ko => chrono_tz::Asia::Seoul,
            Self::Ja => chrono_tz::Asia::Tokyo,
            Self::En => chrono_tz::UTC,
        }
    }
}
