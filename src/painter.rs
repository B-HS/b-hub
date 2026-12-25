use std::{
    num::NonZero,
    sync::{Arc, LazyLock, OnceLock},
    thread::available_parallelism,
    time::Duration,
};

use axum::body::Bytes;
use takumi::{
    measure,
    prelude::{
        Cache, CacheOptions, Error, FontError, FontOverride, FontResource, Fonts, MeasuredNode, Node, OutputFormat, RenderOptions, Style,
        SvgOptions, UnicodeRange, Viewport,
    },
    render, render_svg, write_image,
};
use tokio::{sync::Semaphore, task::spawn_blocking, time::timeout};

use crate::error::{AppError, Result};

pub const LATIN: &str = "Inter";
pub const KOREAN: &str = "Noto Sans KR";
pub const MONOSPACED: &str = "JetBrains Mono";
/// Draws the characters that other fonts lack, in every weight.
pub const FALLBACK: &str = "Pretendard";
pub const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];
const COVER_FAMILIES: [&str; 2] = [LATIN, KOREAN];
const COVER_WEIGHTS: [u16; 2] = [400, 700];
/// Everything but accents that stand on their own. The library takes a letter apart when a font lacks it, but most fonts
/// do not say where an accent goes, so it would end up on the next letter. The fallback has such letters as a whole.
const WITHOUT_ACCENTS: [UnicodeRange; 2] = [UnicodeRange::new(0, 0x2ff), UnicodeRange::new(0x370, 0x10_ffff)];
/// How much the library keeps between pictures: shapes of characters, opened icons and the like.
const MAX_CACHE_BYTES: u64 = 32 * 1024 * 1024;
/// How long a picture may wait for its turn. Tests are not optimized and draw many at once, so theirs take longer.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 600 } else { 10 });
const BUILT_IN: &str = "the fonts are part of this program";

/// The files of a font for every weight, each with the same characters.
macro_rules! every_weight {
    ($name:literal) => {
        &[
            &[include_bytes!(concat!("../assets/fonts/", $name, "-100-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-200-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-300-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-400-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-500-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-600-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-700-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-800-normal.woff2"))],
            &[include_bytes!(concat!("../assets/fonts/", $name, "-900-normal.woff2"))],
        ]
    };
}

/// The only file of the monospaced font for one weight.
macro_rules! complete {
    ($weight:literal) => {
        &[include_bytes!(concat!("../assets/fonts/jetbrains-mono-", $weight, "-normal.woff"))]
    };
}

/// The files of the monospaced font for one weight, each with the characters of other scripts. None of them has symbols
/// such as `─`, so those are drawn in the closest weight with a complete file.
/// The last one is asked first, and has to know the character that ends shortened text.
macro_rules! every_script {
    ($weight:literal, $closest:literal) => {
        &[
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-", $closest, "-normal.woff")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-latin-ext-", $weight, "-normal.woff2")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-cyrillic-", $weight, "-normal.woff2")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-cyrillic-ext-", $weight, "-normal.woff2")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-greek-", $weight, "-normal.woff2")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-vietnamese-", $weight, "-normal.woff2")),
            include_bytes!(concat!("../assets/fonts/jetbrains-mono-latin-", $weight, "-normal.woff2")),
        ]
    };
}

/// A font that comes with this server.
struct LocalFont {
    name: &'static str,
    /// The files of each weight, in the order of `WEIGHTS`. The last ones also stand for heavier weights.
    files: &'static [&'static [&'static [u8]]],
    /// Every weight takes memory once it is opened, so that happens when it is first asked for.
    opened: [OnceLock<Fonts>; WEIGHTS.len()],
}

impl LocalFont {
    const fn new(name: &'static str, files: &'static [&'static [&'static [u8]]]) -> Self {
        Self {
            name,
            files,
            opened: [const { OnceLock::new() }; WEIGHTS.len()],
        }
    }

    fn fonts(&self, weight: u16) -> Option<Fonts> {
        let index = WEIGHTS.iter().position(|known| *known == weight)?;
        let open = || {
            let mut fonts = FALLBACK_FONTS.clone();
            for file in self.files[index.min(self.files.len() - 1)] {
                add(&mut fonts, without_accents(font(self.name, Some(weight), file))).expect(BUILT_IN);
            }
            fonts
        };
        Some(self.opened[index].get_or_init(open).clone())
    }
}

