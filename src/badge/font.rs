use std::{sync::LazyLock, time::Duration};

use axum::body::Bytes;
use percent_encoding::utf8_percent_encode;
use regex::Regex;
use reqwest::{Response, StatusCode, header::USER_AGENT};
use serde::Serialize;
use takumi::prelude::{Fonts, GenericFamily};
use tokio::{task::spawn_blocking, time::timeout};
use url::Url;

use super::{
    Badges,
    kept::{self, Kept},
};
use crate::{outbound, painter, uri::COMPONENT};

const SERVICE: &str = "https://fonts.googleapis.com";
const FILE_HOST: &str = "fonts.gstatic.com";
/// For everything that is asked for because of one font.
const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_STYLESHEET_BYTES: usize = 256 * 1024;
/// The largest fonts, which are Chinese, take about half of this.
const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;
const MAX_NAME_LENGTH: usize = 100;
/// How many fonts are loaded at once. All others wait, because the largest take many megabytes until they are open.
pub(super) const LOADED_AT_ONCE: usize = 4;
/// Google sends every browser the format it can read. This one gets files that contain all characters.
const BROWSER: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36";
/// The name of a downloaded font. Names from requests never become part of a style.
const DOWNLOADED: &str = "downloaded";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableFonts {
    local: Vec<LocalFont>,
    google_fonts_supported: bool,
}

#[derive(Serialize)]
struct LocalFont {
    name: &'static str,
    weights: &'static [u16],
}

impl AvailableFonts {
    pub fn get() -> Self {
        Self {
            local: painter::local_fonts().map(|(name, weights)| LocalFont { name, weights }).collect(),
            google_fonts_supported: true,
        }
    }
}

/// What the text of a badge is drawn with.
#[derive(Clone)]
pub(super) struct BadgeFont {
    pub fonts: Fonts,
    pub family: &'static str,
    /// Whether it is the font that was asked for.
    pub is_complete: bool,
}

/// Finds out which font a name stands for. Names that no font can have stand for the usual one.
pub(super) fn known_name(name: &str) -> &str {
    let name = name.trim();
    if let Some((local, _)) = painter::local_fonts().find(|(local, _)| local.eq_ignore_ascii_case(name)) {
        return local;
    }
    let is_possible = (1..=MAX_NAME_LENGTH).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-'))
        && name.parse::<GenericFamily>().is_err();
    if is_possible { name } else { painter::LATIN }
}

fn closest_weight(stylesheet: &str, weight: u16) -> Option<u16> {
    static WEIGHT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"font-weight:\s*(\d+)").expect("the pattern is valid"));

    let offered = WEIGHT.captures_iter(stylesheet).filter_map(|found| found[1].parse().ok());
    offered.min_by_key(|offered: &u16| offered.abs_diff(weight))
}

