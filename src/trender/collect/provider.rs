//! The sites that are read, and what is different about each.

use chrono_tz::Tz;
use serde::Deserialize;
use url::Url;

use super::{Found, feed::publication_time};
use crate::trender::Lang;

/// How many others have to have kept an article of Qiita.
const MIN_QIITA_STOCKS: u32 = 30;

/// Where a source lists its articles.
#[derive(Clone, Copy, Debug)]
pub enum Listing {
    Feed(&'static str),
    /// The articles about a topic.
    Zenn(&'static str),
    /// The articles with a tag that enough people have kept.
    Qiita(&'static str),
}

/// Where the text of an article is.
#[derive(Clone, Copy, Debug)]
pub enum Body {
    /// The list already has it.
    Listed,
    /// In the page, in the longest of these elements.
    Within(&'static [&'static str]),
    /// In the state that the page carries for Nuxt.
    Nuxt,
    Zenn,
}

#[derive(Debug)]
pub struct Provider {
    /// The `provider_key` of its row in `trender_sources`.
    pub id: &'static str,
    pub lang: Lang,
    pub listing: Listing,
    pub body: Body,
}

const fn provider(id: &'static str, lang: Lang, listing: Listing, body: Body) -> Provider {
    Provider { id, lang, listing, body }
}

pub const PROVIDERS: &[Provider] = &[
    provider("zenn-ai", Lang::Ja, Listing::Zenn("ai"), Body::Zenn),
    provider("zenn-llm", Lang::Ja, Listing::Zenn("llm"), Body::Zenn),
    provider("qiita-ai", Lang::Ja, Listing::Qiita("ai"), Body::Listed),
    provider("qiita-llm", Lang::Ja, Listing::Qiita("llm"), Body::Listed),
    provider(
        "geeknews",
        Lang::Ko,
        Listing::Feed("https://news.hada.io/rss/news"),
        Body::Within(&["#topic_contents", r#"[itemprop="articleBody"]"#]),
    ),
    provider(
        "aitimes",
        Lang::Ko,
        Listing::Feed("https://www.aitimes.com/rss/allArticle.xml"),
        Body::Within(&["#article-view-content-div"]),
    ),
    provider(
        "yozm",
        Lang::Ko,
        Listing::Feed("https://yozm.wishket.com/magazine/feed/"),
        Body::Listed,
    ),
    provider("naver-d2", Lang::Ko, Listing::Feed("https://d2.naver.com/d2.atom"), Body::Listed),
    provider("kakaotech", Lang::Ko, Listing::Feed("https://tech.kakao.com/feed"), Body::Nuxt),
    provider(
        "itmedia",
        Lang::Ja,
        Listing::Feed("https://rss.itmedia.co.jp/rss/2.0/aiplus.xml"),
        Body::Within(&["#cmsBody", ".l-block__main", "#ArticleText", ".inner"]),
    ),
    provider(
        "publickey",
        Lang::Ja,
        Listing::Feed("https://www.publickey1.jp/atom.xml"),
        Body::Within(&["div.entrybody", "#maincol"]),
    ),
    provider(
        "hatena-it",
        Lang::Ja,
        Listing::Feed("https://b.hatena.ne.jp/hotentry/it.rss"),
        Body::Within(&["article", "main", "#main", ".entry-content"]),
    ),
    provider(
        "openai",
        Lang::En,
        Listing::Feed("https://openai.com/news/rss.xml"),
        Body::Within(&["article", "main"]),
    ),
    provider(
        "anthropic",
        Lang::En,
        Listing::Feed("https://raw.githubusercontent.com/tim-hilde/anthropic-rss/main/docs/rss.xml"),
        Body::Listed,
    ),
    provider(
        "huggingface",
        Lang::En,
        Listing::Feed("https://huggingface.co/blog/feed.xml"),
        Body::Within(&["div.blog-content"]),
    ),
    provider(
        "deepmind",
        Lang::En,
        Listing::Feed("https://deepmind.google/blog/rss.xml"),
        Body::Within(&["div.rich-text"]),
    ),
    provider(
        "google-research",
        Lang::En,
        Listing::Feed("https://research.google/blog/rss/"),
        Body::Within(&["div.rich-text"]),
    ),
    provider(
        "simon-willison",
        Lang::En,
        Listing::Feed("https://simonwillison.net/atom/everything/"),
        Body::Listed,
    ),
    provider(
        "raschka",
        Lang::En,
        Listing::Feed("https://magazine.sebastianraschka.com/feed"),
        Body::Listed,
    ),
    provider(
        "marktechpost",
        Lang::En,
        Listing::Feed("https://www.marktechpost.com/feed/"),
        Body::Listed,
    ),
];

impl Listing {
    pub fn address(self) -> String {
        match self {
            Self::Feed(address) => address.to_owned(),
            Self::Zenn(topic) => format!("https://zenn.dev/api/articles?topicname={topic}&order=latest"),
            Self::Qiita(tag) => {
                format!("https://qiita.com/api/v2/items?query=tag%3A{tag}%20stocks%3A%3E{MIN_QIITA_STOCKS}&per_page=20")
            }
        }
    }
}

pub fn read_zenn_list(list: &str, zone: Tz) -> Option<Vec<Found>> {
    #[derive(Deserialize)]
    struct List {
        articles: Vec<Article>,
    }

    #[derive(Deserialize)]
    struct Article {
        title: String,
        path: String,
        published_at: Option<String>,
    }

    let list: List = serde_json::from_str(list).ok()?;
    let articles = list.articles.into_iter().map(|article| Found {
        url: format!("https://zenn.dev{}", article.path),
        title: article.title,
        published_at: article.published_at.and_then(|time| publication_time(&time, zone)),
        ..Found::default()
    });
    Some(articles.collect())
}

/// The address of the content of an article, by that of its page.
pub fn zenn_article(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let slug = url.path_segments()?.next_back().filter(|slug| !slug.is_empty())?;
    Some(format!("https://zenn.dev/api/articles/{slug}"))
}

pub fn read_zenn_article(article: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Answer {
        article: Article,
    }

    #[derive(Deserialize)]
    struct Article {
        body_html: Option<String>,
    }

    serde_json::from_str::<Answer>(article).ok()?.article.body_html
}

pub fn read_qiita_list(list: &str, zone: Tz) -> Option<Vec<Found>> {
    #[derive(Deserialize)]
    struct Article {
        title: String,
        url: String,
        created_at: String,
        rendered_body: String,
    }

    let articles: Vec<Article> = serde_json::from_str(list).ok()?;
    let articles = articles.into_iter().map(|article| Found {
        url: article.url,
        title: article.title,
        published_at: publication_time(&article.created_at, zone),
        summary: None,
        content: Some(article.rendered_body),
    });
    Some(articles.collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_source_has_a_name_of_its_own() {
        let ids: BTreeSet<_> = PROVIDERS.iter().map(|provider| provider.id).collect();
        assert_eq!(ids.len(), PROVIDERS.len());
        assert!(PROVIDERS.iter().all(|provider| Url::parse(&provider.listing.address()).is_ok()));
    }

    #[test]
    fn reads_zenn() {
        let list = r#"{"articles": [{"title": "제목", "slug": "a1", "path": "/user/articles/a1", "published_at": "2026-12-27T10:52:03.123+09:00"},
                                    {"title": "둘", "path": "/user/articles/a2", "published_at": null}], "next_page": 2}"#;
        let found = read_zenn_list(list, Tz::Asia__Tokyo).unwrap();
        assert_eq!(found[0].url, "https://zenn.dev/user/articles/a1");
        assert_eq!(found[0].published_at.unwrap().to_string(), "2026-12-27T01:52:03.123Z");
        assert_eq!((found[1].title.as_str(), found[1].published_at), ("둘", None));
        assert_eq!(zenn_article(&found[0].url).as_deref(), Some("https://zenn.dev/api/articles/a1"));
        assert_eq!(zenn_article("https://zenn.dev/"), None);

        assert_eq!(
            read_zenn_article(r#"{"article": {"body_html": "<p>a</p>"}}"#).as_deref(),
            Some("<p>a</p>")
        );
        assert_eq!(read_zenn_article(r#"{"article": {"body_html": null}}"#), None);
        assert_eq!(read_zenn_list("[]", Tz::UTC), None);
    }

    #[test]
    fn reads_qiita() {
        let list = r#"[{"title": "제목", "url": "https://qiita.com/user/items/1", "created_at": "2026-12-15T08:25:18+09:00",
                        "rendered_body": "<p>a</p>", "user": {"id": "user"}}]"#;
        let found = read_qiita_list(list, Tz::Asia__Tokyo).unwrap();
        assert_eq!(found[0].published_at.unwrap().to_string(), "2026-12-14T23:25:18.000Z");
        assert_eq!(found[0].content.as_deref(), Some("<p>a</p>"));
        assert_eq!(read_qiita_list(r#"{"message": "Rate limit exceeded"}"#, Tz::UTC), None);
        assert!(Listing::Qiita("ai").address().contains("query=tag%3Aai%20stocks%3A%3E30&"));
    }
}
