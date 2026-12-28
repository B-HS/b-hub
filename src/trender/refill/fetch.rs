//! Reads the text of an article from its site.

use std::{io::Read, time::Duration};

use encoding_rs::{Encoding, UTF_8};
use flate2::read::GzDecoder;
use regex::Regex;
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION, USER_AGENT};
use url::Url;

use super::{
    page,
    provider::{self, Body, Provider},
};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    outbound,
    public_host::is_public,
    trender::Trender,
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

/// Why something could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The address leads to something that is not a website.
    Address,
    /// The server did not answer with a page that is small enough.
    Unavailable,
    /// The answer is not what the source used to send. Some sites ask for proof of a person instead.
    Unreadable,
    /// This server had no time to read it.
    Busy,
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

impl Trender {
    /// The text of an article. A page that has none where it used to be is not the page of an article.
    pub(super) async fn content(&self, provider: &Provider, url: &str) -> Result<String, Failure> {
        let body = provider.body;
        let address = match body {
            Body::Within(_) | Body::Nuxt => url.to_owned(),
            Body::Zenn => provider::zenn_article(url).ok_or(Failure::Address)?,
        };
        let page = self.fetch(&address).await?;
        let read = heavy::run(Domain::Trender, Lane::Shared, move || match body {
            Body::Within(selectors) => page::longest(&page, selectors),
            Body::Nuxt => page::nuxt_body(&page),
            Body::Zenn => provider::read_zenn_article(&page),
        });
        read.await.map_err(|_| Failure::Busy)?.ok_or(Failure::Unreadable)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pages_in_their_encoding() {
        let text = "한글";
        let encoded = encoding_rs::EUC_KR.encode(text).0;
        assert_eq!(decode(&encoded, Some("text/html; charset=EUC-KR")), text);
        assert_eq!(decode(text.as_bytes(), Some("text/html; charset=unknown")), text);
        assert_eq!(decode(text.as_bytes(), None), text);
    }

    #[test]
    fn unpacks_what_was_compressed_without_asking() {
        let packed = |content: &[u8]| {
            let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            std::io::Write::write_all(&mut encoder, content).unwrap();
            encoder.finish().unwrap()
        };
        assert_eq!(unpack(b"<html/>").unwrap(), b"<html/>");
        assert_eq!(unpack(&packed(b"<html/>")).unwrap(), b"<html/>");
        assert_eq!(unpack(&packed(&vec![b' '; MAX_PAGE_BYTES])).unwrap().len(), MAX_PAGE_BYTES);
        assert_eq!(unpack(&packed(&vec![b' '; MAX_PAGE_BYTES + 1])), None);
        assert_eq!(unpack(&packed(b"<html/>")[..8]), None);
    }
}
