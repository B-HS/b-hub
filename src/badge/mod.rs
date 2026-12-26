mod effort;
mod font;
mod font_files;
mod icon;
mod kept;
mod query;
mod style;
mod svg;
mod tailwind;

use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::body::Bytes;
use garde::Validate;
use moka::future::Cache;
use takumi::prelude::{Error, Fonts, Node};
use tokio::sync::Semaphore;

use self::{effort::Effort, font::BadgeFont, font_files::FontFiles, kept::Kept};
use crate::{
    background::Background,
    error::{AppError, Result},
    fingerprint::fingerprint,
    outbound::Outbound,
    painter::{self, Turn},
};

pub use font::AvailableFonts;
pub use query::Defaults;

const MAX_PIXELS: u32 = 2_000_000;
const MAX_SCALE: u8 = 3;
const LINE_HEIGHT: f32 = 1.2;
/// How much memory may be used for what is kept.
const MAX_BADGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ICON_BYTES: u64 = 16 * 1024 * 1024;
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum Format {
    #[default]
    Png,
    Svg,
}

/// What a badge looks like. Badges with the same description are drawn once.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Validate)]
#[garde(allow_unvalidated)]
pub struct BadgeDescription {
    #[garde(range(min = 1, max = 4096), custom(fits(self)))]
    width: u32,
    #[garde(range(min = 1, max = 4096))]
    height: u32,
    #[garde(length(chars, max = 1000))]
    text: String,
    font: String,
    /// Chosen by the height of the badge when missing.
    #[garde(inner(range(min = 8, max = 500)))]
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
    #[garde(custom(icon_fits(self)))]
    icon_size: u32,
    tailwind: String,
    /// Declarations as a JSON object.
    css: String,
    format: Format,
    /// Pixels along each side of a pixel of the layout, for sharper PNG files.
    #[garde(range(min = 1, max = MAX_SCALE))]
    scale: u8,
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
            format: Format::Png,
            scale: 1,
        }
    }
}

impl BadgeDescription {
    /// An SVG is sharp at every size, so its scale changes nothing.
    fn pixel_scale(&self) -> u8 {
        match self.format {
            Format::Png => self.scale,
            Format::Svg => 1,
        }
    }

    fn text_size(&self) -> u32 {
        self.font_size.unwrap_or(self.height.div_ceil(2))
    }

    fn has_icon(&self) -> bool {
        !(self.icon.is_empty() && self.icon_url.is_empty())
    }

    /// How much memory the texts take.
    fn size(&self) -> usize {
        let texts = [&self.text, &self.font, &self.icon, &self.icon_url, &self.tailwind, &self.css];
        texts.into_iter().map(String::len).sum()
    }

    fn picture_size(&self) -> u32 {
        if self.icon_size > 0 {
            self.icon_size
        } else {
            self.text_size().saturating_mul(6).saturating_add(2) / 5
        }
    }

    /// Describes the badge to the painter, with its text moved down by `top` pixels.
    fn node(&self, icon: Option<&Bytes>, font: &BadgeFont, top: f32) -> Node {
        let mut children = Vec::new();
        if let Some(icon) = icon {
            children.push(icon::node(icon, self.picture_size()));
        }
        if !self.text.is_empty() {
            let (family, size) = (font.family, self.text_size());
            // Only the sides cut the text off, and only beyond the letters. Some fonts reach out of a line of this
            // height, and letters such as `j` and `f` reach out of the space that they take. The text is shown with
            // the symbols that were asked for, although some fonts have arrows for `->` and the like.
            let declarations = format!(
                "color: {}; font-size: {size}px; font-weight: {}; font-family: '{family}', '{}'; line-height: {LINE_HEIGHT}; \
                 position: relative; top: {top}px; text-overflow: ellipsis; overflow-x: clip; overflow-y: visible; \
                 padding: 0 {size}px; margin: 0 -{size}px; min-width: 0; min-height: 0; white-space: nowrap; \
                 font-variant-ligatures: no-contextual; paint-order: stroke",
                self.color,
                self.font_weight,
                painter::FALLBACK
            );
            children.push(Node::text(&self.text).with_style(painter::style(&declarations)));
        }
        let gap = (self.height * 8 + 50) / 100;
        let layout = format!(
            "width: 100%; height: 100%; box-sizing: border-box; border: 0 solid transparent; display: flex; align-items: center; \
             justify-content: center; gap: {gap}px; background-color: {}; {}",
            self.background_color,
            tailwind::theme(&self.tailwind)
        );
        let mut container = Node::container(children)
            .with_preset(painter::style(&layout))
            .with_style(style::from_json(&self.css));
        if let Ok(classes) = tailwind::classes(&self.tailwind).parse() {
            container = container.with_tw(classes);
        }
        // The outermost node stays where it is, whatever its position and margins say.
        Node::container([container]).with_preset(painter::style(
            "height: 100%; display: grid; grid-template: 100% / 100%; align-items: start",
        ))
    }
}

/// Everything that a badge is drawn from.
#[derive(Clone)]
struct Drawing {
    badge: BadgeDescription,
    icon: Option<Bytes>,
    font: BadgeFont,
}

