//! Estimates how much work a picture is before it is drawn. An address or an icon of a few hundred bytes can ask for one
//! that takes minutes or gigabytes, and nothing stops the painter once it has started.

use takumi::{
    prelude::{Affine, BlurType, Error, Filter, Fonts, ImageSource, MapDirection, Node, NodeKind, SizingContext},
    unstable::base::{
        geometry::{PathCommand, Point, Rect},
        layout::tree::RenderNode,
        resources::image::{SvgFilters, SvgImageData, SvgOp, SvgOpPaint, SvgStrokeStyle},
        scene::{NodePaint, Scene, SceneBounds},
        svg_filter::Kind,
    },
};

use crate::{
    painter::{self, Turn},
    picture,
};

/// What the library allows for one of its buffers.
const MAX_BUFFER: f32 = 67_108_864.0;
/// The library lets a filter of an SVG reach over five times the width and height of the picture.
const FILTER_REACH: f32 = 25.0;
const MAX_DASHES: f32 = 1_000_000.0;

/// Time and memory, both measured in pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Effort {
    /// How many pixels could be filled with a color meanwhile. A fast computer fills one in about a nanosecond.
    time: f32,
    /// How many pixels are kept at once. Each takes four bytes.
    memory: f32,
}

impl Effort {
    /// Up to this, pictures are drawn next to each other.
    const SMALL: Self = Self { time: 5e7, memory: 5e6 };
    const MAX: Self = Self { time: 5e8, memory: 3.2e7 };

    fn is_within(self, limit: Self) -> bool {
        self.time <= limit.time && self.memory <= limit.memory
    }

    /// Decides next to which pictures this one is drawn.
    pub fn turn(self) -> Turn {
        if self.is_within(Self::SMALL) { Turn::Shared } else { Turn::Alone }
    }

    pub fn is_bearable(self) -> bool {
        self.is_within(Self::MAX)
    }

    /// Adds the effort for something that is done before.
    pub fn after(self, first: Self) -> Self {
        Self {
            time: first.time + self.time,
            memory: first.memory.max(self.memory),
        }
    }

    /// Lays a picture out to find out what the painter would do.
    pub fn of(node: Node, width: u32, height: u32, scale: u8, fonts: &Fonts) -> Result<Self, Error> {
        let viewport = painter::viewport(width, height, scale);
        let context = painter::options(Node::default(), viewport, fonts).take_render_context();
        let scene = Scene::lay_out(RenderNode::from_node(&context, node), viewport, true)?;
        let canvas = SceneBounds::enclosing(0.0, 0.0, scene.size.width, scene.size.height);
        let mut estimate = Estimate::default();
        // The picture itself and the file that it becomes.
        estimate.keep(Self {
            time: 10.0 * area(canvas),
            memory: 2.0 * area(canvas),
        });
        scene.view().for_each_paint(|paint| estimate.visit(&scene, paint, canvas));
        Ok(Self {
            time: estimate.time,
            memory: estimate.kept + estimate.passing,
        })
    }
}

/// Adds up what the elements of a picture take.
#[derive(Default)]
struct Estimate {
    time: f32,
    /// The memory that is in use until the picture is done.
    kept: f32,
    /// The most memory that is in use only for a moment.
    passing: f32,
}

#[expect(clippy::cast_precision_loss, reason = "this is an estimate")]
fn count(items: usize) -> f32 {
    items as f32
}

#[expect(clippy::cast_precision_loss, reason = "this is an estimate")]
fn area(bounds: SceneBounds) -> f32 {
    let side = |from: i32, to: i32| (i64::from(to) - i64::from(from)).max(0) as f32;
    side(bounds.left, bounds.right) * side(bounds.top, bounds.bottom)
}