fn file_address(stylesheet: &str) -> Option<Url> {
    static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"url\(['"]?([^'")]+)['"]?\)"#).expect("the pattern is valid"));

    let address = Url::parse(&ADDRESS.captures(stylesheet)?[1]).ok()?;
    (address.scheme() == "https" && address.host_str() == Some(FILE_HOST)).then_some(address)
}

async fn read_text(response: Response) -> Option<String> {
    let content = outbound::read(response, MAX_STYLESHEET_BYTES).await?;
    String::from_utf8(content.into()).ok()
}

async fn open(file: Bytes, weight: u16) -> Option<(Fonts, usize)> {
    spawn_blocking(move || painter::with_font(DOWNLOADED, weight, &file))
        .await
        .ok()
        .flatten()
}

impl Badges {
    /// Finds a font here or at Google Fonts. Text in fonts that cannot be loaded is drawn in the usual one.
    pub(super) async fn font(&self, name: &str, weight: u16) -> BadgeFont {
        let local = |name| painter::local_font(name, weight);
        if let Some((fonts, family)) = local(name) {
            return BadgeFont {
                fonts,
                family,
                is_complete: true,
            };
        }
        let kept = kept::find_or_load(&self.fonts, (name.to_owned(), weight), self.load_font(name, weight)).await;
        if let Some(fonts) = kept.content {
            return BadgeFont {
                fonts,
                family: DOWNLOADED,
                is_complete: true,
            };
        }
        let (fonts, family) = local(painter::LATIN).expect("the usual font comes with this server");
        BadgeFont {
            fonts,
            family,
            is_complete: false,
        }
    }

    pub(super) async fn load_font(&self, name: &str, weight: u16) -> Kept<Option<Fonts>> {
        let loading = async {
            let _turn = self.font_turns.acquire().await.ok()?;
            self.find_font(name, weight).await
        };
        let (content, size) = timeout(TIMEOUT, loading).await.ok().flatten().unzip();
        Kept {
            is_complete: content.is_some(),
            content,
            size: name.len() + size.unwrap_or_default(),
        }
    }

    async fn find_font(&self, name: &str, weight: u16) -> Option<(Fonts, usize)> {
        if let Some(file) = self.font_files.read(name, weight).await
            && let Some(font) = open(file, weight).await
        {
            return Some(font);
        }
        let file = self.download_font(name, weight).await?;
        let font = open(file.clone(), weight).await?;
        self.font_files.write(name, weight, file).await;
        Some(font)
    }

    async fn download_font(&self, name: &str, weight: u16) -> Option<Bytes> {
        let family = utf8_percent_encode(name, COMPONENT);
        let ask = async |query: String| {
            let request = self.outbound.get(format!("{SERVICE}/{query}&display=swap"));
            request.header(USER_AGENT, BROWSER).send().await.ok()
        };
        let mut response = ask(format!("css2?family={family}:wght@{weight}")).await?;
        if response.status() == StatusCode::BAD_REQUEST {
            // The font lacks this weight. The older address leaves such weights out and lists the others,
            // but its files have only Latin characters.
            let weights = painter::WEIGHTS.map(|weight| weight.to_string()).join(",");
            let offered = read_text(ask(format!("css?family={family}:{weights}")).await?).await?;
            let weight = closest_weight(&offered, weight)?;
            response = ask(format!("css2?family={family}:wght@{weight}")).await?;
        }
        let address = file_address(&read_text(response).await?)?;
        let response = self.outbound.get_guarded(&address).send().await.ok()?;
        outbound::read(response, MAX_FONT_BYTES).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_names() {
        for (name, expected) in [
            ("jetbrains mono", painter::MONOSPACED),
            (" Noto Sans KR ", painter::KOREAN),
            ("PRETENDARD", painter::FALLBACK),
            ("Roboto Slab", "Roboto Slab"),
            ("", painter::LATIN),
            ("sans-serif", painter::LATIN),
            ("Monospace", painter::LATIN),
            ("Inter, sans-serif", painter::LATIN),
            ("a'; color: red", painter::LATIN),
            ("Lobster:wght@400&text=a", painter::LATIN),
            ("나눔고딕", painter::LATIN),
        ] {
            assert_eq!(known_name(name), expected, "{name}");
        }
        assert_eq!(known_name(&"a".repeat(MAX_NAME_LENGTH + 1)), painter::LATIN);
    }

    #[test]
    fn chooses_the_closest_weight() {
        let stylesheet = [300, 400, 700]
            .map(|weight| format!("@font-face {{ font-weight: {weight}; }}"))
            .concat();
        for (weight, expected) in [(100, 300), (400, 400), (500, 400), (600, 700), (900, 700)] {
            assert_eq!(closest_weight(&stylesheet, weight), Some(expected), "{weight}");
        }
        assert_eq!(closest_weight("", 400), None);
    }

    #[test]
    fn takes_files_only_from_google() {
        let file = |address| file_address(&format!("@font-face {{ src: url('{address}') }}"));
        assert!(file("https://fonts.gstatic.com/s/a.woff").is_some());
        for address in [
            "https://example.test/a.woff",
            "http://fonts.gstatic.com/a.woff",
            "https://fonts.gstatic.com@example.test/a.woff",
            "/a.woff",
        ] {
            assert!(file(address).is_none(), "{address}");
        }
    }
}
