//! Reads pictures that people send, and writes them as WebP.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits, metadata::Orientation};
use moxcms::{ColorProfile, Layout, TransformOptions};
use takumi::{
    prelude::{Bitmap, OutputFormat, Quality},
    write_image,
};

/// Larger pictures are refused, because reading, turning and writing one takes up to ten bytes of memory for every pixel.
const MAX_PIXELS: u64 = 25_000_000;
/// The same for pictures with more than eight bits for a color.
const MAX_BYTES: u64 = 4 * MAX_PIXELS;
/// How much a PNG may unpack besides its pixels. A color profile takes a few megabytes at most.
const MAX_PNG_EXTRAS: u64 = 8 * 1024 * 1024;
const QUALITY: Quality = Quality::new(80);
/// How many pixels get other colors at once.
const PIXELS_AT_ONCE: usize = 4096;
const PREVIEW_SIDE: u32 = 100;
const PREVIEW_QUALITY: Quality = Quality::new(60);

#[derive(Debug, thiserror::Error)]
pub enum PictureError {
    #[error("the picture has too many pixels: {0} x {1}")]
    TooLarge(u32, u32),
    #[error("this is no picture of a supported kind")]
    Unsupported,
    #[error("the picture cannot be read: {0}")]
    Unreadable(#[from] ImageError),
    #[error("the picture cannot be written: {0}")]
    Unwritable(String),
}

/// A picture as it is stored.
#[derive(Debug)]
pub struct Webp {
    pub content: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Writes a picture as WebP, the way it is meant to be looked at. Of a picture that moves, only the beginning is left.
pub fn to_webp(content: &[u8]) -> Result<Webp, PictureError> {
    let (mut picture, orientation) = read(content)?;
    picture.apply_orientation(orientation);
    write(picture, QUALITY)
}

/// Shrinks a picture to a small preview.
pub fn preview(content: &[u8]) -> Result<Vec<u8>, PictureError> {
    let (picture, orientation) = read(content)?;
    let mut preview = picture.thumbnail(PREVIEW_SIDE, PREVIEW_SIDE);
    drop(picture);
    preview.apply_orientation(orientation);
    write(preview, PREVIEW_QUALITY).map(|preview| preview.content)
}

/// Reads a picture and how it has to be turned. Its size is known before anything of it is unpacked.
fn read(content: &[u8]) -> Result<(DynamicImage, Orientation), PictureError> {
    let mut reader = ImageReader::new(Cursor::new(content))
        .with_guessed_format()
        .map_err(ImageError::from)?;
    match reader.format() {
        Some(ImageFormat::Png) => {
            let mut limits = Limits::default();
            limits.max_alloc = Some(MAX_PNG_EXTRAS);
            reader.limits(limits);
        }
        Some(ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP) => {}
        // Nobody needs previews of icons.
        _ => return Err(PictureError::Unsupported),
    }
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS || decoder.total_bytes() > MAX_BYTES {
        return Err(PictureError::TooLarge(width, height));
    }
    // What is wrong with these does not matter to the picture.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile().ok().flatten();
    let mut picture = DynamicImage::from_decoder(decoder)?;
    if let Some(profile) = profile {
        picture = to_srgb(picture, &profile);
    }
    Ok((picture, orientation))
}

/// Changes the colors of a picture to those that screens assume when nothing is said about them. Phones use others.
fn to_srgb(mut picture: DynamicImage, profile: &[u8]) -> DynamicImage {
    let (layout, channels) = match &picture {
        DynamicImage::ImageRgb8(_) => (Layout::Rgb, 3),
        DynamicImage::ImageRgba8(_) => (Layout::Rgba, 4),
        _ => return picture,
    };
    let transform = ColorProfile::new_from_slice(profile)
        .and_then(|profile| profile.create_transform_8bit(layout, &ColorProfile::new_srgb(), layout, TransformOptions::default()));
    let Ok(transform) = transform else {
        return picture;
    };
    let pixels: &mut [u8] = match &mut picture {
        DynamicImage::ImageRgb8(pixels) => pixels,
        DynamicImage::ImageRgba8(pixels) => pixels,
        _ => return picture,
    };
    // A copy of a part at a time takes less memory than one of the picture.
    let mut original = Vec::with_capacity(PIXELS_AT_ONCE * channels);
    for part in pixels.chunks_mut(PIXELS_AT_ONCE * channels) {
        original.clear();
        original.extend_from_slice(part);
        transform.transform(&original, part).expect("both have the same size");
    }
    picture
}

fn write(picture: DynamicImage, quality: Quality) -> Result<Webp, PictureError> {
    let (width, height) = (picture.width(), picture.height());
    let pixels = picture.into_rgba8().into_raw();
    let picture = Bitmap::from_raw(width, height, pixels).expect("there are four bytes for every pixel");
    let mut content = Vec::new();
    write_image(&picture, &mut content, OutputFormat::WebP { quality }).map_err(|error| PictureError::Unwritable(error.to_string()))?;
    Ok(Webp { content, width, height })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::{Compression, write::ZlibEncoder};
    use image::{Frame, Rgb, RgbImage, Rgba, RgbaImage, codecs::gif::GifEncoder};

    use super::*;

    const EXIF: &[u8] = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";

    fn encode(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut content = Cursor::new(Vec::new());
        picture.into().write_to(&mut content, format).unwrap();
        content.into_inner()
    }

    /// Adds a part to a JPEG, right after its beginning.
    fn with_part(jpeg: &[u8], marker: u8, content: &[u8]) -> Vec<u8> {
        let length = u16::try_from(content.len() + 2).unwrap().to_be_bytes();
        [&jpeg[..2], &[0xff, marker], &length, content, &jpeg[2..]].concat()
    }

    /// Adds a part to a PNG, right after its size.
    fn with_chunk(png: &[u8], name: [u8; 4], content: &[u8]) -> Vec<u8> {
        const SIZE_END: usize = 33;
        let mut sum = flate2::Crc::new();
        sum.update(&name);
        sum.update(content);
        let length = u32::try_from(content.len()).unwrap().to_be_bytes();
        [
            &png[..SIZE_END],
            &length,
            &name,
            content,
            &sum.sum().to_be_bytes(),
            &png[SIZE_END..],
        ]
        .concat()
    }

    fn open(webp: &Webp) -> RgbaImage {
        let picture = image::load_from_memory_with_format(&webp.content, ImageFormat::WebP).unwrap();
        assert_eq!((picture.width(), picture.height()), (webp.width, webp.height));
        picture.into_rgba8()
    }

    fn is_close(left: Rgba<u8>, right: [u8; 4]) -> bool {
        left.0.iter().zip(right).all(|(left, right)| left.abs_diff(right) <= 6)
    }

    #[test]
    fn keeps_what_is_transparent() {
        let picture = RgbaImage::from_fn(40, 20, |x, _| Rgba([0, 0, 255, if x < 20 { 0 } else { 255 }]));
        let webp = open(&to_webp(&encode(picture, ImageFormat::Png)).unwrap());
        assert_eq!(webp.get_pixel(5, 5)[3], 0);
        assert!(is_close(*webp.get_pixel(35, 5), [0, 0, 255, 255]));
    }

    #[test]
    fn turns_photos_the_right_way_up() {
        let photo = RgbImage::from_fn(64, 32, |x, _| Rgb(if x < 32 { [255, 0, 0] } else { [0, 0, 255] }));
        let photo = with_part(&encode(photo, ImageFormat::Jpeg), 0xe1, EXIF);
        let webp = to_webp(&photo).unwrap();
        assert_eq!((webp.width, webp.height), (32, 64));
        assert!(is_close(*open(&webp).get_pixel(16, 8), [255, 0, 0, 255]));
        let preview = image::load_from_memory(&preview(&photo).unwrap()).unwrap();
        assert_eq!((preview.width(), preview.height()), (50, 100));
    }

    #[test]
    fn keeps_the_colors_of_phones() {
        let green = RgbImage::from_pixel(32, 32, Rgb([100, 200, 100]));
        let profile = ColorProfile::new_display_p3().encode().unwrap();
        let profile = [b"ICC_PROFILE\0\x01\x01", &profile[..]].concat();
        let photo = with_part(&encode(green, ImageFormat::Jpeg), 0xe2, &profile);
        // The same green has other numbers there.
        assert!(is_close(*open(&to_webp(&photo).unwrap()).get_pixel(16, 16), [48, 204, 88, 255]));
    }

    #[test]
    fn unpacks_only_profiles_of_a_reasonable_size() {
        let green = encode(RgbImage::from_pixel(32, 32, Rgb([100, 200, 100])), ImageFormat::Png);
        let mut profile = ColorProfile::new_display_p3().encode().unwrap();
        let color = |profile: &[u8]| {
            let mut packed = ZlibEncoder::new(b"a\0\0".to_vec(), Compression::fast());
            packed.write_all(profile).unwrap();
            let picture = with_chunk(&green, *b"iCCP", &packed.finish().unwrap());
            *open(&to_webp(&picture).unwrap()).get_pixel(16, 16)
        };
        assert!(is_close(color(&profile), [48, 204, 88, 255]));
        // The picture is worth more than its exact colors.
        profile.resize(usize::try_from(MAX_PNG_EXTRAS).unwrap() + 1, 0);
        assert!(is_close(color(&profile), [100, 200, 100, 255]));
    }

    #[test]
    fn shows_the_beginning_of_what_moves() {
        let mut gif = Vec::new();
        let mut encoder = GifEncoder::new(&mut gif);
        for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
            encoder
                .encode_frame(Frame::new(RgbaImage::from_pixel(16, 16, Rgba(color))))
                .unwrap();
        }
        drop(encoder);
        assert!(is_close(*open(&to_webp(&gif).unwrap()).get_pixel(8, 8), [255, 0, 0, 255]));
    }