static LOCAL_FONTS: [LocalFont; 3] = [
    LocalFont::new(LATIN, every_weight!("inter-latin")),
    LocalFont::new(KOREAN, every_weight!("noto-sans-kr-korean")),
    LocalFont::new(
        MONOSPACED,
        &[
            every_script!("100", "400"),
            every_script!("200", "400"),
            every_script!("300", "400"),
            complete!("400"),
            complete!("500"),
            complete!("600"),
            every_script!("700", "800"),
            complete!("800"),
        ],
    ),
];

/// One file holds every weight. Naming a weight here would draw all text in that weight.
static FALLBACK_FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut fonts = Fonts::default();
    let file = include_bytes!("../assets/fonts/pretendard-variable.woff2");
    add(&mut fonts, font(FALLBACK, None, file)).expect(BUILT_IN);
    fonts
});

static COVER_FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut fonts = Fonts::default();
    for LocalFont { name, files, .. } in LOCAL_FONTS.iter().filter(|font| COVER_FAMILIES.contains(&font.name)) {
        for (weight, files) in WEIGHTS.into_iter().zip(*files) {
            if COVER_WEIGHTS.contains(&weight) {
                for file in *files {
                    add(&mut fonts, font(name, Some(weight), file)).expect(BUILT_IN);
                }
            }
        }
    }
    fonts
});

static CACHE: LazyLock<Cache> = LazyLock::new(|| CacheOptions::builder().max_bytes(MAX_CACHE_BYTES).build());

fn font<'a>(family: &str, weight: Option<u16>, file: &'a [u8]) -> FontResource<'a> {
    FontResource::new(file).override_info(FontOverride {
        family_name: Some(Arc::from(family)),
        weight: weight.map(f32::from),
        ..FontOverride::default()
    })
}

fn without_accents(font: FontResource) -> FontResource {
    font.unicode_range(WITHOUT_ACCENTS.into_iter().collect())
}

/// Returns how much memory the font takes.
fn add(fonts: &mut Fonts, font: FontResource) -> Result<usize, FontError> {
    let font = font.into_resolved()?;
    let size = font.byte_len();
    fonts.register(font)?;
    Ok(size)
}

/// The fonts of post covers. Characters that one font lacks are drawn with the other.
pub fn cover_fonts() -> Fonts {
    COVER_FONTS.clone()
}

/// The names and weights of the fonts that come with this server.
pub fn local_fonts() -> impl Iterator<Item = (&'static str, &'static [u16])> {
    let fonts = LOCAL_FONTS.iter().map(|font| (font.name, &WEIGHTS[..font.files.len()]));
    fonts.chain([(FALLBACK, &WEIGHTS[..])])
}

/// Finds a font that comes with this server, together with the fallback.
pub fn local_font(name: &str, weight: u16) -> Option<(Fonts, &'static str)> {
    if name == FALLBACK {
        return Some((FALLBACK_FONTS.clone(), FALLBACK));
    }
    let font = LOCAL_FONTS.iter().find(|font| font.name == name)?;
    Some((font.fonts(weight)?, font.name))
}

/// Opens a font, together with the fallback, and tells how much memory it takes.
/// Returns `None` when the file is not a font.
pub fn with_font(family: &str, weight: u16, file: &[u8]) -> Option<(Fonts, usize)> {
    let mut fonts = FALLBACK_FONTS.clone();
    let size = add(&mut fonts, without_accents(font(family, Some(weight), file))).ok()?;
    Some((fonts, size))
}

/// Reads declarations that are part of this program.
pub fn style(declarations: &str) -> Style {
    declarations
        .parse()
        .unwrap_or_else(|error| panic!("invalid style {declarations}: {error}"))
}

pub fn viewport(width: u32, height: u32, scale: u8) -> Viewport {
    let pixels = |side: u32| side * u32::from(scale);
    Viewport::new((pixels(width), pixels(height))).with_device_pixel_ratio(scale.into())
}

pub fn options(node: Node, viewport: Viewport, fonts: &Fonts) -> RenderOptions<'_> {
    RenderOptions::builder()
        .viewport(viewport)
        .node(node)
        .fonts(fonts)
        .cache(CACHE.clone())
        .build()
}

/// Returns how far down a line of text has to move for its font to be in the middle.
/// Like browsers, the library puts it on a whole pixel above that, so it is up to one pixel off.
pub fn distance_to_middle(fonts: &Fonts, family: &str, size: u32, line_height: f32, scale: u8) -> f32 {
    let declarations = format!("font-family: '{family}'; font-size: {size}px; line-height: {line_height}");
    let node = Node::text("x").with_style(style(&declarations));
    let line = measure(options(node, Viewport::default().with_device_pixel_ratio(scale.into()), fonts)).ok();
    let distance = line.and_then(|line| {
        let text = line.runs.first()?;
        Some((line.height - text.height) / 2.0 - text.y)
    });
    distance.unwrap_or_default() / f32::from(scale)
}

