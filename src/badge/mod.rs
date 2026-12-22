mod font;
mod icon;
mod style;

use std::time::Duration;

use axum::body::Bytes;
use garde::Validate;
use moka::future::Cache;
use serde::Deserialize;
use takumi::prelude::{Fonts, ImageData, ImageSourceInput, Node};

use crate::{error::Result, outbound::Outbound, painter};

pub use font::{AVAILABLE_FONTS, AvailableFonts};

const MAX_PIXELS: u32 = 2_000_000;
const MAX_BADGES: u64 = 200;
const MAX_ICONS: u64 = 300;
const MAX_FONTS: u64 = 50;
const LIFETIME: Duration = Duration::from_hours(24);
/// How long an icon that could not be loaded is not asked for again.
const FAILURE_LIFETIME: Duration = Duration::from_mins(5);

/// What a badge looks like. Badges with the same description are drawn once.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct BadgeDescription {
    #[garde(range(min = 1, max = 4096), custom(fits(self.height)))]
    width: u32,
    #[garde(range(min = 1, max = 4096))]
    height: u32,
    #[garde(length(chars, max = 1000))]
    text: String,
    font: String,
    /// Chosen by the height of the badge when missing or zero.
    #[garde(inner(custom(is_font_size)))]
    font_size: Option<u32>,
    #[garde(custom(is_font_weight))]
    font_weight: u16,
    #[garde(custom(style::is_color))]
    color: String,
    #[garde(custom(style::is_color))]
    background_color: String,
    icon: String,
    icon_url: String,
    /// Chosen by the size of the text when zero.
    #[garde(range(max = 500))]
    icon_size: u32,
    tailwind: String,
    /// Declarations as a JSON object.
    css: String,
}

impl Default for BadgeDescription {
    fn default() -> Self {
        Self {
            width: 800,
            height: 250,
            text: "Badge".to_owned(),
            font: painter::LATIN.to_owned(),
            font_size: None,
            font_weight: 400,
            color: "#000000".to_owned(),
            background_color: "#ffffff".to_owned(),
            icon: String::new(),
            icon_url: String::new(),
            icon_size: 0,
            tailwind: String::new(),
            css: "{}".to_owned(),
        }
    }
}

fn fits(height: u32) -> impl FnOnce(&u32, &()) -> garde::Result {
    move |width, ()| {
        if width.saturating_mul(height) > MAX_PIXELS {
            return Err(garde::Error::new(format!("width * height must not exceed {MAX_PIXELS}")));
        }
        Ok(())
    }
}

fn is_font_size(size: &u32, _: &()) -> garde::Result {
    if *size != 0 && !(8..=500).contains(size) {
        return Err(garde::Error::new("the size must be 0 or between 8 and 500"));
    }
    Ok(())
}

fn is_font_weight(weight: &u16, _: &()) -> garde::Result {
    if !(100..=900).contains(weight) || !weight.is_multiple_of(100) {
        return Err(garde::Error::new("the weight must be a multiple of 100 up to 900"));
    }
    Ok(())
}

pub struct Badge {
    pub picture: Bytes,
    /// Whether it had been drawn before.
    pub is_cached: bool,
}

/// Draws badges with text and icons.
#[derive(Clone)]
pub struct Badges {
    outbound: Outbound,
    badges: Cache<BadgeDescription, Bytes>,
    icons: Cache<String, Bytes>,
    failed_icons: Cache<String, ()>,
    fonts: Cache<(String, u16), Fonts>,
}

impl Badges {
    pub fn new(outbound: Outbound) -> Self {
        Self {
            outbound,
            badges: Cache::builder().max_capacity(MAX_BADGES).time_to_live(LIFETIME).build(),
            icons: Cache::builder().max_capacity(MAX_ICONS).time_to_live(LIFETIME).build(),
            failed_icons: Cache::builder().max_capacity(MAX_ICONS).time_to_live(FAILURE_LIFETIME).build(),
            fonts: Cache::builder().max_capacity(MAX_FONTS).time_to_live(LIFETIME).build(),
        }
    }