    #[test]
    fn refuses_what_takes_too_much_memory() {
        let mut png = encode(RgbImage::new(5, 5), ImageFormat::Png);
        for (width, height) in [(5001_u32, 5000_u32), (30_000, 30_000)] {
            png[16..20].copy_from_slice(&width.to_be_bytes());
            png[20..24].copy_from_slice(&height.to_be_bytes());
            // The part ends with a checksum.
            let mut sum = flate2::Crc::new();
            sum.update(&png[12..29]);
            png[29..33].copy_from_slice(&sum.sum().to_be_bytes());
            assert!(matches!(to_webp(&png), Err(PictureError::TooLarge(..))), "{width} {height}");
        }
        assert!(matches!(to_webp(&png[..20]), Err(PictureError::Unreadable(_))));
        for content in [&b"no picture"[..], &encode(RgbaImage::new(5, 5), ImageFormat::Ico)] {
            assert!(matches!(to_webp(content), Err(PictureError::Unsupported)));
        }
    }

    #[test]
    fn shrinks_pictures() {
        let preview = preview(&encode(RgbaImage::new(300, 150), ImageFormat::Png)).unwrap();
        let preview = image::load_from_memory(&preview).unwrap();
        assert_eq!((preview.width(), preview.height()), (100, 50));
    }
}