/// Returns how far down the text of a picture has to move to stand on a whole pixel. PNG files have it there anyway,
/// but an SVG has it exactly where the layout does, which blurs the lower end of every letter.
/// Text that is turned or scaled stays where it is.
pub fn distance_to_pixel(node: Node, width: u32, height: u32, fonts: &Fonts) -> f32 {
    fn top_of_text(node: &MeasuredNode) -> Option<f32> {
        if node.runs.is_empty() {
            return node.children.iter().find_map(top_of_text);
        }
        let [a, b, c, d, _, top] = node.transform;
        let is_upright = [a - 1.0, b, c, d - 1.0].into_iter().all(|change| change.abs() < 0.001);
        is_upright.then_some(top)
    }
    // The letters stand a whole number of pixels below the top of their line.
    let measured = measure(options(node, viewport(width, height, 1), fonts)).ok();
    let top = measured.as_ref().and_then(top_of_text).unwrap_or_default();
    (top + 0.5).floor() - top
}

/// Draws a picture and writes it as PNG, with `scale` pixels along each side of a pixel of the layout.
pub fn png(node: Node, width: u32, height: u32, scale: u8, fonts: &Fonts) -> Result<Bytes, Error> {
    let mut png = Vec::new();
    let picture = render(options(node, viewport(width, height, scale), fonts))?;
    write_image(&picture, &mut png, OutputFormat::Png)?;
    Ok(png.into_boxed_slice().into())
}

/// Draws a picture as SVG. Text becomes shapes, so whoever shows the picture needs no fonts.
pub fn svg(node: Node, width: u32, height: u32, fonts: &Fonts) -> Result<String, Error> {
    let options = SvgOptions::builder()
        .viewport(viewport(width, height, 1))
        .node(node)
        .fonts(fonts)
        .cache(CACHE.clone())
        .build();
    render_svg(options)
}

/// Draws a picture that is little work, and writes it as PNG.
pub async fn draw(node: Node, width: u32, height: u32, fonts: Fonts) -> Result<Bytes> {
    in_turn(Turn::Shared, move || png(node, width, height, 1, &fonts))
        .await?
        .map_err(failure)
}

/// Which pictures the painter works on meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// As many as there are processors.
    Shared,
    /// Only small ones. Pictures that take much time or memory would otherwise keep all others waiting, or take
    /// more memory together than there is.
    Alone,
    /// All but others of this kind. For files of which nobody knows yet how much work they are.
    Unsure,
}

/// Does something with pictures in the background, as soon as it is its turn.
pub async fn in_turn<T: Send + 'static>(turn: Turn, work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    /// More pictures at once would not be done sooner, and each takes memory.
    static TURNS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(available_parallelism().map_or(1, NonZero::get)));
    static LARGE: Semaphore = Semaphore::const_new(1);
    static UNSURE: Semaphore = Semaphore::const_new(1);

    let turns = timeout(PATIENCE, async {
        let only = match turn {
            Turn::Shared => None,
            Turn::Alone => Some(LARGE.acquire().await.expect("nothing closes this")),
            Turn::Unsure => Some(UNSURE.acquire().await.expect("nothing closes this")),
        };
        (only, TURNS.acquire().await.expect("nothing closes this"))
    });
    let Ok(turns) = turns.await else {
        tracing::warn!(?turn, "a picture waited too long for its turn");
        return Err(AppError::ImageGenerateFailed);
    };
    // The work goes on when nobody waits for it any more, so it keeps its turn until then.
    let work = move || {
        let _turns = turns;
        work()
    };
    spawn_blocking(work).await.map_err(failure)
}

/// Reports why there is no picture. Whoever asked for it only learns that something went wrong.
pub fn failure(error: impl std::error::Error) -> AppError {
    tracing::error!(%error, "a picture could not be drawn");
    AppError::ImageGenerateFailed
}

#[cfg(test)]
mod tests {
    use takumi::uncovered_characters;

    use super::*;

