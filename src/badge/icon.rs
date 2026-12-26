use std::{io::Cursor, time::Duration};

use axum::body::Bytes;
use image::ImageFormat;
use reqwest::header::{LOCATION, USER_AGENT};
use takumi::prelude::{Error, Fonts, ImageData, ImageSource, ImageSourceInput, Node};
use tokio::time::timeout;
use url::Url;

use super::{
    BadgeDescription, Badges, MAX_SCALE,
    effort::Effort,
    is_drawable,
    kept::{self, Kept},
    svg,
};
use crate::{
    assets, outbound,
    painter::{self, Turn},
    picture, public_host,
};

const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_REDIRECTS: usize = 3;
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// A small file can hold a picture that takes far more memory than this server has.
const MAX_PIXELS: u64 = 10_000_000;
/// Larger pictures are opened one after another.
const MAX_SMALL_PIXELS: u64 = 1_000_000;
/// An SVG that is too much work at this size is refused right away.
const LEAST_SIZE: u32 = 64;
/// How many icons are loaded at once. All others wait, because each takes memory until it is checked.
pub(super) const LOADED_AT_ONCE: usize = 16;
const FORMATS: [ImageFormat; 5] = [
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::Gif,
    ImageFormat::WebP,
    ImageFormat::Ico,
];
const CLIENT: &str = "Mozilla/5.0 Badge-Generator/1.0";

/// Finds an icon that comes with this server.
fn local_icon(name: &str) -> Option<Bytes> {
    ["svg", "png"]
        .into_iter()
        .find_map(|extension| assets::find(&format!("icon/{name}.{extension}")))
        .map(Bytes::from_static)
}

/// Reads the width and height of a picture, unless it is an SVG or in a format that is not supported.
fn size(file: &[u8]) -> Option<(u32, u32)> {
    image::guess_format(file).ok().filter(|format| FORMATS.contains(format))?;
    picture::size(file)
}

/// Decides next to which pictures a file is opened, and refuses those that take too much memory.
fn turn(file: &[u8]) -> Option<Turn> {
    if svg::text(file).is_some() {
        return Some(Turn::Unsure);
    }
    let (width, height) = size(file)?;
    match u64::from(width) * u64::from(height) {
        pixels if pixels > MAX_PIXELS => None,
        pixels if pixels > MAX_SMALL_PIXELS => Some(Turn::Alone),
        _ => Some(Turn::Shared),
    }
}

/// Returns a file that can be drawn, unless it is damaged or too much work.
/// SVG files are cleaned up, and ICO files, which hold several pictures, have to be converted.
fn drawable(file: Bytes) -> Option<Bytes> {
    if let Some(text) = svg::text(&file) {
        let file = Bytes::from(svg::readable(text)?);
        ImageSource::from_bytes(&file).ok()?;
        let (fonts, _) = painter::local_font(painter::LATIN, 400)?;
        let effort = Effort::of(node(&file, LEAST_SIZE), LEAST_SIZE, LEAST_SIZE, 1, &fonts).ok()?;
        return effort.is_bearable().then_some(file);
    }
    if image::guess_format(&file).is_ok_and(|format| format == ImageFormat::Ico) {
        let mut png = Cursor::new(Vec::new());
        let picture = image::load_from_memory_with_format(&file, ImageFormat::Ico).ok()?;
        picture.write_to(&mut png, ImageFormat::Png).ok()?;
        return Some(png.into_inner().into());
    }
    ImageSource::from_bytes(&file).is_ok().then_some(file)
}

/// Opens a file from another server to find out whether it can be drawn.
async fn checked(file: Bytes) -> Option<Bytes> {
    let file = picture::without_extras(file)?;
    painter::in_turn(turn(&file)?, || drawable(file)).await.ok().flatten()
}

pub(super) fn node(icon: &[u8], size: u32) -> Node {
    #[expect(clippy::cast_precision_loss, reason = "sizes are small")]
    let side = Some(size as f32);
    let icon = ImageData {
        src: ImageSourceInput::Buffer(icon.to_vec()),
        width: side,
        height: side,
    };
    Node::image(icon).with_style(painter::style("object-fit: contain"))
}

