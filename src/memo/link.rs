//! What a page on the web says about itself, for bookmarks.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION, USER_AGENT};
use scraper::{Html, Selector};
use serde::Serialize;
use tokio::time::timeout;
use url::Url;

use super::Memo;
use crate::{
    domain::Domain,
    error::Result,
    heavy::{self, Lane},
    outbound,
    public_host::is_public,
    web_page,
};

const AGENT: &str = "hub-memo/1.0 (link preview)";
/// Pages say this at their start, and the rest is not read.
const MAX_PAGE_BYTES: usize = 512 * 1024;
const MAX_REDIRECTS: usize = 5;
/// Somebody waits for it.
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_TITLE_CHARS: usize = 300;
const MAX_DESCRIPTION_CHARS: usize = 600;
const MAX_ADDRESS_BYTES: usize = 2048;

/// Everything but the address is missing when the page says nothing, or cannot be read.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    url: String,
    title: Option<String>,
    description: Option<String>,
    site_name: Option<String>,
    image_url: Option<String>,
    icon_url: Option<String>,
}

impl LinkPreview {
    fn read(url: &str, base: &Url, page: &str) -> Self {
        let page = Html::parse_document(page);
        let find = |selectors: &[&str], attribute: &str| {
            let mut found = selectors.iter().filter_map(|&selector| {
                let element = page.select(&Selector::parse(selector).expect("the selector is valid")).next()?;
                let value = element.value().attr(attribute)?.trim();
                (!value.is_empty()).then(|| value.to_owned())
            });
            found.next()
        };
        let title = Selector::parse("head title, body title").expect("the selector is valid");
        let title_of_tab = || page.select(&title).next().map(|title| title.text().collect::<String>());
        let address = |found: Option<String>| {
            let address = base.join(&found?).ok()?;
            let is_usable = matches!(address.scheme(), "http" | "https") && address.as_str().len() <= MAX_ADDRESS_BYTES;
            is_usable.then(|| address.into())
        };
        Self {
            url: url.to_owned(),
            title: find(&["meta[property='og:title']", "meta[name='twitter:title']"], "content")
                .or_else(title_of_tab)
                .and_then(|title| shorten(&title, MAX_TITLE_CHARS)),
            description: find(
                &[
                    "meta[property='og:description']",
                    "meta[name='description']",
                    "meta[name='twitter:description']",
                ],
                "content",
            )
            .and_then(|description| shorten(&description, MAX_DESCRIPTION_CHARS)),
            site_name: find(&["meta[property='og:site_name']"], "content").and_then(|name| shorten(&name, MAX_TITLE_CHARS)),
            image_url: address(find(&["meta[property='og:image']", "meta[name='twitter:image']"], "content")),
            icon_url: address(find(&["link[rel~='icon']", "link[rel='apple-touch-icon']"], "href")),
        }
    }
}

/// One line of a text.
fn shorten(text: &str, max_chars: usize) -> Option<String> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then(|| words.chars().take(max_chars).collect())
}

impl Memo {
    /// Says what a page is about. The address comes from a request, and never leads into the network of this server.
    pub async fn preview_link(&self, address: &str) -> Result<LinkPreview> {
        let nothing = LinkPreview {
            url: address.to_owned(),
            ..LinkPreview::default()
        };
        let Some((base, page)) = timeout(TIMEOUT, self.read_page(address)).await.ok().flatten() else {
            return Ok(nothing);
        };
        let address = address.to_owned();
        Ok(heavy::run(Domain::Memo, Lane::Shared, move || LinkPreview::read(&address, &base, &page)).await?)
    }

    /// Reads the start of a page, and tells where it was in the end.
    async fn read_page(&self, address: &str) -> Option<(Url, String)> {
        let mut url = Url::parse(address.trim()).ok()?;
        for _ in 0..=MAX_REDIRECTS {
            let is_website = matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(is_public);
            if !is_website || !url.username().is_empty() || url.password().is_some() {
                return None;
            }
            let request = self.outbound.get_guarded(&url).timeout(TIMEOUT);
            let response = request
                .header(USER_AGENT, AGENT)
                .header(ACCEPT, "text/html,application/xhtml+xml")
                .send()
                .await
                .ok()?;
            let header = |name| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            if response.status().is_redirection() {
                url = url.join(&header(LOCATION)?).ok()?;
                continue;
            }
            let content_type = header(CONTENT_TYPE)?;
            if !content_type.to_lowercase().contains("html") {
                return None;
            }
            let content = outbound::read_start(response, MAX_PAGE_BYTES).await?;
            return Some((url, web_page::decode(&content, Some(&content_type))));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(page: &str) -> LinkPreview {
        LinkPreview::read("https://example.com/a", &"https://www.example.com/post/1".parse().unwrap(), page)
    }

    #[test]
    fn reads_what_a_page_says_about_itself() {
        let page = "<html><head><title>탭의 제목</title>
            <meta property=\"og:title\" content=\" 오사카\n 여행 \"><meta name=description content=\"사흘 동안\">
            <meta property=\"og:site_name\" content=\"여행 노트\"><meta property=\"og:image\" content=\"../cover.png\">
            <link rel=\"shortcut icon\" href=\"/favicon.ico\"></head>";
        let expected = LinkPreview {
            url: "https://example.com/a".to_owned(),
            title: Some("오사카 여행".to_owned()),
            description: Some("사흘 동안".to_owned()),
            site_name: Some("여행 노트".to_owned()),
            image_url: Some("https://www.example.com/cover.png".to_owned()),
            icon_url: Some("https://www.example.com/favicon.ico".to_owned()),
        };
        assert_eq!(read(page), expected);
    }

    #[test]
    fn leaves_out_what_a_page_does_not_say() {
        let preview = read(
            "<title>제목만</title><meta property=\"og:title\" content=\" \"><meta property=\"og:image\" content=\"javascript:alert(1)\">",
        );
        assert_eq!(preview.title.as_deref(), Some("제목만"));
        assert_eq!((preview.description, preview.image_url), (None, None));
        assert_eq!(read("").title, None);
        assert_eq!(
            read(&format!("<title>{}</title>", "가".repeat(400))).title.unwrap().chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