    #[test]
    fn draws_a_picture_of_the_requested_size() {
        let node = || Node::text("가 a").with_style(style("font-family: Inter; font-size: 20px"));
        for scale in 1..=3 {
            let png = png(node(), 30, 20, scale, &cover_fonts()).unwrap();
            let picture = image::load_from_memory(&png).unwrap();
            assert_eq!((picture.width(), picture.height()), (30 * u32::from(scale), 20 * u32::from(scale)));
        }
        let svg = svg(node(), 30, 20, &cover_fonts()).unwrap();
        assert!(svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20" viewBox="0 0 30 20">"#));
    }

    #[tokio::test]
    async fn draws_small_pictures_next_to_a_large_one() {
        for (turn, others) in [
            (Turn::Alone, [Turn::Shared, Turn::Unsure]),
            (Turn::Unsure, [Turn::Shared, Turn::Alone]),
        ] {
            let (finish, finished) = std::sync::mpsc::channel::<()>();
            let first = tokio::spawn(in_turn(turn, move || finished.recv().unwrap()));
            let waiting = tokio::spawn(in_turn(turn, || ()));
            if available_parallelism().unwrap().get() > 1 {
                for other in others {
                    in_turn(other, || ()).await.unwrap();
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!first.is_finished() && !waiting.is_finished(), "{turn:?}");
            finish.send(()).unwrap();
            first.await.unwrap().unwrap();
            waiting.await.unwrap().unwrap();
        }
    }

    #[test]
    fn draws_characters_that_a_font_lacks() {
        for (name, _) in local_fonts() {
            let (fonts, family) = local_font(name, 400).unwrap();
            let node = Node::text("Aéōế가힣뷁ㄱőЖαあ→₩①★✓…").with_style(style(&format!("font-family: '{family}'")));
            let options = RenderOptions::builder()
                .viewport(Viewport::new((400, 40)))
                .node(node)
                .fonts(&fonts)
                .build();
            assert_eq!(uncovered_characters(options).unwrap(), Vec::<char>::new(), "{name}");
        }
    }

    fn written<'a>(text: &str, fonts: &'a Fonts, family: &str, weight: u16) -> RenderOptions<'a> {
        let node = Node::text(text).with_style(style(&format!("font: 100px '{family}'; font-weight: {weight}")));
        options(node, Viewport::new((400, 200)), fonts)
    }

    fn width(text: &str, fonts: &Fonts, family: &str, weight: u16) -> f32 {
        let measured = measure(written(text, fonts, family, weight)).unwrap();
        let runs = measured.children.iter().flat_map(|child| &child.runs).chain(&measured.runs);
        runs.map(|run| run.width).sum()
    }

    /// Consoles show these characters, and only the monospaced font has them.
    #[test]
    fn draws_symbols_as_wide_as_letters() {
        for weight in WEIGHTS {
            let (fonts, family) = local_font(MONOSPACED, weight).unwrap();
            for symbol in ["⚡", "❯", "─", "├", "█", "░", "∀", "ℕ", "≤", "●", "\u{e0a0}"] {
                let uncovered = uncovered_characters(written(symbol, &fonts, family, weight)).unwrap();
                assert_eq!(uncovered, Vec::<char>::new(), "{weight}");
                let width = width(symbol, &fonts, family, weight);
                assert!((width - 60.0).abs() < 0.1, "{symbol} {weight}: {width}");
            }
        }
    }

    #[test]
    fn takes_accented_letters_from_the_fallback() {
        let file = include_bytes!("../assets/fonts/noto-sans-kr-korean-400-normal.woff2");
        let expected = width("ō", &FALLBACK_FONTS, FALLBACK, 400);
        let (downloaded, _) = with_font("downloaded", 400, file).unwrap();
        let (local, _) = local_font(KOREAN, 400).unwrap();
        for (fonts, family) in [(downloaded, "downloaded"), (local, KOREAN)] {
            assert!((width("ō", &fonts, family, 400) - expected).abs() < 0.1, "{family}");
            assert!((width("o", &fonts, family, 400) - expected).abs() > 0.1, "{family}");
        }
    }

    #[test]
    fn ends_shortened_text_in_the_same_font() {
        for (name, _) in local_fonts() {
            let (fonts, family) = local_font(name, 600).unwrap();
            let declarations =
                format!("font-family: '{family}'; width: 90px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap");
            let options = RenderOptions::builder()
                .viewport(Viewport::new((100, 40)))
                .node(Node::text("React Compiler").with_style(style(&declarations)))
                .fonts(&fonts)
                .build();
            let measured = format!("{:?}", measure(options).unwrap());
            assert!(measured.contains('…'), "{name}: {measured}");
        }
    }

    #[test]
    fn finds_only_fonts_that_come_with_this_server() {
        for (name, _) in local_fonts() {
            assert!(WEIGHTS.iter().all(|weight| local_font(name, *weight).is_some()), "{name}");
        }
        assert!(local_font("Unknown", 400).is_none());
        assert!(local_font(LATIN, 450).is_none());
    }

    #[test]
    fn refuses_files_that_are_not_fonts() {
        assert!(with_font("x", 400, b"<html>").is_none());
    }
}