fn overlap(a: SceneBounds, b: SceneBounds) -> SceneBounds {
    SceneBounds {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

#[expect(clippy::cast_possible_truncation, reason = "the largest number is large enough")]
fn outset(bounds: SceneBounds, reach: f32) -> SceneBounds {
    let reach = reach as i32;
    SceneBounds {
        left: bounds.left.saturating_sub(reach),
        top: bounds.top.saturating_sub(reach),
        right: bounds.right.saturating_add(reach),
        bottom: bounds.bottom.saturating_add(reach),
    }
}

impl Estimate {
    fn keep(&mut self, effort: Effort) {
        self.time += effort.time;
        self.kept += effort.memory;
    }

    fn pass(&mut self, effort: Effort) {
        self.time += effort.time;
        self.passing = self.passing.max(effort.memory);
    }

    /// Adds an element, apart from its children.
    fn visit(&mut self, scene: &Scene, paint: &NodePaint, canvas: SceneBounds) {
        let (Some(node), Ok(layout)) = (scene.root.node_at_path(&paint.path), scene.results.layout(paint.node_id)) else {
            return;
        };
        let (style, sizing) = (&node.context.style, &node.context.sizing);
        let (scale, _) = paint.transform.decompose_layer();

        let images = [&style.background_data.background_image, &style.misc2_data.mask_image];
        let images: usize = images.into_iter().flatten().map(|images| images.len()).sum();
        self.time += 10.0 * count(images) * area(canvas);
        if style.needs_offscreen_compositing() || style.misc2_data.mask_image.is_some() {
            self.keep(Effort {
                time: 5.0 * area(canvas),
                memory: 2.0 * area(canvas),
            });
        }

        let filters = &style.misc1_data.filter;
        if !filters.is_empty() {
            let effect = paint.properties.border_box.effect.map(|effect| scene.properties.effect(effect));
            let content = effect.and_then(|effect| effect.content_bounds);
            self.pass(filtered(filters, content, canvas, sizing, scale));
        }
        let backdrop = &style.misc1_data.backdrop_filter;
        if !backdrop.is_empty() {
            self.pass(filtered(backdrop, None, canvas, sizing, scale));
        }

        let shadows = style.misc1_data.box_shadow.iter().flatten();
        let shadows = shadows.map(|shadow| (&shadow.blur_radius, shadow.spread_radius.to_px(sizing, 1.0)));
        let text_shadows = style.misc_inherited1_data.text_shadow.iter().flatten();
        for (blur, spread) in shadows.chain(text_shadows.map(|shadow| (&shadow.blur_radius, 0.0))) {
            let scale = scale.x.max(scale.y);
            let shape = SceneBounds::of_rect(layout.size, paint.transform).map_or(canvas, |shape| outset(shape, spread * scale));
            let reach = BlurType::Shadow.extent(blur.to_px(sizing, 1.0) * scale);
            let blurred = area(overlap(shape, outset(canvas, reach))) + area(canvas);
            self.pass(Effort {
                time: 3.0 * blurred,
                memory: blurred / 2.0,
            });
        }

        let Some(NodeKind::Image(image)) = node.node.as_ref().map(|node| &node.kind) else {
            return;
        };
        match image.src.resolve(&node.context) {
            Ok(ImageSource::Svg(svg)) => {
                let size = layout.content_box_size();
                let picture = svg.picture(&node.context, size);
                self.pass(drawing(picture.ops(), Affine::IDENTITY, size.width * size.height));
            }
            Ok(bitmap) => {
                let (width, height) = bitmap.dimensions();
                self.pass(decoding(width * height));
            }
            Err(_) => {}
        }
    }
}

fn decoding(pixels: f32) -> Effort {
    Effort {
        time: 10.0 * pixels,
        memory: pixels,
    }
}

/// What a list of filters takes to fill `canvas`. Each works on what it writes, as far as the next ones read it.
/// Without `content`, everything that is read has to be filled first.
fn filtered(filters: &[Filter], content: Option<SceneBounds>, canvas: SceneBounds, sizing: &SizingContext, scale: Point<f32>) -> Effort {
    let map = |filter: &Filter, bounds, direction| filter.map_bounds(bounds, sizing, scale, canvas, direction);
    let mut read = canvas;
    let mut reads: Vec<_> = filters
        .iter()
        .rev()
        .map(|filter| {
            read = map(filter, read, MapDirection::Reverse);
            read
        })
        .collect();
    reads.reverse();

    let mut image = content.map_or(read, |content| overlap(content, read));
    let size = area(image).min(MAX_BUFFER);
    let mut effort = Effort {
        time: if content.is_some() { 0.0 } else { 15.0 * size },
        memory: 3.0 * size,
    };
    for (filter, read) in filters.iter().zip(reads) {
        image = overlap(map(filter, image, MapDirection::Forward), read);
        let size = area(image).min(MAX_BUFFER);
        effort.time += 5.0 * size;
        effort.memory = effort.memory.max(3.0 * size);
    }
    effort
}

/// A part of an SVG that is drawn on its own, and then put onto what is below.
struct Layer {
    transform: Affine,
    pixels: f32,
    memory: f32,
}

/// What the instructions of an SVG take on a canvas of so many pixels.
fn drawing(ops: &[SvgOp], transform: Affine, canvas: f32) -> Effort {
    let canvas = canvas.min(MAX_BUFFER);
    let mut effort = Effort {
        time: canvas,
        memory: canvas,
    };
    let mut memory = canvas;
    let mut layers = vec![Layer {
        transform,
        pixels: canvas,
        memory: 0.0,
    }];
    for op in ops {
        // The rest cannot make it bearable again, and a file may use a large picture thousands of times.
        if !effort.is_bearable() {
            break;
        }
        effort.time += 4000.0;
        let Some(&Layer { transform, pixels, .. }) = layers.last() else {
            break;
        };
        let mut layer = Layer {
            transform,
            pixels,
            memory: 0.0,
        };
        match op {
            SvgOp::Pop => {
                memory -= layers.pop().map_or(0.0, |layer| layer.memory);
                continue;
            }
            SvgOp::Draw { path, fill, stroke, .. } => {
                let shape = Shape::new(path, transform);
                if let Some(fill) = fill {
                    effort.time += 10.0 * shape.height;
                    effort.paint(&fill.paint, shape.area(0.0).min(pixels), transform, memory);
                }
                if let Some(stroke) = stroke {
                    effort.time += shape.stroke_time(stroke, transform);
                    let width = stroke.width * stroke.miter_limit.max(1.0) * transform.uniform_scale();
                    effort.paint(&stroke.paint, shape.area(width).min(pixels), transform, memory);
                }
                continue;
            }
            SvgOp::Image { data, .. } => {
                let image = decoding(pixels_of(data));
                effort.time += image.time + 10.0 * pixels;
                effort.memory = effort.memory.max(memory + image.memory);
                continue;
            }
            SvgOp::PushTransform(inner) => layer.transform = transform * *inner,
            SvgOp::PushClip { path, .. } => {
                effort.time += 10.0 * Shape::new(path, transform).height + 2.0 * pixels;
                layer.memory = 2.0 * pixels;
            }
            SvgOp::PushOpacity { bounds, .. } | SvgOp::PushBlend { bounds, .. } | SvgOp::PushIsolation { bounds } => {
                let covered = bounds.map_or(pixels, |bounds| device_area(bounds, transform).min(pixels));
                effort.time += 5.0 * covered;
                layer.memory = covered;
            }
            SvgOp::PushMask { ops, .. } => {
                let mask = drawing(ops, transform, pixels);
                effort.time += mask.time + 10.0 * pixels;
                effort.memory = effort.memory.max(memory + mask.memory + pixels);
                layer.memory = 2.0 * pixels;
            }
            SvgOp::PushFilter(filters) => {
                let region = filters.region().map_or(pixels, |region| device_area(region, transform));
                layer.pixels = region.min(FILTER_REACH * canvas).max(pixels).min(MAX_BUFFER);
                let filter = svg_filtered(filters, transform, layer.pixels);
                effort.time += filter.time;
                layer.memory = filter.memory;
            }
        }
        memory += layer.memory;
        effort.memory = effort.memory.max(memory);
        layers.push(layer);
    }
    effort
}

impl Effort {
    /// Adds what it takes to color so many pixels of an SVG, next to the memory that is used already.
    fn paint(&mut self, paint: &SvgOpPaint, pixels: f32, transform: Affine, memory: f32) {
        self.time += pixels;
        match paint {
            SvgOpPaint::Color(_) => {}
            SvgOpPaint::Linear { .. } | SvgOpPaint::Radial { .. } => self.time += 4.0 * pixels,
            SvgOpPaint::Pattern {
                ops,
                transform: inner,
                width,
                height,
            } => {
                let Point { x, y } = (transform * *inner).row_scales();
                let tile = drawing(ops, Affine::scale(x, y), (width * x * height * y).abs());
                self.time += 30.0 * pixels + tile.time;
                self.memory = self.memory.max(memory + tile.memory);
            }
        }
    }
}

fn svg_filtered(filters: &SvgFilters, transform: Affine, pixels: f32) -> Effort {
    let primitives = filters.filters().iter().flat_map(|filter| &filter.primitives);
    let mut effort = Effort {
        time: 5.0 * pixels,
        memory: 3.0 * pixels,
    };
    for primitive in primitives {
        effort.memory += pixels;
        effort.time += pixels
            * match &primitive.kind {
                Kind::Turbulence(turbulence) => 10.0 + 10.0 * count(turbulence.num_octaves as usize),
                Kind::ConvolveMatrix(matrix) => 10.0 + count(matrix.kernel.data().len()),
                Kind::Merge { inputs } => 3.0 * count(inputs.len()),
                Kind::DiffuseLighting(_) | Kind::SpecularLighting(_) | Kind::DisplacementMap(_) => 20.0,
                _ => 3.0,
            };
        if let Kind::Image(ops) = &primitive.kind {
            let image = drawing(ops, transform, pixels);
            effort.time += image.time;
            effort.memory += image.memory;
        }
    }
    effort
}

/// The largest size is assumed for a picture that does not tell its own.
#[expect(clippy::cast_precision_loss, reason = "this is an estimate")]
fn pixels_of(image: &SvgImageData) -> f32 {
    let size = match image {
        SvgImageData::Bitmap(bitmap) => Some((bitmap.width(), bitmap.height())),
        SvgImageData::Encoded(file) => picture::size(file),
    };
    size.map_or(MAX_BUFFER, |(width, height)| width as f32 * height as f32)
}

fn device_area(bounds: Rect<f32>, transform: Affine) -> f32 {
    bounds
        .transformed(transform)
        .map_or(f32::MAX, |bounds| bounds.width() * bounds.height())
}

/// The outline of something in an SVG, in pixels.
struct Shape {
    /// The left, top, right and bottom edge.
    bounds: [f32; 4],
    /// How long all lines are together.
    length: f32,
    /// How many rows of pixels all lines cross together.
    height: f32,
    lines: f32,
}

impl Shape {
    /// Curves are never longer than the lines between the points that describe them.
    fn new(path: &[PathCommand], transform: Affine) -> Self {
        let mut shape = Self {
            bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            length: 0.0,
            height: 0.0,
            lines: count(path.len()),
        };
        let mut last = None;
        let mut visit = |point: Point<f32>, is_drawn: bool| {
            let (x, y) = transform.transform_point(point.x, point.y);
            let [left, top, right, bottom] = shape.bounds;
            shape.bounds = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
            if let Some((last_x, last_y)) = last.replace((x, y))
                && is_drawn
            {
                shape.length += f32::hypot(x - last_x, y - last_y);
                shape.height += f32::abs(y - last_y) + 1.0;
            }
        };
        for command in path {
            match *command {
                PathCommand::MoveTo(to) => visit(to, false),
                PathCommand::LineTo(to) => visit(to, true),
                PathCommand::QuadTo(control, to) => [control, to].into_iter().for_each(|point| visit(point, true)),
                PathCommand::CubicTo(first, second, to) => [first, second, to].into_iter().for_each(|point| visit(point, true)),
                PathCommand::Close => {}
            }
        }
        shape
    }

    /// The pixels in the rectangle around it, after it has grown by a margin.
    fn area(&self, margin: f32) -> f32 {
        let [left, top, right, bottom] = self.bounds;
        (right - left + margin).max(0.0) * (bottom - top + margin).max(0.0)
    }

    fn stroke_time(&self, stroke: &SvgStrokeStyle, transform: Affine) -> f32 {
        let dashes = stroke.dash.as_ref().map_or(0.0, |(dashes, _)| {
            let period = dashes.iter().sum::<f32>() * transform.uniform_scale();
            // A division by zero means that there is no limit but this one.
            (self.length * count(dashes.len()) / period).min(MAX_DASHES)
        });
        20.0 * self.height + 100.0 * self.lines + 1000.0 * dashes
    }
}

#[cfg(test)]
mod tests {
    use base64::prelude::*;
    use image::ImageFormat;

    use super::*;
    use crate::badge::{icon, svg};

    const SIDE: u32 = 1_200;

    /// Decides how a picture is drawn, if at all.
    fn turn(node: Node) -> Option<Turn> {
        let (fonts, _) = painter::local_font(painter::LATIN, 400).unwrap();
        let effort = Effort::of(node, SIDE, SIDE, 1, &fonts).unwrap();
        effort.is_bearable().then(|| effort.turn())
    }

    #[test]
    fn counts_every_style() {
        let gradients = |count| vec!["linear-gradient(red, blue)"; count].join(", ");
        let shadows = |count| vec!["0 0 9px red"; count].join(", ");
        for (style, expected) in [
            ("color: red".to_owned(), Some(Turn::Shared)),
            (format!("background-image: {}", gradients(1)), Some(Turn::Shared)),
            (format!("background-image: {}", gradients(4)), Some(Turn::Alone)),
            (format!("background-image: {}", gradients(40)), None),
            (format!("mask-image: {}", gradients(1)), Some(Turn::Alone)),
            (format!("mask-image: {}", gradients(40)), None),
            ("opacity: 0.5".to_owned(), Some(Turn::Alone)),
            ("filter: blur(9px)".to_owned(), Some(Turn::Alone)),
            ("filter: blur(500px) blur(500px)".to_owned(), None),
            ("backdrop-filter: blur(9px)".to_owned(), Some(Turn::Alone)),
            (format!("box-shadow: {}", shadows(1)), Some(Turn::Shared)),
            (format!("box-shadow: {}", shadows(8)), Some(Turn::Alone)),
            (format!("text-shadow: {}", shadows(8)), Some(Turn::Alone)),
        ] {
            let declarations = format!("width: 100%; height: 100%; {style}");
            let node = Node::text("a").with_style(painter::style(&declarations));
            assert_eq!(turn(node), expected, "{style}");
        }
    }

    #[test]
    fn counts_the_pixels_of_an_icon() {
        for (side, expected) in [(100, Turn::Shared), (2_200, Turn::Alone)] {
            let icon = icon::tests::encoded(ImageFormat::Png, side, side);
            assert_eq!(turn(icon::node(&icon, 32)), Some(expected), "{side}");
        }
    }

    #[test]
    fn stops_when_it_is_too_much() {
        let png = BASE64_STANDARD.encode(icon::tests::encoded(ImageFormat::Png, 1_000, 1_000));
        let picture = format!(r#"<image id="a" width="9" height="9" href="data:image/png;base64,{png}"/>"#);
        let file = svg::tests::svg(&(picture + &r##"<use href="#a"/>"##.repeat(1_000)));
        let (fonts, _) = painter::local_font(painter::LATIN, 400).unwrap();
        let effort = Effort::of(icon::node(file.as_bytes(), 64), 64, 64, 1, &fonts).unwrap();
        assert!(!effort.is_bearable());
        assert!(effort.time < 2.0 * Effort::MAX.time, "{effort:?}");
    }

    #[test]
    fn counts_every_part_of_an_svg() {
        const SHAPE: &str = r#"<path d="M0 0h9v9"/>"#;
        const DOT: &str = r#"<path d="M0 0h.1v.1"/>"#;
        let png = BASE64_STANDARD.encode(icon::tests::encoded(ImageFormat::Png, 9, 9));
        let part = |name: &str, extra: &str, inside: &str| format!(r#"<{name} id="a" {extra}>{inside}</{name}>"#);
        let wide = r#"x="-200%" y="-200%" width="500%" height="500%""#;
        let blur = r#"<feGaussianBlur stdDeviation="1"/>"#;
        for (what, inside, expected) in [
            ("shape", SHAPE.to_owned(), Some(Turn::Shared)),
            ("shapes", SHAPE.repeat(60), Some(Turn::Alone)),
            ("shapes", SHAPE.repeat(600), None),
            (
                "gradients",
                part("linearGradient", "", "<stop/><stop/>") + &r#"<path d="M0 0h9v9" fill="url(#a)"/>"#.repeat(10),
                Some(Turn::Alone),
            ),
            (
                "masks",
                part("mask", "", DOT) + &format!(r#"<g mask="url(#a)">{DOT}</g>"#).repeat(4),
                Some(Turn::Alone),
            ),
            (
                "masks",
                part("mask", "", DOT) + &format!(r#"<g mask="url(#a)">{DOT}</g>"#).repeat(50),
                None,
            ),
            (
                "clips",
                part("clipPath", "", r#"<circle r="4"/>"#) + &format!(r#"<g clip-path="url(#a)">{DOT}</g>"#).repeat(20),
                Some(Turn::Alone),
            ),
            (
                "opacity",
                r#"<g opacity=".5">"#.repeat(4) + &SHAPE.repeat(2) + &"</g>".repeat(4),
                Some(Turn::Alone),
            ),
            (
                "filter",
                part("filter", "", blur) + &format!(r#"<g filter="url(#a)">{SHAPE}</g>"#),
                Some(Turn::Alone),
            ),
            (
                "wide filter",
                part("filter", wide, blur) + &format!(r#"<g filter="url(#a)">{SHAPE}</g>"#),
                None,
            ),
            (
                "pattern",
                part("pattern", r#"width="1" height="1""#, DOT) + &r#"<path d="M0 0h9v9H0" fill="url(#a)"/>"#.repeat(2),
                Some(Turn::Alone),
            ),
            (
                "pictures",
                format!(r#"<image width="9" height="9" href="data:image/png;base64,{png}"/>"#).repeat(4),
                Some(Turn::Alone),
            ),
            (
                "lines",
                r#"<path stroke="red" stroke-width=".01" fill="none" d="M0 0V9"/>"#.repeat(2_000),
                Some(Turn::Alone),
            ),
            (
                "dashes",
                r#"<path stroke="red" stroke-width=".01" stroke-dasharray=".0001" fill="none" d="M0 0V9"/>"#.to_owned(),
                Some(Turn::Alone),
            ),
        ] {
            assert_eq!(
                turn(icon::node(svg::tests::svg(&inside).as_bytes(), SIDE)),
                expected,
                "{what} {inside:.200}"
            );
        }
    }
}
