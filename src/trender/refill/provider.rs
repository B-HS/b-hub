//! The sites whose articles can be read again, and what is different about each.

use serde::Deserialize;
use url::Url;

/// Where the text of an article is.
#[derive(Clone, Copy, Debug)]
pub enum Body {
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
    pub body: Body,
}

const fn provider(id: &'static str, body: Body) -> Provider {
    Provider { id, body }
}

pub const PROVIDERS: &[Provider] = &[
    provider("zenn-ai", Body::Zenn),
    provider("zenn-llm", Body::Zenn),
    provider("geeknews", Body::Within(&["#topic_contents", r#"[itemprop="articleBody"]"#])),
    provider("aitimes", Body::Within(&["#article-view-content-div"])),
    provider("kakaotech", Body::Nuxt),
    provider("itmedia", Body::Within(&["#cmsBody", ".l-block__main", "#ArticleText", ".inner"])),
    provider("publickey", Body::Within(&["div.entrybody", "#maincol"])),
    provider("hatena-it", Body::Within(&["article", "main", "#main", ".entry-content"])),
    provider("openai", Body::Within(&["article", "main"])),
    provider("huggingface", Body::Within(&["div.blog-content"])),
    provider("deepmind", Body::Within(&["div.rich-text"])),
    provider("google-research", Body::Within(&["div.rich-text"])),
];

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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_source_has_a_name_of_its_own() {
        let ids: BTreeSet<_> = PROVIDERS.iter().map(|provider| provider.id).collect();
        assert_eq!(ids.len(), PROVIDERS.len());
    }

    #[test]
    fn reads_zenn() {
        let address = zenn_article("https://zenn.dev/user/articles/a1");
        assert_eq!(address.as_deref(), Some("https://zenn.dev/api/articles/a1"));
        assert_eq!(zenn_article("https://zenn.dev/"), None);

        assert_eq!(
            read_zenn_article(r#"{"article": {"body_html": "<p>a</p>"}}"#).as_deref(),
            Some("<p>a</p>")
        );
        assert_eq!(read_zenn_article(r#"{"article": {"body_html": null}}"#), None);
    }
}