impl Drawing {
    /// Returns how much work the badge is. At a larger scale, the same badge may be too much.
    fn effort(&self) -> Result<Effort, Error> {
        let Self { badge, icon, font } = self;
        let node = badge.node(icon.as_ref(), font, 0.0);
        let effort = Effort::of(node, badge.width, badge.height, badge.scale, &font.fonts)?;
        match icon {
            Some(icon) if badge.format == Format::Svg => Ok(effort.after(icon::effort_for_svg(icon, badge.picture_size(), &font.fonts)?)),
            _ => Ok(effort),
        }
    }

    fn file(self) -> Result<Bytes, Error> {
        let Self { badge, icon, font } = self;
        let BadgeDescription { width, height, scale, .. } = badge;
        let top = painter::distance_to_middle(&font.fonts, font.family, badge.text_size(), LINE_HEIGHT, scale);
        match badge.format {
            Format::Png => painter::png(badge.node(icon.as_ref(), &font, top), width, height, scale, &font.fonts),
            Format::Svg => {
                let icon = icon
                    .map(|icon| icon::for_svg(icon, badge.picture_size(), &font.fonts))
                    .transpose()?;
                let node = |top| badge.node(icon.as_ref(), &font, top);
                let top = top + painter::distance_to_pixel(node(top), width, height, &font.fonts);
                let svg = painter::svg(node(top), width, height, &font.fonts)?;
                Ok(svg.into_boxed_str().into_boxed_bytes().into())
            }
        }
    }
}

/// Whether a picture is small enough to draw with `scale` pixels along each side of its own.
fn is_drawable(width: u32, height: u32, scale: u8) -> bool {
    let scale = u32::from(scale);
    width.saturating_mul(height).saturating_mul(scale * scale) <= MAX_PIXELS
}

fn fits(badge: &BadgeDescription) -> impl FnOnce(&u32, &()) -> garde::Result {
    let is_drawable = is_drawable(badge.width, badge.height, badge.pixel_scale());
    move |_, ()| {
        if !is_drawable {
            return Err(garde::Error::new(format!(
                "width * height * scale * scale must not exceed {MAX_PIXELS}"
            )));
        }
        Ok(())
    }
}

fn icon_fits(badge: &BadgeDescription) -> impl FnOnce(&u32, &()) -> garde::Result {
    let has_icon = badge.has_icon();
    let is_drawable = is_drawable(badge.picture_size(), badge.picture_size(), badge.pixel_scale());
    move |_, ()| {
        if has_icon && !is_drawable {
            return Err(garde::Error::new(format!("the icon must not have more than {MAX_PIXELS} pixels")));
        }
        Ok(())
    }
}

fn is_font_weight(weight: &u16, _: &()) -> garde::Result {
    if !(100..=900).contains(weight) || !weight.is_multiple_of(100) {
        return Err(garde::Error::new("the weight must be a multiple of 100 up to 900"));
    }
    Ok(())
}

pub struct Badge {
    pub picture: Bytes,
    pub format: Format,
    /// Identifies the picture by its content.
    pub fingerprint: Arc<str>,
    /// Whether another request had it drawn.
    pub is_cached: bool,
    /// Whether it shows the font and the icon that were asked for. Otherwise it is worth asking again soon.
    pub is_complete: bool,
}

impl Badge {
    /// How long a badge that is not complete may be used.
    pub const INCOMPLETE_LIFETIME: Duration = kept::FAILURE_LIFETIME;
}

#[derive(Clone)]
struct Picture {
    file: Bytes,
    fingerprint: Arc<str>,
}

/// Draws badges with text and icons. Whatever several requests need at once is drawn or downloaded once.
#[derive(Clone)]
pub struct Badges {
    background: Background,
    outbound: Outbound,
    font_files: FontFiles,
    badges: Cache<BadgeDescription, Kept<Picture>>,
    icons: Cache<String, Kept<Option<Bytes>>>,
    fonts: Cache<(String, u16), Kept<Option<Fonts>>>,
    icon_turns: Arc<Semaphore>,
    font_turns: Arc<Semaphore>,
}

impl Badges {
    /// Downloaded fonts are only kept in memory without a directory.
    pub fn new(background: Background, outbound: Outbound, font_directory: Option<PathBuf>) -> Self {
        Self {
            background,
            outbound,
            font_files: FontFiles::new(font_directory),
            badges: kept::cache(MAX_BADGE_BYTES),
            icons: kept::cache(MAX_ICON_BYTES),
            fonts: kept::cache(MAX_FONT_BYTES),
            icon_turns: Arc::new(Semaphore::new(icon::LOADED_AT_ONCE)),
            font_turns: Arc::new(Semaphore::new(font::LOADED_AT_ONCE)),
        }
    }

    /// Draws a badge, or finds it. Whoever asks may have less patience than other servers need for a font or an icon.
    /// The badge is finished anyway, so that it is there when they ask again.
    pub async fn badge(&self, description: BadgeDescription) -> Result<Badge> {
        let badges = self.clone();
        self.background
            .complete("badge", async move { badges.find_or_draw(description).await })
            .await
    }

    async fn find_or_draw(&self, description: BadgeDescription) -> Result<Badge> {
        let description = BadgeDescription {
            font: font::known_name(&description.font).to_owned(),
            scale: description.pixel_scale(),
            ..description
        };
        let drawn = self.badges.entry_by_ref(&description).or_try_insert_with(self.draw(&description));
        let entry = drawn.await.map_err(|error| match &*error {
            AppError::ValidationError(reason) => AppError::ValidationError(reason.clone()),
            // The painter has already reported why.
            _ => AppError::ImageGenerateFailed,
        })?;
        let is_cached = !entry.is_fresh();
        if !is_cached {
            self.badges.run_pending_tasks().await;
        }
        let Kept { content, is_complete, .. } = entry.into_value();
        Ok(Badge {
            picture: content.file,
            format: description.format,
            fingerprint: content.fingerprint,
            is_cached,
            is_complete,
        })
    }