/// Prepares an icon for an SVG. Icons that are more than shapes would be put there as the whole file, with everything in it.
/// They become a small PNG file instead.
pub(super) fn for_svg(icon: Bytes, side: u32, fonts: &Fonts) -> Result<Bytes, Error> {
    let svg = painter::svg(node(&icon, side), side, side, fonts)?;
    if !svg.contains("data:") {
        return Ok(icon);
    }
    painter::png(node(&icon, side), side, side, scale_in_svg(&icon, side), fonts)
}

/// Returns how much work it may be to prepare an icon for an SVG.
pub(super) fn effort_for_svg(icon: &[u8], side: u32, fonts: &Fonts) -> Result<Effort, Error> {
    Effort::of(node(icon, side), side, side, scale_in_svg(icon, side), fonts)
}

/// Chooses the scale of an icon that becomes a PNG file.
fn scale_in_svg(icon: &[u8], side: u32) -> u8 {
    // More pixels than the icon has would only blur it.
    let useful = size(icon).map_or(MAX_SCALE.into(), |(width, height)| width.max(height).div_ceil(side));
    let scale = (1..=MAX_SCALE)
        .rev()
        .find(|scale| u32::from(*scale) <= useful && is_drawable(side, side, *scale));
    scale.unwrap_or(1)
}

/// Changes an address to the encrypted one, and refuses those that lead into the network of this server.
fn allowed(mut address: Url) -> Option<Url> {
    if address.scheme() == "http" {
        address.set_scheme("https").ok()?;
    }
    let is_public = address.scheme() == "https" && address.host_str().is_some_and(public_host::is_public);
    is_public.then_some(address)
}

impl Badges {
    pub(super) async fn icon(&self, badge: &BadgeDescription) -> Option<Bytes> {
        if badge.icon_url.is_empty() {
            return local_icon(&badge.icon);
        }
        let address = badge.icon_url.as_str();
        kept::find_or_load(&self.icons, address.to_owned(), self.load_icon(address))
            .await
            .content
    }

    pub(super) async fn load_icon(&self, address: &str) -> Kept<Option<Bytes>> {
        let download = async {
            let turn = self.icon_turns.acquire().await.ok()?;
            Some((self.download_icon(address).await?, turn))
        };
        let icon = match timeout(TIMEOUT, download).await {
            Ok(Some((file, _turn))) => checked(file).await,
            _ => None,
        };
        Kept {
            is_complete: icon.is_some(),
            size: address.len() + icon.as_ref().map_or(0, Bytes::len),
            content: icon,
        }
    }

    /// Downloads an icon, checking every address on the way.
    async fn download_icon(&self, address: &str) -> Option<Bytes> {
        let mut address = Url::parse(address).ok()?;
        for _ in 0..=MAX_REDIRECTS {
            address = allowed(address)?;
            let response = self.outbound.get_guarded(&address).header(USER_AGENT, CLIENT).send().await.ok()?;
            if !response.status().is_redirection() {
                return outbound::read(response, MAX_BYTES).await;
            }
            address = address.join(response.headers().get(LOCATION)?.to_str().ok()?).ok()?;
        }
        None
    }
}

#[cfg(test)]
pub mod tests {
    use image::DynamicImage;

    use super::*;

    #[test]
    fn finds_local_icons_by_name() {
        assert!(local_icon("docker").is_some());
        assert!(local_icon("bicon").is_some());
        for name in ["", "unknown", "../favicon", "docker.svg"] {
            assert!(local_icon(name).is_none(), "{name}");
        }
    }

