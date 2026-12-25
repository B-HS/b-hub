use axum::{body::Bytes, http::header::CONTENT_TYPE};
use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::Deserialize;

use super::{
    Access, Spotify,
    player::{NowPlaying, Track},
};
use crate::error::Result;

const IDLE: &str = include_str!("idle.svg");
const PLAYING: &str = include_str!("playing.svg");
const PLAYER: &str = include_str!("player.html");
const NO_COVER: &str = r##"<rect x="20" y="20" width="100" height="100" rx="8" fill="#282828"/>"##;
const MAX_RADIUS: u32 = 50;
const MAX_TITLE_CHARS: usize = 30;
const MAX_ARTIST_CHARS: usize = 35;
const MAX_ALBUM_CHARS: usize = 38;

/// How a widget looks. Values that make no sense are replaced by the defaults.
#[derive(Debug, PartialEq, Eq)]
pub struct Theme {
    radius: String,
    background: String,
    color: String,
    secondary: String,
    accent: String,
}

#[derive(Default, Deserialize, Validate)]
#[serde(default)]
#[garde(allow_unvalidated)]
pub struct ThemeQuery {
    radius: String,
    bg: String,
    color: String,
    secondary: String,
    accent: String,
}

impl From<ThemeQuery> for Theme {
    fn from(query: ThemeQuery) -> Self {
        let color = |color: String, default: &str| {
            let is_valid = (3..=8).contains(&color.len()) && color.chars().all(|char| char.is_ascii_hexdigit());
            if is_valid { color } else { default.to_owned() }
        };
        let radius = query.radius.parse().ok().filter(|radius: &u32| *radius <= MAX_RADIUS);
        Self {
            radius: radius.unwrap_or(12).to_string(),
            background: color(query.bg, "191414"),
            color: color(query.color, "ffffff"),
            secondary: color(query.secondary, "b3b3b3"),
            accent: color(query.accent, "1DB954"),
        }
    }
}

impl Theme {
    fn value(&self, name: &str) -> Option<&str> {
        Some(match name {
            "radius" => &self.radius,
            "bg" => &self.background,
            "color" => &self.color,
            "secondary" => &self.secondary,
            "accent" => &self.accent,
            _ => return None,
        })
    }

    /// Replaces the names in double braces. Inserted values are not searched for names again.
    fn fill(&self, template: &str, values: &[(&str, &str)]) -> String {
        let mut parts = template.split("{{");
        let mut filled = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let (name, rest) = part.split_once("}}").expect("the templates are complete");
            let value = values.iter().find(|(known, _)| *known == name).map(|(_, value)| *value);
            filled.push_str(value.or_else(|| self.value(name)).expect("the templates use known names"));
            filled.push_str(rest);
        }
        filled
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

impl Spotify {
    /// Draws what an account is playing, for places that only accept images.
    pub async fn draw_widget(&self, access: Access, theme: &Theme) -> Result<String> {
        let NowPlaying {
            is_playing: true,
            track: Some(track),
            ..
        } = self.now_playing(access).await?
        else {
            return Ok(theme.fill(IDLE, &[]));
        };
        let cover = self.cover(&track).await;
        Ok(theme.fill(
            PLAYING,
            &[
                ("cover", cover.as_deref().unwrap_or(NO_COVER)),
                ("track", &escape(&shorten(&track.name, MAX_TITLE_CHARS))),
                ("artist", &escape(&shorten(&track.artist, MAX_ARTIST_CHARS))),
                ("album", &escape(&shorten(&track.album, MAX_ALBUM_CHARS))),
            ],
        ))
    }

    /// The address of a widget, or of something below it.
    pub(super) fn widget_address(&self, token: &str, path: &str) -> String {
        self.public_url.to(&format!("/api/spotify/playing/{token}{path}"))
    }

    /// Creates a page that keeps showing what an account is playing.
    pub fn widget_page(&self, token: &str, theme: &Theme) -> String {
        let address = self.widget_address(token, "/data");
        let address = serde_json::to_string(&address).expect("text can always be written as JSON");
        theme.fill(PLAYER, &[("data_url", &address.replace('<', "\\x3c"))])
    }

    /// Embeds the cover of an album, because images cannot load other images.
    async fn cover(&self, track: &Track) -> Option<String> {
        let address = track.album_art.as_deref()?;
        let load = async {
            let response = self.outbound.get(address).send().await?.error_for_status()?;
            let kind = response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
            let prefix = format!("data:{};base64,", kind.unwrap_or("image/jpeg"));
            let content = BASE64_STANDARD.encode(response.bytes().await?);
            Ok::<_, reqwest::Error>(Bytes::from(prefix + &content))
        };
        let cover = self.covers.try_get_with_by_ref(address, load).await;
        let cover = cover
            .inspect_err(|error| tracing::warn!(%error, "an album cover could not be loaded"))
            .ok()?;
        let image = escape(std::str::from_utf8(&cover).ok()?);
        Some(format!(
            r#"<clipPath id="art-clip"><rect x="20" y="20" width="100" height="100" rx="8"/></clipPath>
    <image href="{image}" x="20" y="20" width="100" height="100" clip-path="url(#art-clip)" preserveAspectRatio="xMidYMid slice"/>"#
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_senseless_values() {
        let theme = Theme::from(ThemeQuery {
            radius: "51".to_owned(),
            bg: "abc".to_owned(),
            color: "red".to_owned(),
            secondary: "\"/><script>".to_owned(),
            accent: "123456789".to_owned(),
        });
        let expected = ThemeQuery {
            bg: "abc".to_owned(),
            ..ThemeQuery::default()
        };
        assert_eq!(theme, expected.into());
    }

    #[test]
    fn never_reads_inserted_values_as_names() {
        let theme = Theme::from(ThemeQuery::default());
        assert_eq!(
            theme.fill("a {{track}} {{accent}} b", &[("track", "{{color}}")]),
            "a {{color}} 1DB954 b"
        );
    }

    #[test]
    fn fills_every_template() {
        let theme = Theme::from(ThemeQuery::default());
        let values = [("cover", ""), ("track", ""), ("artist", ""), ("album", ""), ("data_url", "")];
        for template in [IDLE, PLAYING, PLAYER] {
            assert!(!theme.fill(template, &values).contains("{{"));
        }
    }

    #[test]
    fn shortens_long_titles() {
        assert_eq!(shorten("가나다", 3), "가나다");
        assert_eq!(shorten("가나다라", 3), "가나다...");
    }
}
