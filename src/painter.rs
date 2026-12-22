use std::sync::{Arc, LazyLock};

use axum::body::Bytes;
use takumi::{
    prelude::{FontError, FontOverride, FontResource, Fonts, Node, OutputFormat, RenderOptions, Style, Viewport},
    render, write_image,
};

use crate::error::{AppError, Result};

pub const LATIN: &str = "Inter";
pub const KOREAN: &str = "Noto Sans KR";
pub const LOCAL_WEIGHTS: [u16; 2] = [400, 700];

/// The fonts that come with this server. Characters that one font lacks are drawn with the other.
static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let mut fonts = Fonts::default();
    let files: [(&str, u16, &[u8]); 4] = [
        (LATIN, 400, include_bytes!("../assets/fonts/inter-latin-400-normal.woff2")),
        (LATIN, 700, include_bytes!("../assets/fonts/inter-latin-700-normal.woff2")),
        (KOREAN, 400, include_bytes!("../assets/fonts/noto-sans-kr-korean-400-normal.woff2")),
        (KOREAN, 700, include_bytes!("../assets/fonts/noto-sans-kr-korean-700-normal.woff2")),
    ];
    for (family, weight, file) in files {
        add_font(&mut fonts, family, weight, file).expect("the fonts are part of this program");
    }
    fonts
});

fn add_font(fonts: &mut Fonts, family: &str, weight: u16, file: &[u8]) -> Result<(), FontError> {
    let font = FontResource::new(file).override_info(FontOverride {
        family_name: Some(Arc::from(family)),
        weight: Some(weight.into()),
        ..FontOverride::default()
    });
    fonts.register(font).map(drop)
}

pub fn local_fonts() -> Fonts {
    FONTS.clone()
}

/// Adds a font to those that come with this server. Returns `None` when the file is not a font.
pub fn with_font(family: &str, weight: u16, file: &[u8]) -> Option<Fonts> {
    let mut fonts = local_fonts();
    add_font(&mut fonts, family, weight, file).ok()?;
    Some(fonts)
}

/// Reads declarations that are part of this program.
pub fn style(declarations: &str) -> Style {
    declarations
        .parse()
        .unwrap_or_else(|error| panic!("invalid style {declarations}: {error}"))
}

/// Draws a picture and writes it as PNG.
pub async fn draw(node: Node, width: u32, height: u32, fonts: Fonts) -> Result<Bytes> {
    let work = move || {
        let options = RenderOptions::builder()
            .viewport(Viewport::new((width, height)))
            .node(node)
            .fonts(&fonts)
            .build();
        let mut png = Vec::new();
        render(options)
            .and_then(|picture| write_image(&picture, &mut png, OutputFormat::Png))
            .map(|()| Bytes::from(png))
    };
    let drawn = tokio::task::spawn_blocking(work).await;
    match drawn {
        Ok(Ok(png)) => Ok(png),
        Ok(Err(error)) => {
            tracing::error!(%error, "a picture could not be drawn");
            Err(AppError::ImageGenerateFailed)
        }
        Err(error) => {
            tracing::error!(%error, "drawing a picture failed");
            Err(AppError::ImageGenerateFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn draws_a_picture_of_the_requested_size() {
        let node = Node::text("가 a").with_style(style("font-family: Inter; font-size: 20px"));
        let png = draw(node, 30, 20, local_fonts()).await.unwrap();
        let picture = image::load_from_memory(&png).unwrap();
        assert_eq!((picture.width(), picture.height()), (30, 20));
    }

    #[test]
    fn refuses_files_that_are_not_fonts() {
        assert!(with_font("x", 400, b"<html>").is_none());
    }
}
