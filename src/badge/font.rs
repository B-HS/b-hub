use std::{sync::LazyLock, time::Duration};

use axum::body::Bytes;
use percent_encoding::utf8_percent_encode;
use regex::Regex;
use reqwest::header::USER_AGENT;
use serde::Serialize;
use takumi::prelude::Fonts;

use super::Badges;
use crate::{painter, uri::COMPONENT};

const STYLESHEET_URL: &str = "https://fonts.googleapis.com/css2";
const TIMEOUT: Duration = Duration::from_secs(8);
/// Google sends every browser the format it can read. This one gets files that contain all characters.
const BROWSER: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36";
/// The name of a downloaded font. Names from requests never become part of a style.
const DOWNLOADED: &str = "downloaded";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableFonts {
    local: [LocalFont; 2],
    google_fonts_supported: bool,
}

#[derive(Serialize)]
struct LocalFont {
    name: &'static str,
    weights: [u16; 2],
}

pub const AVAILABLE_FONTS: AvailableFonts = AvailableFonts {
    local: [
        LocalFont {
            name: painter::LATIN,
            weights: painter::LOCAL_WEIGHTS,
        },
        LocalFont {
            name: painter::KOREAN,
            weights: painter::LOCAL_WEIGHTS,
        },
    ],
    google_fonts_supported: true,
};

impl Badges {
    /// Finds a font here or at Google Fonts. Text in unknown fonts is drawn in the usual one.
    pub(super) async fn font(&self, name: &str, weight: u16) -> (Fonts, &'static str) {
        for local in [painter::LATIN, painter::KOREAN] {
            if name == local {
                return (painter::local_fonts(), local);
            }
        }
        let key = (name.to_owned(), weight);
        if let Some(fonts) = self.fonts.get(&key).await {
            return (fonts, DOWNLOADED);
        }
        let file = self.download_font(name, weight).await;
        match file.and_then(|file| painter::with_font(DOWNLOADED, weight, &file)) {
            Some(fonts) => {
                self.fonts.insert(key, fonts.clone()).await;
                (fonts, DOWNLOADED)
            }
            None => (painter::local_fonts(), painter::LATIN),
        }
    }

    async fn download_font(&self, name: &str, weight: u16) -> Option<Bytes> {
        static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"url\(['"]?([^'")]+)['"]?\)"#).expect("the pattern is valid"));

        let family = utf8_percent_encode(name, COMPONENT);
        let stylesheet = format!("{STYLESHEET_URL}?family={family}:wght@{weight}&display=swap");
        let request = self.outbound.get(stylesheet).header(USER_AGENT, BROWSER).timeout(TIMEOUT);
        let stylesheet = request.send().await.ok()?.error_for_status().ok()?.text().await.ok()?;
        let address = &ADDRESS.captures(&stylesheet)?[1];
        let response = self.outbound.get(address).timeout(TIMEOUT).send().await.ok()?;
        response.error_for_status().ok()?.bytes().await.ok()
    }
}