    async fn draw(&self, badge: &BadgeDescription) -> Result<Kept<Picture>> {
        let (font, icon) = tokio::join!(self.font(&badge.font, badge.font_weight), self.icon(badge));
        let mut is_complete = font.is_complete && icon.is_some() == badge.has_icon();
        let mut drawing = Drawing {
            badge: badge.clone(),
            icon,
            font,
        };
        let mut effort = effort(&drawing).await?;
        if !effort.is_bearable() && !badge.icon_url.is_empty() && drawing.icon.take().is_some() {
            // Other servers decide what an icon contains, so it is left out like one that cannot be loaded.
            is_complete = false;
            effort = self::effort(&drawing).await?;
        }
        if !effort.is_bearable() {
            return Err(AppError::invalid("the styles take too long to draw"));
        }
        let file = painter::in_turn(effort.turn(), || drawing.file())
            .await?
            .map_err(painter::failure)?;
        Ok(Kept {
            size: badge.size() + file.len(),
            content: Picture {
                fingerprint: fingerprint(&file).into(),
                file,
            },
            is_complete,
        })
    }
}

async fn effort(drawing: &Drawing) -> Result<Effort> {
    let drawing = drawing.clone();
    painter::in_turn(Turn::Shared, move || drawing.effort())
        .await?
        .map_err(painter::failure)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::{
        Router,
        http::{StatusCode, Uri, header::LOCATION},
        response::{IntoResponse, Response},
    };
    use base64::prelude::*;
    use futures_util::future::{join_all, pending};
    use image::RgbaImage;
    use tokio::{net::TcpListener, time::Instant};

    use super::{font_files::tests::TestDirectory, *};

    const FORMATS: [(Format, u8); 4] = [(Format::Png, 1), (Format::Png, 2), (Format::Png, 3), (Format::Svg, 1)];

    fn changed(change: impl FnOnce(&mut BadgeDescription)) -> BadgeDescription {
        let mut badge = BadgeDescription::default();
        change(&mut badge);
        badge
    }

    fn is_valid(change: impl FnOnce(&mut BadgeDescription)) -> bool {
        changed(change).validate().is_ok()
    }

    async fn draw(change: impl FnOnce(&mut BadgeDescription)) -> Bytes {
        offline().badge(changed(change)).await.unwrap().picture
    }

    /// For badges that need nothing from other servers.
    fn offline() -> Badges {
        Badges::new(Background::default(), Outbound::new(None), None)
    }

    fn open(png: &[u8]) -> RgbaImage {
        image::load_from_memory(png).unwrap().to_rgba8()
    }

    /// The first and last column and row that are not background.
    fn bounds(picture: &RgbaImage) -> [u32; 4] {
        let ground = picture.get_pixel(0, 0);
        let is_drawn = |pixel: &image::Rgba<u8>| pixel.0.iter().zip(ground.0).any(|(a, b)| a.abs_diff(b) > 64);
        let drawn = picture.enumerate_pixels().filter(|(.., pixel)| is_drawn(pixel));
        drawn.fold([u32::MAX, u32::MAX, 0, 0], |[left, top, right, bottom], (x, y, _)| {
            [left.min(x), top.min(y), right.max(x), bottom.max(y)]
        })
    }

    /// How dark a picture is.
    fn ink(picture: &RgbaImage) -> u64 {
        picture.pixels().map(|pixel| u64::from(255 - pixel.0[0])).sum()
    }

    #[test]
    fn limits_descriptions() {
        assert!(is_valid(|_| {}));
        assert!(is_valid(|badge| badge.font_size = Some(8)));
        assert!(!is_valid(|badge| badge.font_size = Some(7)));
        assert!(!is_valid(|badge| badge.font_size = Some(u32::MAX)));
        assert!(!is_valid(|badge| badge.height = u32::MAX));
        assert!(!is_valid(|badge| badge.font_weight = 450));
        assert!(!is_valid(|badge| badge.width = 0));
        assert!(!is_valid(|badge| (badge.width, badge.height) = (4000, 501)));
        assert!(!is_valid(|badge| badge.color = "red; background: blue".to_owned()));
    }

    #[test]
    fn limits_pixels_after_scaling() {
        assert!(is_valid(|badge| badge.scale = 3));
        assert!(!is_valid(|badge| badge.scale = 0));
        assert!(!is_valid(|badge| badge.scale = 4));
        let large = |badge: &mut BadgeDescription| (badge.width, badge.height, badge.scale) = (2000, 1000, 2);
        assert!(!is_valid(large));
        assert!(is_valid(|badge| {
            large(badge);
            badge.format = Format::Svg;
        }));
        let icon = |size, scale| {
            move |badge: &mut BadgeDescription| (badge.icon, badge.icon_size, badge.scale) = ("docker".to_owned(), size, scale)
        };
        assert!(is_valid(icon(700, 2)));
        assert!(!is_valid(icon(700, 3)));
        assert!(!is_valid(icon(u32::MAX, 1)));
    }

    #[tokio::test]
    async fn draws_a_badge_once() {
        let badges = offline();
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

    #[tokio::test]
    async fn draws_an_svg_once_for_every_scale() {
        let badges = offline();
        let svg = |scale| {
            changed(|badge| {
                badge.format = Format::Svg;
                badge.scale = scale;
            })
        };
        assert!(!badges.badge(svg(1)).await.unwrap().is_cached);
        assert!(badges.badge(svg(3)).await.unwrap().is_cached);
    }

    /// Stands in for every other server and remembers what it was asked for.
    #[derive(Clone, Default)]
    struct StandIn(Arc<Mutex<Vec<String>>>);

    impl StandIn {
        async fn answer(&self, address: &Uri) -> Response {
            const FONT: &[u8] = include_bytes!("../../assets/fonts/inter-latin-100-normal.woff2");
            const ICON: &str = r#"<svg viewBox="0 0 9 9"><rect width="9" height="9"/></svg>"#;
            let address = address.to_string();
            let address = address.trim_start_matches('/');
            self.0.lock().unwrap().push(address.to_owned());
            if address.contains("silent") {
                pending::<()>().await;
            }
            let target = match address {
                "icon.test/moved/1" => Some("https://icon.test/icon.svg"),
                "icon.test/moved/2" => Some("/moved/1"),
                "icon.test/moved/3" => Some("/moved/2"),
                "icon.test/moved/4" => Some("/moved/3"),
                "icon.test/inside" => Some("https://192.168.0.1/icon.svg"),
                _ => None,
            };
            if let Some(target) = target {
                return (StatusCode::FOUND, [(LOCATION, target)]).into_response();
            }
            let content = match address {
                "fonts.googleapis.com/css2?family=Thin%20Font:wght@400&display=swap" => {
                    Bytes::from("@font-face { src: url(https://fonts.gstatic.com/thin.woff2) format('woff2'); }")
                }
                "fonts.googleapis.com/css?family=Thin%20Font:100,200,300,400,500,600,700,800,900&display=swap" => {
                    Bytes::from("@font-face { font-weight: 400; } @font-face { font-weight: 900; }")
                }
                "fonts.gstatic.com/thin.woff2" => Bytes::from(FONT),
                "icon.test/icon.svg" | "192.168.0.1/icon.svg" => Bytes::from(ICON),
                "icon.test/slow.svg" => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Bytes::from(ICON)
                }
                "icon.test/large.svg" => Bytes::from(format!("{ICON}{}", " ".repeat(2 * 1024 * 1024))),
                "icon.test/costly.svg" => svg::tests::copied_square(4).into(),
                "icon.test/small.png" => icon::tests::encoded(image::ImageFormat::Png, 32, 32),
                "icon.test/page" => Bytes::from("<html></html>"),
                "icon.test/broken.png" => icon::tests::encoded(image::ImageFormat::Png, 90, 90).slice(..100),
                _ => Bytes::new(),
            };
            let status = if content.is_empty() {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::OK
            };
            (status, content).into_response()
        }

        /// Returns how often it was asked since the last call.
        fn requests(&self) -> usize {
            self.0.lock().unwrap().drain(..).count()
        }

        async fn badges(&self, font_directory: Option<PathBuf>) -> Badges {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
            let stand_in = self.clone();
            let server = Router::new().fallback(async move |address: Uri| stand_in.answer(&address).await);
            tokio::spawn(async move { axum::serve(listener, server).await });
            Badges::new(Background::default(), Outbound::new(Some(address)), font_directory)
        }
    }

    fn written_in(font: &str, text: &str) -> BadgeDescription {
        changed(|badge| (badge.font, badge.text) = (font.to_owned(), text.to_owned()))
    }

    fn with_icon(address: &str) -> BadgeDescription {
        changed(|badge| badge.icon_url = address.to_owned())
    }

    #[tokio::test]
    async fn draws_once_for_everyone_who_waits() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let description = written_in("Thin Font", "Badge");
        let drawn = join_all((0..8).map(|_| badges.badge(description.clone()))).await;
        let fresh = drawn.iter().filter(|badge| !badge.as_ref().unwrap().is_cached);
        assert_eq!(fresh.count(), 1);
        assert_eq!(stand_in.requests(), 2);
    }

    #[tokio::test]
    async fn loads_a_font_once_for_different_badges() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let descriptions = ["a", "b", "c", "d"].map(|text| written_in("Thin Font", text));
        for badge in join_all(descriptions.map(|description| badges.badge(description))).await {
            assert!(badge.unwrap().is_complete);
        }
        assert_eq!(stand_in.requests(), 2);
    }

    #[tokio::test]
    async fn never_asks_for_fonts_that_are_here() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let usual = badges.badge(written_in("Inter", "Badge")).await.unwrap();
        for name in ["", "sans-serif", "monospace", "inter", "Inter, sans-serif", "나눔고딕"] {
            let badge = badges.badge(written_in(name, "Badge")).await.unwrap();
            assert!(badge.is_cached && badge.is_complete, "{name}");
            assert_eq!(badge.fingerprint, usual.fingerprint);
        }
        let monospaced = badges.badge(written_in("jetbrains mono", "Badge")).await.unwrap();
        assert!(monospaced.is_complete);
        assert_ne!(monospaced.fingerprint, usual.fingerprint);
        assert_eq!(stand_in.requests(), 0);
    }

    #[tokio::test]
    async fn uses_the_closest_weight_of_a_font() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        for (weight, requests) in [(500, 4), (600, 4), (500, 0)] {
            let badge = badges.badge(changed(|badge| (badge.font, badge.font_weight) = ("Thin Font".to_owned(), weight)));
            assert!(badge.await.unwrap().is_complete);
            assert_eq!(stand_in.requests(), requests, "{weight}");
        }
    }

    #[tokio::test]
    async fn remembers_what_could_not_be_loaded() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        for (text, requests) in [("a", 2), ("b", 0)] {
            let badge = badges.badge(written_in("Unknown Font", text)).await.unwrap();
            assert!(!badge.is_complete);
            assert_eq!(stand_in.requests(), requests);
        }
        for address in ["https://icon.test/missing", "https://icon.test/page"] {
            for requests in [1, 0] {
                let badge = badges
                    .badge(BadgeDescription {
                        text: requests.to_string(),
                        ..with_icon(address)
                    })
                    .await;
                assert!(!badge.unwrap().is_complete, "{address}");
                assert_eq!(stand_in.requests(), requests, "{address}");
            }
        }
    }

    #[tokio::test]
    async fn tells_when_an_icon_is_missing() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let local = |name: &str| changed(|badge| badge.icon = name.to_owned());
        for (description, is_complete, requests) in [
            (local(""), true, 0),
            (local("docker"), true, 0),
            (local("unknown"), false, 0),
            (with_icon("http://icon.test/icon.svg"), true, 1),
            (with_icon("https://192.168.0.1/icon.svg"), false, 0),
            (with_icon("https://icon.test/inside"), false, 1),
            (with_icon("https://icon.test/moved/3"), true, 4),
            (with_icon("https://icon.test/moved/4"), false, 4),
            (with_icon("https://icon.test/broken.png"), false, 1),
            (with_icon("https://icon.test/large.svg"), false, 1),
        ] {
            let badge = badges.badge(description.clone()).await.unwrap();
            assert_eq!(badge.is_complete, is_complete, "{description:?}");
            assert_eq!(stand_in.requests(), requests, "{description:?}");
        }
    }

    /// Nothing is drawn here, because a clock that stands still skips the time that a picture waits for its turn.
    #[tokio::test(start_paused = true)]
    async fn waits_for_other_servers_only_so_long() {
        let badges = StandIn::default().badges(None).await;
        let started = Instant::now();
        let (icon, font) = tokio::join!(badges.load_icon("https://icon.test/silent"), badges.load_font("silent", 400));
        assert!(!icon.is_complete && !font.is_complete);
        assert_eq!(started.elapsed().as_secs(), 8);
    }

    #[tokio::test]
    async fn finishes_badges_that_nobody_waits_for() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let description = with_icon("https://icon.test/slow.svg");
        let left = tokio::time::timeout(Duration::from_millis(50), badges.badge(description.clone())).await;
        assert!(left.is_err());
        badges.background.finish(Duration::from_secs(60)).await;
        let badge = badges.badge(description).await.unwrap();
        assert!(badge.is_cached && badge.is_complete);
        assert_eq!(stand_in.requests(), 1);
    }

    #[tokio::test]
    async fn leaves_out_icons_that_take_too_long() {
        let badges = StandIn::default().badges(None).await;
        let large = |address: &str| BadgeDescription {
            width: 1400,
            height: 1400,
            icon_size: 1400,
            ..with_icon(address)
        };
        let without = badges.badge(large("https://icon.test/missing")).await.unwrap();
        let badge = badges.badge(large("https://icon.test/costly.svg")).await.unwrap();
        assert!(!badge.is_complete);
        assert_eq!(badge.fingerprint, without.fingerprint);
    }

    #[tokio::test]
    async fn refuses_styles_that_take_too_long() {
        let badges = offline();
        let blurs = |radius: u32, count| format!(r#"{{"filter":"{}"}}"#, format!("blur({radius}px)").repeat(count));
        for (css, tailwind, is_drawn) in [
            (blurs(64, 1), "", true),
            (blurs(20, 3), "", true),
            (blurs(500, 1), "", false),
            (blurs(500, 8), "", false),
            (String::new(), "blur-3xl backdrop-blur-3xl shadow-2xl", true),
            (String::new(), "blur-[500px]", false),
            (String::new(), "backdrop-blur-[500px]", false),
            (String::new(), "blur-3xl scale-[50]", false),
        ] {
            for (format, scale) in FORMATS {
                let badge = badges.badge(changed(|badge| {
                    (badge.width, badge.height, badge.format, badge.scale) = (250, 50, format, scale);
                    (badge.css, badge.tailwind) = (css.clone(), tailwind.to_owned());
                }));
                match badge.await {
                    Ok(badge) => assert!(is_drawn && badge.is_complete, "{css} {tailwind} {format:?} {scale}"),
                    Err(error) => assert!(!is_drawn && error.code() == "VALIDATION_ERROR", "{css} {tailwind}: {error}"),
                }
            }
        }
    }

    /// Whether a badge is not too much work with this icon.
    fn is_bearable(icon: Option<Bytes>, change: impl FnOnce(&mut BadgeDescription)) -> bool {
        let (fonts, family) = painter::local_font(painter::LATIN, 400).unwrap();
        let drawing = Drawing {
            badge: changed(change),
            icon,
            font: BadgeFont {
                fonts,
                family,
                is_complete: true,
            },
        };
        drawing.effort().unwrap().is_bearable()
    }

    #[test]
    fn refuses_only_the_scales_that_take_too_long() {
        for (width, height, filter, scales) in [
            (800, 250, "blur(64px)", 2),
            (800, 250, "drop-shadow(0 0 60px red)", 2),
            (470, 470, "blur(64px)", 2),
            (600, 300, "drop-shadow(0 0 60px red)", 2),
            (1200, 630, "blur(64px)", 1),
        ] {
            for (format, scale) in FORMATS {
                let is_bearable = is_bearable(None, |badge| {
                    (badge.width, badge.height, badge.format, badge.scale) = (width, height, format, scale);
                    badge.css = format!(r#"{{"filter":"{filter}"}}"#);
                });
                assert_eq!(is_bearable, scale <= scales, "{width} {height} {filter} {format:?} {scale}");
            }
        }
    }

    #[test]
    fn counts_the_larger_icon_in_an_svg() {
        let masks = r#"<g mask="url(#m)"><path d="M0 0h9v9"/></g>"#.repeat(50);
        let icon = Bytes::from(svg::tests::svg(&format!(r#"<mask id="m"><path d="M0 0h9v9"/></mask>{masks}"#)));
        for (format, expected) in [(Format::Png, true), (Format::Svg, false)] {
            let is_bearable = is_bearable(Some(icon.clone()), |badge| {
                (badge.width, badge.height, badge.icon_size, badge.format) = (450, 450, 450, format);
            });
            assert_eq!(is_bearable, expected, "{format:?}");
        }
    }

    #[tokio::test]
    async fn loads_only_a_few_files_at_once() {
        let stand_in = StandIn::default();
        let badges = stand_in.badges(None).await;
        let fonts = (0..20).map(|index| written_in(&format!("silent {index}"), "Badge"));
        let icons = (0..20).map(|index| with_icon(&format!("https://icon.test/silent/{index}")));
        for (descriptions, expected) in [
            (fonts.collect::<Vec<_>>(), font::LOADED_AT_ONCE),
            (icons.collect(), icon::LOADED_AT_ONCE),
        ] {
            let drawn = join_all(descriptions.into_iter().map(|description| badges.badge(description)));
            assert!(tokio::time::timeout(Duration::from_secs(1), drawn).await.is_err());
            assert_eq!(stand_in.requests(), expected);
        }
    }

    #[tokio::test]
    async fn finds_fonts_again_after_a_restart() {
        let directory = TestDirectory::new();
        let stand_in = StandIn::default();
        for requests in [2, 0] {
            let badges = stand_in.badges(Some(directory.0.clone())).await;
            assert!(badges.badge(written_in("Thin Font", "Badge")).await.unwrap().is_complete);
            assert_eq!(stand_in.requests(), requests);
        }
        let files: Vec<_> = std::fs::read_dir(&directory.0).unwrap().map(|file| file.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        std::fs::write(&files[0], "damaged").unwrap();
        let badges = stand_in.badges(Some(directory.0.clone())).await;
        assert!(badges.badge(written_in("Thin Font", "Badge")).await.unwrap().is_complete);
        assert_eq!(stand_in.requests(), 2);
    }

    #[tokio::test]
    async fn reads_classes_like_tailwind_3() {
        let draw = |classes: &str| {
            let classes = format!("w-1/2 h-1/2 {classes}");
            draw(|badge| (badge.background_color, badge.tailwind) = ("#fde68a".to_owned(), classes))
        };
        let plain = draw("").await;
        for classes in ["border-4", "border-2 border-dashed", "text-red-500", "unknown", "bg-[url(data:,)]"] {
            assert_eq!(draw(classes).await, plain, "{classes}");
        }
        for (classes, expected) in [
            ("bg-red-500", "bg-[#ef4444]"),
            ("border-4 border-sky-950", "border-4 border-[#082f49]"),
            ("rounded-sm", "rounded-[2px]"),
            ("shadow-sm", "shadow-[0_1px_2px_0_rgb(0_0_0/0.05)]"),
            ("shadow-inner", "shadow-[inset_0_2px_4px_0_rgb(0_0_0/0.05)]"),
            ("ring", "ring-[3px] ring-[#3b82f680]"),
            ("blur-sm", "blur-[4px]"),
            ("blur", "blur-[8px]"),
            ("drop-shadow-sm", "drop-shadow-[0_1px_1px_rgb(0_0_0/0.05)]"),
        ] {
            let picture = draw(classes).await;
            assert_eq!(picture, draw(expected).await, "{classes}");
            assert_ne!(picture, plain, "{classes}");
        }
    }

    #[tokio::test]
    async fn applies_styles_in_the_order_they_are_written() {
        let draw = |css: &'static str| draw(|badge| (badge.width, badge.height, badge.css) = (250, 50, css.to_owned()));
        let ground = async |css| *open(&draw(css).await).get_pixel(2, 25);
        let [red, blue, clear] = [[255, 0, 0, 255], [0, 0, 255, 255], [0; 4]].map(image::Rgba);
        assert_eq!(ground(r#"{"background-color":"blue","background":"red"}"#).await, red);
        assert_eq!(ground(r#"{"background":"red","backgroundColor":"blue"}"#).await, blue);
        assert_eq!(ground(r#"{"backgroundImage":"linear-gradient(red, red)"}"#).await, red);
        assert_eq!(ground(r#"{"position":"relative","left":20}"#).await, clear);
        assert_eq!(ground(r#"{"margin":"0 auto","width":100}"#).await, clear);
        assert_eq!(ground(r#"{"border":"9px solid red","borderLeftColor":"blue"}"#).await, blue);
        let plain = draw("{}").await;
        for css in [
            r#"{"background":"url(https://example.test/a.png)"}"#,
            r#"{"filter":"nonsense"}"#,
            r#"["red"]"#,
        ] {
            assert_eq!(draw(css).await, plain, "{css}");
        }
    }

    #[tokio::test]
    async fn draws_every_weight() {
        for (font, text) in [
            ("Inter", "Badge"),
            ("Inter", "배지"),
            ("Noto Sans KR", "배지"),
            ("Pretendard", "Badge"),
            ("JetBrains Mono", "Badge"),
            ("JetBrains Mono", "Жő"),
        ] {
            let mut lighter = 0;
            let (_, weights) = painter::local_fonts().find(|(name, _)| *name == font).unwrap();
            for &weight in weights {
                let png = draw(|badge| {
                    badge.font = font.to_owned();
                    badge.text = text.to_owned();
                    badge.font_weight = weight;
                })
                .await;
                let ink = ink(&open(&png));
                assert!(ink > lighter, "{font} {text} {weight}");
                lighter = ink;
            }
        }
    }

    #[tokio::test]
    async fn puts_the_font_in_the_middle() {
        for (font, size, scale, row) in [
            ("Inter", 32, 1, 36),
            ("JetBrains Mono", 32, 1, 36),
            ("JetBrains Mono", 32, 3, 109),
            ("Noto Sans KR", 28, 1, 36),
        ] {
            let png = draw(|badge| {
                (badge.width, badge.height, badge.scale) = (60, 50, scale);
                (badge.font, badge.font_size, badge.text) = (font.to_owned(), Some(size), "H".to_owned());
            })
            .await;
            let [.., bottom] = bounds(&open(&png));
            assert_eq!(bottom, row, "{font} {size} {scale}");
        }
    }

    #[tokio::test]
    async fn keeps_what_reaches_below_the_line() {
        let png = draw(|badge| {
            badge.height = 80;
            badge.text = "gjpqy".to_owned();
            badge.font = "Noto Sans KR".to_owned();
            badge.font_size = Some(40);
        })
        .await;
        let [.., bottom] = bounds(&open(&png));
        // The line takes the 48 pixels in the middle.
        assert!((65..70).contains(&bottom), "{bottom}");
    }

    #[tokio::test]
    async fn keeps_accents_above_and_below_their_letters() {
        for (font, plain, accented) in [
            ("Noto Sans KR", "o", "ō"),
            ("Noto Sans KR", "c", "ć"),
            ("JetBrains Mono", "ê", "ế"),
            ("JetBrains Mono", "y", "ỵ"),
        ] {
            for weight in painter::WEIGHTS {
                let [[_, top, right, bottom], [_, accented_top, accented_right, accented_bottom]] =
                    join_all([plain, accented].map(|text| {
                        draw(|badge| {
                            (badge.width, badge.height, badge.font_size) = (300, 300, Some(200));
                            (badge.font, badge.font_weight, badge.text) = (font.to_owned(), weight, text.to_owned());
                        })
                    }))
                    .await
                    .iter()
                    .map(|png| bounds(&open(png)))
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                assert!(accented_bottom - accented_top > bottom - top, "{font} {accented} {weight}");
                assert!(accented_right < right + 30, "{font} {accented} {weight}");
            }
        }
    }

    /// Draws a text of black letters on white.
    async fn written(font: &str, text: &str, scale: u8) -> RgbaImage {
        let png = draw(|badge| {
            (badge.width, badge.height, badge.scale) = (250, 50, scale);
            (badge.font, badge.font_size, badge.text) = (font.to_owned(), Some(32), text.to_owned());
        });
        open(&png.await)
    }

    #[tokio::test]
    async fn keeps_what_reaches_out_on_the_sides() {
        for (font, text) in [("Noto Sans KR", "jay"), ("Noto Sans KR", "한글jf"), ("JetBrains Mono", "%%")] {
            for scale in 1..=MAX_SCALE {
                // The spaces give the letters as much room as they need.
                let whole = ink(&written(font, &format!("\u{a0}{text}\u{a0}"), scale).await);
                let shown = ink(&written(font, text, scale).await);
                assert!(shown.abs_diff(whole) * 1000 < whole, "{font} {text} {scale}: {shown} of {whole}");
            }
        }
    }

    #[tokio::test]
    async fn writes_symbols_as_they_are() {
        // Every letter is equally wide, so the left half shows only the first one.
        for (joined, apart) in [("->", "-a"), ("!=", "!a"), ("++", "+a"), ("|>", "|a")] {
            let [joined, apart] = join_all([joined, apart].map(|text| written("JetBrains Mono", text, 1)))
                .await
                .try_into()
                .unwrap();
            let is_alike = (0..50).all(|y| (0..125).all(|x| joined.get_pixel(x, y) == apart.get_pixel(x, y)));
            assert!(is_alike);
        }
    }

    #[tokio::test]
    async fn puts_the_text_of_an_svg_on_whole_pixels() {
        for (font, size, classes) in [
            ("Inter", 25, ""),
            ("Inter", 32, "flex-col"),
            ("JetBrains Mono", 32, "tracking-tighter"),
            ("Noto Sans KR", 27, "items-start p-1"),
            ("Pretendard", 19, ""),
        ] {
            let svg = draw(|badge| {
                (badge.width, badge.height, badge.format) = (250, 50, Format::Svg);
                (badge.font, badge.font_size, badge.tailwind) = (font.to_owned(), Some(size), classes.to_owned());
                badge.icon = "docker".to_owned();
            });
            let svg = String::from_utf8(svg.await.to_vec()).unwrap();
            let heights = || {
                svg.split("<use ")
                    .skip(1)
                    .filter_map(|letter| letter.split(r#" y=""#).nth(1)?.split('"').next())
            };
            assert_eq!(heights().count(), 5, "{svg}");
            assert!(heights().all(|height| height.parse::<u32>().is_ok()), "{font} {size}: {svg}");
        }
    }

    #[tokio::test]
    async fn keeps_the_size_of_small_pictures_in_an_svg() {
        let badges = StandIn::default().badges(None).await;
        for (size, expected) in [(32, 32), (20, 40), (8, 24), (64, 64)] {
            let badge = badges.badge(BadgeDescription {
                format: Format::Svg,
                icon_size: size,
                ..with_icon("https://icon.test/small.png")
            });
            let svg = String::from_utf8(badge.await.unwrap().picture.to_vec()).unwrap();
            let png = svg.split("data:image/png;base64,").nth(1).unwrap().split('"').next().unwrap();
            let picture = open(&BASE64_STANDARD.decode(png).unwrap());
            assert_eq!(picture.dimensions(), (expected, expected), "{size}");
        }
    }

    #[tokio::test]
    async fn keeps_the_icon_whole_above_the_text() {
        let png = draw(|badge| {
            (badge.width, badge.height, badge.font_size) = (250, 50, Some(24));
            badge.icon = "docker".to_owned();
            badge.tailwind = "flex-col".to_owned();
        })
        .await;
        let [_, top, ..] = bounds(&open(&png));
        assert!(top > 1, "{top}");
    }

    #[tokio::test]
    async fn cuts_long_text_off_inside_the_badge() {
        for (format, scale) in FORMATS {
            let picture = draw(|badge| {
                (badge.width, badge.height, badge.format, badge.scale) = (250, 50, format, scale);
                badge.text = "W".repeat(100);
                badge.tailwind = "px-5".to_owned();
            })
            .await;
            let [left, _, right, _] = bounds(&open(&rasterized(picture, format, 250, 50).await));
            let scale = u32::from(scale);
            assert!(left >= 20 * scale - 1 && right <= 230 * scale, "{format:?} {scale}: {left} {right}");
        }
    }

    /// Draws what is in an SVG, and leaves PNG files as they are.
    async fn rasterized(picture: Bytes, format: Format, width: u32, height: u32) -> Bytes {
        if format == Format::Png {
            return picture;
        }
        let node = Node::image(takumi::prelude::ImageData {
            src: takumi::prelude::ImageSourceInput::Buffer(picture.to_vec()),
            width: None,
            height: None,
        });
        painter::draw(node, width, height, painter::cover_fonts()).await.unwrap()
    }

    /// The numbers are those of the badges that are in use already.
    #[tokio::test]
    async fn places_everything_alike_in_every_format() {
        for (icon, text, font_size, classes, expected) in [
            ("", "Badge", None, "", [89, 16, 161, 39]),
            ("docker", "Docker 배포", None, "", [42, 14, 208, 35]),
            ("docker", "Badge", Some(16), "flex-col gap-0", [102, 9, 148, 43]),
        ] {
            for (format, scale) in FORMATS {
                let picture = draw(|badge| {
                    (badge.width, badge.height, badge.format, badge.scale) = (250, 50, format, scale);
                    (badge.text, badge.font_size, badge.tailwind) = (text.to_owned(), font_size, classes.to_owned());
                    badge.icon = icon.to_owned();
                })
                .await;
                let picture = open(&rasterized(picture, format, 250, 50).await);
                assert_eq!((picture.width(), picture.height()), (250 * u32::from(scale), 50 * u32::from(scale)));
                let bounds = bounds(&picture).map(|edge| edge / u32::from(scale));
                let is_near = bounds.iter().zip(expected).all(|(edge, expected)| edge.abs_diff(expected) <= 1);
                assert!(is_near, "{text} {format:?} {scale}: {bounds:?} instead of {expected:?}");
            }
        }
    }

    #[tokio::test]
    async fn puts_only_what_it_draws_into_an_svg() {
        let svg = |icon: &'static str| async move {
            let svg = draw(|badge| {
                badge.format = Format::Svg;
                badge.icon = icon.to_owned();
                badge.text = "<b>&amp;</b>".to_owned();
                badge.tailwind = "bg-[url(data:image/svg+xml,<svg/>)]".to_owned();
            });
            String::from_utf8(svg.await.to_vec()).unwrap()
        };
        let shapes = svg("docker").await;
        for unwanted in ["data:", "<text", "<style", "<script", "<b>"] {
            assert!(!shapes.contains(unwanted), "{unwanted}");
        }
        let bitmap = svg("bicon").await;
        assert!(
            bitmap.contains("data:image/png;base64,") && bitmap.len() < 100_000,
            "{}",
            bitmap.len()
        );
    }
}