    pub async fn badge(&self, description: BadgeDescription) -> Result<Badge> {
        if let Some(picture) = self.badges.get(&description).await {
            return Ok(Badge { picture, is_cached: true });
        }
        let picture = self.draw(&description).await?;
        self.badges.insert(description, picture.clone()).await;
        Ok(Badge { picture, is_cached: false })
    }

    async fn draw(&self, badge: &BadgeDescription) -> Result<Bytes> {
        let ((fonts, family), icon) = tokio::join!(self.font(&badge.font, badge.font_weight), self.icon(badge));
        let font_size = badge.font_size.filter(|size| *size > 0).unwrap_or(badge.height.div_ceil(2));
        let icon_size = if badge.icon_size > 0 {
            badge.icon_size
        } else {
            (font_size * 6 + 2) / 5
        };
        let mut children = Vec::new();
        if let Some(icon) = icon {
            #[expect(clippy::cast_precision_loss, reason = "sizes are small")]
            let size = Some(icon_size as f32);
            let icon = ImageData {
                src: ImageSourceInput::Buffer(icon.to_vec()),
                width: size,
                height: size,
            };
            children.push(Node::image(icon).with_style(painter::style("object-fit: contain")));
        }
        if !badge.text.is_empty() {
            let declarations = format!(
                "color: {}; font-size: {font_size}px; font-weight: {}; font-family: '{family}'; line-height: 1.2; \
                 text-overflow: ellipsis; overflow: hidden; white-space: nowrap",
                badge.color, badge.font_weight
            );
            children.push(Node::text(&badge.text).with_style(painter::style(&declarations)));
        }
        let gap = (badge.height * 8 + 50) / 100;
        let layout = format!(
            "width: 100%; height: 100%; box-sizing: border-box; border: 0 solid; display: flex; align-items: center; \
             justify-content: center; gap: {gap}px; background-color: {}",
            badge.background_color
        );
        let mut container = Node::container(children)
            .with_preset(painter::style(&layout))
            .with_style(style::from_json(&badge.css));
        if let Ok(classes) = badge.tailwind.parse() {
            container = container.with_tw(classes);
        }
        painter::draw(container, badge.width, badge.height, fonts).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_valid(change: impl FnOnce(&mut BadgeDescription)) -> bool {
        let mut badge = BadgeDescription::default();
        change(&mut badge);
        badge.validate().is_ok()
    }

    #[test]
    fn limits_descriptions() {
        assert!(is_valid(|_| {}));
        assert!(is_valid(|badge| badge.font_size = Some(0)));
        assert!(!is_valid(|badge| badge.font_size = Some(7)));
        assert!(!is_valid(|badge| badge.font_weight = 450));
        assert!(!is_valid(|badge| badge.width = 0));
        assert!(!is_valid(|badge| (badge.width, badge.height) = (4000, 501)));
        assert!(!is_valid(|badge| badge.color = "red; background: blue".to_owned()));
    }

    #[tokio::test]
    async fn draws_a_badge_once() {
        let badges = Badges::new(Outbound::new(None));
        let description = BadgeDescription {
            icon: "docker".to_owned(),
            tailwind: "rounded-full bg-yellow-200 unknown-class".to_owned(),
            css: r#"{"padding":"10px","opacity":0.5,"position":"fixed","color":"nonsense"}"#.to_owned(),
            ..BadgeDescription::default()
        };
        let first = badges.badge(description.clone()).await.unwrap();
        let second = badges.badge(description).await.unwrap();
        assert!(!first.is_cached && second.is_cached);
        assert_eq!(first.picture, second.picture);
        let picture = image::load_from_memory(&first.picture).unwrap();
        assert_eq!((picture.width(), picture.height()), (800, 250));
    }
}