    #[test]
    fn takes_only_shapes_into_an_svg() {
        let (fonts, _) = painter::local_font(painter::LATIN, 400).unwrap();
        let icon = |inside: &str| {
            let head = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><script>alert(1)</script>"#;
            Bytes::from(format!("{head}{inside}</svg>"))
        };
        let shapes = icon(r#"<rect width="9" height="9"/>"#);
        assert_eq!(for_svg(shapes.clone(), 30, &fonts).unwrap(), shapes);

        let blurred = icon(r#"<filter id="f"><feGaussianBlur stdDeviation="1"/></filter><rect width="9" height="9" filter="url(#f)"/>"#);
        let picture = image::load_from_memory(&for_svg(blurred, 30, &fonts).unwrap()).unwrap();
        assert_eq!((picture.width(), picture.height()), (90, 90));
    }

    pub fn encoded(format: ImageFormat, width: u32, height: u32) -> Bytes {
        let picture = match format {
            ImageFormat::Jpeg => DynamicImage::new_rgb8(width, height),
            _ => DynamicImage::new_rgba8(width, height),
        };
        let mut file = Cursor::new(Vec::new());
        picture.write_to(&mut file, format).unwrap();
        file.into_inner().into()
    }

    #[test]
    fn recognizes_pictures() {
        let png = encoded(ImageFormat::Png, 2, 2);
        assert_eq!(drawable(png.clone()), Some(png));
        assert!(drawable(Bytes::from_static(b"<?xml version=\"1.0\"?><svg/>")).is_some());
        for file in [&b""[..], b"<html>", b"\0\0\x01\0", b"\x89PNG\r\n\x1a\n", b"BM"] {
            assert!(drawable(Bytes::from_static(file)).is_none());
        }
        for format in FORMATS {
            let file = encoded(format, 90, 90);
            assert!(drawable(file.slice(..file.len() / 2)).is_none(), "{format:?}");
            assert!(drawable(file).is_some(), "{format:?}");
        }
    }

    #[tokio::test]
    async fn opens_large_pictures_one_after_another() {
        for (width, height, expected) in [
            (1_000, 1_000, Some(Turn::Shared)),
            (1_000, 1_001, Some(Turn::Alone)),
            (4_000, 2_500, Some(Turn::Alone)),
            (4_000, 2_501, None),
        ] {
            let png = encoded(ImageFormat::Png, width, height);
            assert!(png.len() < MAX_BYTES);
            assert_eq!(turn(&png), expected, "{width} {height}");
            assert_eq!(checked(png).await.is_some(), expected.is_some(), "{width} {height}");
        }
        assert_eq!(turn(b"<svg/>"), Some(Turn::Unsure));
    }

    #[tokio::test]
    async fn opens_only_what_is_drawn() {
        let png = encoded(ImageFormat::Png, 32, 32);
        assert_eq!(checked(picture::tests::with_extras(&png).into()).await, Some(png));
        assert!(checked(picture::tests::with_large_frame(100, 100).into()).await.is_some());
        assert!(checked(picture::tests::with_large_frame(2_000, 1_000).into()).await.is_none());
    }

    #[test]
    fn refuses_an_svg_that_takes_too_long() {
        assert!(drawable(svg::tests::copied_square(2).into()).is_some());
        assert!(drawable(svg::tests::copied_square(6).into()).is_none());
        let dashes = |length: &str| {
            let line = format!(r#"<path stroke="red" stroke-dasharray="{length}" d="M0 0L9 9"/>"#).repeat(9);
            svg::tests::svg(&line)
        };
        assert!(svg::readable(&dashes("0.0001")).is_some());
        assert!(drawable(dashes("1").into()).is_some());
        assert!(drawable(dashes("0.0001").into()).is_none());
    }

    #[test]
    fn takes_the_largest_picture_out_of_an_ico_file() {
        let frame = |side| {
            let png = encoded(ImageFormat::Png, side, side);
            image::codecs::ico::IcoFrame::with_encoded(png.to_vec(), side, side, image::ExtendedColorType::Rgba8).unwrap()
        };
        let mut ico = Vec::new();
        image::codecs::ico::IcoEncoder::new(&mut ico)
            .encode_images(&[frame(16), frame(48), frame(32)])
            .unwrap();
        let png = drawable(ico.into()).unwrap();
        assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
        assert_eq!(image::load_from_memory(&png).unwrap().width(), 48);
    }

    #[test]
    fn asks_only_public_hosts() {
        let allowed = |address: &str| allowed(address.parse().unwrap()).map(String::from);
        assert_eq!(
            allowed("https://example.test/icon.svg").as_deref(),
            Some("https://example.test/icon.svg")
        );
        assert_eq!(
            allowed("http://example.test/icon.svg").as_deref(),
            Some("https://example.test/icon.svg")
        );
        for address in [
            "http://192.168.0.1/icon.svg",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "file:///etc/passwd",
            "data:image/svg+xml,<svg/>",
        ] {
            assert_eq!(allowed(address), None, "{address}");
        }
    }
}
