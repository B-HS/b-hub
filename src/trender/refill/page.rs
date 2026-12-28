//! Finds the text of an article in its page.

use std::sync::LazyLock;

use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;

const NOT_TEXT: &str = "script, style, noscript, iframe";

static NUXT_STATE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"<script[^>]*id="__NUXT_DATA__"[^>]*>([\s\S]*?)</script>"#));
static MARKUP: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)</?(p|h2|h3|figure|pre|ul|img)\b"));

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

fn selector(selector: &str) -> Selector {
    Selector::parse(selector).expect("the selector is valid")
}

/// The content of the element with the most text among those that the selectors find.
pub fn longest(page: &str, selectors: &[&str]) -> Option<String> {
    let mut page = Html::parse_document(page);
    let hidden: Vec<_> = page.select(&selector(NOT_TEXT)).map(|element| element.id()).collect();
    for id in hidden {
        if let Some(mut element) = page.tree.get_mut(id) {
            element.detach();
        }
    }
    let mut longest = None;
    let mut most = 0;
    for name in selectors {
        for element in page.select(&selector(name)) {
            let length = element.text().collect::<String>().trim().chars().count();
            if length > most {
                (longest, most) = (Some(element), length);
            }
        }
    }
    longest.map(|element| element.inner_html().trim().to_owned())
}

/// The longest markup in the state that a page made with Nuxt carries.
pub fn nuxt_body(page: &str) -> Option<String> {
    let state = NUXT_STATE.captures(page)?;
    let values: Vec<Value> = serde_json::from_str(&state[1]).ok()?;
    let texts = values.into_iter().filter_map(|value| match value {
        Value::String(text) if MARKUP.is_match(&text) => Some(text),
        _ => None,
    });
    texts.reduce(|longest, text| if text.len() > longest.len() { text } else { longest })
}

#[cfg(test)]
mod tests {
    use super::{
        super::provider::{Body, PROVIDERS},
        *,
    };

    #[test]
    fn takes_the_element_with_the_most_text() {
        let page = "<html><body><main><nav>Menu</nav><article><p>Short</p></article>
            <article> <p>Much <b>longer</b></p><script>const veryLong = 'this is not text at all'</script><iframe src=\"a\"></iframe></article>
            </main></body></html>";
        assert_eq!(longest(page, &["#none", "article"]).as_deref(), Some("<p>Much <b>longer</b></p>"));
        // Only what is longer takes the place of what was found before.
        assert_eq!(longest("<i>12</i><b>34</b>", &["b", "i"]).as_deref(), Some("34"));
        for (page, selectors) in [
            (page, &["#none"][..]),
            ("<article> <img src=\"a\"> </article>", &["article"]),
            ("", &["body"]),
        ] {
            assert_eq!(longest(page, selectors), None);
        }
    }

    #[test]
    fn reads_the_state_of_nuxt() {
        let page = r#"<script type="application/json" id="__NUXT_DATA__" data-ssr="true">[1, "plain and really long text without markup",
            "<p>Short</p>", {"a": 1}, "<h2>Title</h2><p>Longer</p>", "<p>Short</p>"]</script>"#;
        assert_eq!(nuxt_body(page).as_deref(), Some("<h2>Title</h2><p>Longer</p>"));
        for page in [
            "",
            r#"<script id="__NUXT_DATA__">["text"]</script>"#,
            r#"<script id="__NUXT_DATA__">{</script>"#,
        ] {
            assert_eq!(nuxt_body(page), None, "{page}");
        }
    }

    #[test]
    fn every_selector_is_valid() {
        for provider in PROVIDERS {
            if let Body::Within(selectors) = provider.body {
                assert!(!selectors.is_empty(), "{}", provider.id);
                assert_eq!(longest("<p></p>", selectors), None);
            }
        }
    }
}
