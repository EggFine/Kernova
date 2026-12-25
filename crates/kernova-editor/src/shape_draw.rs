//! Drawing the shapes, pictures and text that presentations and workbooks
//! share, for any surface: a window, a PDF's page or a picture.
//!
//! [`ShapePainter`] draws a shape's fill and outline as `kernova-drawing`
//! does, a picture with its crop, and a shape's text as
//! [`crate::text_box`] lays it out, each in its frame, turned and mirrored
//! as that says. What the text leaves unset comes from its
//! [`TextDefaults`], which each kind of file has its own of.
//!
//! What it draws goes to a [`ShapeCanvas`], in points, with y going down.

use crate::fonts::FontBook;
use crate::text_box::{BoxParagraph, BoxRun, BoxSpacing, BoxStyle, TextBox, layout_text_box};
use gpui_kit::WindowTextSystem;
use kernova_drawing::canvas::{Bitmap, Canvas};
use kernova_drawing::geometry::Drawn;
use kernova_drawing::style::{self, ShapeStyle};
use kernova_drawing::{
    Affine, PictureCache, Pictures, Rect, Scene, draw_form, draw_picture, draw_shape,
};
use kernova_slides::{
    Alignment, Bullet, Color, Crop, Fill, Frame, Geometry, ImageData, ImageId, Palette, Picture,
    PictureId, RunFormat, Spacing, TextBody, TextParagraph, ThemeFonts, VerticalAlign,
    VerticalAnchor, image_of, picture_fill,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A text body's insets, PowerPoint's defaults: 0.1 inch at the sides and
/// 0.05 inch above and below.
pub(crate) const INSET_X: f32 = 7.2;
pub(crate) const INSET_Y: f32 = 3.6;

/// A length in EMU, in points.
pub(crate) fn emu(value: i64) -> f32 {
    style::points(value)
}

/// The pictures a file keeps for its shapes.
pub(crate) type Images = BTreeMap<ImageId, ImageData>;

/// Where shapes are drawn: a canvas for the shapes themselves, and what
/// they have besides, their pictures and their text.
pub(crate) trait ShapeCanvas {
    /// Where shapes, backgrounds and tables are drawn, and what is pushed
    /// for all of it.
    fn canvas(&mut self) -> &mut dyn Canvas;

    /// How many times larger than its size in points text is laid out for
    /// this canvas: 1 for a PDF, which scales it itself; the screen lays it
    /// out at the size it is shown.
    fn text_scale(&self) -> f32 {
        1.0
    }

    /// Draws a picture whose whole is `whole`, of which only `(0, 0) ..
    /// shown` shows when `clipped`, as a cropped picture.
    fn picture(&mut self, image: ImageId, shown: (f32, f32), whole: Rect, clipped: bool);

    /// A picture's dots, to fill something with: `None` where they cannot
    /// be read, or not yet.
    fn dots(&mut self, image: ImageId) -> Option<Arc<Bitmap>>;

    /// Draws laid out text with its box's top left corner at `(x, y)`. The
    /// text was laid out [`ShapeCanvas::text_scale`] times larger.
    fn text(&mut self, text: &TextBox, x: f32, y: f32);
}

/// Where a shape is, for `kernova-drawing`.
pub(crate) fn place(frame: &Frame) -> kernova_drawing::Frame {
    kernova_drawing::Frame {
        x: frame.x,
        y: frame.y,
        width: frame.width,
        height: frame.height,
        rotation: frame.rotation,
        flip_h: frame.flip_h,
        flip_v: frame.flip_v,
    }
}

/// What a freeform, or a shape's preset with its adjustments, draws at a
/// size; a preset Kernova does not know is drawn as its rectangle.
pub(crate) fn drawn(geometry: &Geometry, size: (f32, f32)) -> Drawn {
    draw_form(
        &geometry.preset,
        &geometry.adjustments,
        geometry.custom.as_ref(),
        size,
    )
}

/// How a shape looks, for `kernova-drawing`.
pub(crate) fn shape_style(geometry: &Geometry) -> ShapeStyle {
    ShapeStyle {
        fill: geometry.fill.clone(),
        outline: geometry.outline.clone(),
        effects: geometry.effects.clone(),
        ..ShapeStyle::default()
    }
}

/// The pictures that fill something, read before it is drawn.
#[derive(Default)]
pub(crate) struct Loaded(HashMap<PictureId, (Arc<Bitmap>, (f32, f32))>);

impl Loaded {
    /// The pictures of `fills`, which a canvas reads its own way.
    pub(crate) fn of<'a>(
        images: &Images,
        canvas: &mut impl ShapeCanvas,
        fills: impl IntoIterator<Item = &'a Fill>,
    ) -> Self {
        let mut loaded = Loaded::default();
        for (picture, image) in fills
            .into_iter()
            .filter_map(|fill| Some((fill.picture()?, image_of(fill)?)))
        {
            let Some(data) = images.get(&image) else {
                continue;
            };
            if let Some(bitmap) = canvas.dots(image) {
                loaded.0.insert(picture, (bitmap, data.natural_size()));
            }
        }
        loaded
    }
}

impl Pictures for Loaded {
    fn picture(&self, picture: PictureId) -> Option<Arc<Bitmap>> {
        self.0.get(&picture).map(|(bitmap, _)| bitmap.clone())
    }

    fn size(&self, picture: PictureId) -> Option<(f32, f32)> {
        self.0.get(&picture).map(|(_, size)| *size)
    }
}

/// Laid out text, and where it goes: the box's top left corner at `(x, y)`
/// in the coordinates `transform` makes.
pub(crate) struct PlacedText {
    pub(crate) laid: TextBox,
    pub(crate) transform: Affine,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// Draws text where it was laid out to go.
pub(crate) fn draw_text(canvas: &mut impl ShapeCanvas, text: &PlacedText) {
    canvas.canvas().push_transform(text.transform);
    canvas.text(&text.laid, text.x, text.y);
    canvas.canvas().pop();
}

/// Draws the shapes, pictures and text of a file on a [`ShapeCanvas`].
pub(crate) struct ShapePainter<'a> {
    pub(crate) images: &'a Images,
    /// What the file's theme makes of the colours that follow it.
    pub(crate) palette: Palette,
    pub(crate) fonts: &'a FontBook,
    pub(crate) text_system: &'a WindowTextSystem,
    /// Keeps the pictures made of shapes from one drawing to the next.
    pub(crate) kept: Option<&'a PictureCache>,
}

impl ShapePainter<'_> {
    /// Draws a shape in its frame, without its text.
    pub(crate) fn shape(
        &self,
        canvas: &mut impl ShapeCanvas,
        geometry: &Geometry,
        frame: &kernova_drawing::Frame,
    ) {
        let look = drawn(geometry, frame.size());
        let scene = Scene {
            palette: &self.palette,
            pictures: &Loaded::of(self.images, canvas, geometry.fills()),
            kept: self.kept,
        };
        draw_shape(
            canvas.canvas(),
            &look,
            frame.size(),
            frame.transform(),
            &shape_style(geometry),
            &scene,
        );
    }

    /// Draws a picture in its frame, what its crop leaves of it, looking as
    /// it is set to.
    pub(crate) fn picture(
        &self,
        canvas: &mut impl ShapeCanvas,
        picture: &Picture,
        frame: &kernova_drawing::Frame,
    ) {
        if !self.images.contains_key(&picture.image) {
            return;
        }
        let size = frame.size();
        if !picture.look.is_plain() {
            let itself = Fill::from(picture_fill(picture.image));
            let fills = picture.look.fills().chain([&itself]);
            let scene = Scene {
                palette: &self.palette,
                pictures: &Loaded::of(self.images, canvas, fills),
                kept: self.kept,
            };
            let shown = (PictureId(picture.image.0), picture.crop.into());
            let place = frame.transform();
            draw_picture(canvas.canvas(), shown, &picture.look, size, place, &scene);
            return;
        }
        let Crop {
            left,
            top,
            right,
            bottom,
        } = picture.crop;
        let (left, top) = (left as f32, top as f32);
        let shown_x = (1.0 - left - right as f32).max(0.001);
        let shown_y = (1.0 - top - bottom as f32).max(0.001);
        let (width, height) = (size.0 / shown_x, size.1 / shown_y);
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return;
        }
        canvas.canvas().push_transform(frame.transform());
        canvas.picture(
            picture.image,
            size,
            Rect::new(-left * width, -top * height, width, height),
            !picture.crop.is_none(),
        );
        canvas.canvas().pop();
    }

    /// A shape's text laid out for a canvas whose
    /// [`ShapeCanvas::text_scale`] is `scale`, and where it goes; shrunk to
    /// fit when `shrink` and it overflows. Slide-number fields show
    /// `number`.
    pub(crate) fn shape_text(
        &self,
        scale: f32,
        geometry: &Geometry,
        frame: &kernova_drawing::Frame,
        defaults: &TextDefaults,
        number: usize,
        shrink: bool,
    ) -> PlacedText {
        let area = drawn(geometry, frame.size()).text;
        self.place_text(
            &geometry.text,
            defaults,
            frame.text_transform(),
            (
                area.x + INSET_X,
                area.y + INSET_Y,
                area.width - 2.0 * INSET_X,
                area.height - 2.0 * INSET_Y,
            ),
            number,
            scale,
            shrink,
        )
    }

    /// Lays out a text body in `(x, y, width, height)` of a shape, placed
    /// by `transform`, `scale` times larger; shrunk to fit when `shrink`
    /// and it overflows.
    #[allow(clippy::too_many_arguments)]
    fn place_text(
        &self,
        text: &TextBody,
        defaults: &TextDefaults,
        transform: Affine,
        (x, y, width, height): (f32, f32, f32, f32),
        number: usize,
        scale: f32,
        shrink: bool,
    ) -> PlacedText {
        let mut laid = self.layout(text, defaults, width, number, scale, 1.0);
        if shrink && laid.height / scale > height + 0.01 {
            for factor in SHRINK_STEPS {
                laid = self.layout(text, defaults, width, number, scale, factor);
                if laid.height / scale <= height + 0.01 {
                    break;
                }
            }
        }
        let laid_height = laid.height / scale;
        let anchor = text.anchor.unwrap_or(defaults.anchor);
        let offset = match anchor {
            VerticalAnchor::Top => 0.0,
            VerticalAnchor::Middle => (height - laid_height) / 2.0,
            VerticalAnchor::Bottom => height - laid_height,
        };
        PlacedText {
            laid,
            transform,
            x,
            y: y + offset,
        }
    }

    /// Lays out a text body `width` points wide, `scale` times larger, its
    /// text `shrink` times its size.
    pub(crate) fn layout(
        &self,
        text: &TextBody,
        defaults: &TextDefaults,
        width: f32,
        number: usize,
        scale: f32,
        shrink: f32,
    ) -> TextBox {
        let mut paragraphs = box_paragraphs(text, defaults, number);
        if scale * shrink != 1.0 {
            for paragraph in &mut paragraphs {
                scale_paragraph(paragraph, scale * shrink);
            }
        }
        layout_text_box(
            &paragraphs,
            (width * scale).max(1.0),
            text.wrap,
            self.fonts,
            self.text_system,
        )
    }
}

/// How far an overflowing placeholder's text is shrunk, step by step.
const SHRINK_STEPS: [f32; 7] = [0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3];

/// A paragraph made `scale` times larger: its fonts, margins and spacing.
fn scale_paragraph(paragraph: &mut BoxParagraph, scale: f32) {
    for run in &mut paragraph.runs {
        run.style.size *= scale;
    }
    if let Some(bullet) = &mut paragraph.bullet {
        bullet.style.size *= scale;
    }
    paragraph.end_style.size *= scale;
    paragraph.margin_left *= scale;
    paragraph.indent *= scale;
    paragraph.space_before *= scale;
    paragraph.space_after *= scale;
    paragraph.tab_interval *= scale;
    if let BoxSpacing::Points(points) = &mut paragraph.line_spacing {
        *points *= scale;
    }
}

/// What a text body's paragraphs and runs leave unset: a slide's shapes
/// have it from the slide master, by the kind of shape the text is in, and
/// a sheet's from the workbook's theme.
#[derive(Clone, Debug)]
pub(crate) struct TextDefaults {
    /// The font size of each level.
    pub(crate) sizes: [f32; 9],
    /// Level 0 of a title slide's subtitle, or of a section header's
    /// text, which has no bullet and a size of its own.
    pub(crate) first_level: Option<f32>,
    pub(crate) alignment: Alignment,
    pub(crate) anchor: VerticalAnchor,
    /// The theme's heading fonts, rather than its body fonts.
    pub(crate) heading_fonts: bool,
    /// Body text: the master's bullets and their hanging indents.
    pub(crate) body: bool,
    pub(crate) line_spacing: Spacing,
    pub(crate) color: Color,
    pub(crate) bold: bool,
    /// The theme's fonts and its link colour.
    pub(crate) fonts: ThemeFonts,
    pub(crate) link: Color,
}

impl TextDefaults {
    fn size(&self, level: u8) -> f32 {
        match (level, self.first_level) {
            (0, Some(size)) => size,
            _ => self.sizes[usize::from(level.min(8))],
        }
    }

    /// Whether the master gives paragraphs of `level` a bullet.
    fn bulleted(&self, level: u8) -> bool {
        self.body && !(level == 0 && self.first_level.is_some())
    }
}

/// A run's formatting, with what it leaves unset from the defaults.
pub(crate) fn box_style(format: &RunFormat, defaults: &TextDefaults, level: u8) -> BoxStyle {
    let fonts = if defaults.heading_fonts {
        &defaults.fonts.heading
    } else {
        &defaults.fonts.body
    };
    let (latin, east_asian) = (fonts.latin.as_str(), fonts.east_asian.as_str());
    // Text may name one of the theme's fonts.
    let named = |font: &Option<String>, usual: &str| {
        let font = font.as_deref().map(|font| defaults.fonts.resolve(font));
        Some(font.unwrap_or(usual).to_owned())
    };
    let link = format.link.is_some();
    BoxStyle {
        size: format.size.unwrap_or_else(|| defaults.size(level)),
        font: named(&format.font, latin),
        font_east_asian: named(&format.font_east_asian, east_asian),
        bold: format.bold.unwrap_or(defaults.bold),
        italic: format.italic.unwrap_or(false),
        underline: format.underline.unwrap_or(link),
        strike: format.strike.unwrap_or(false),
        color: format
            .color
            .unwrap_or(if link { defaults.link } else { defaults.color }),
        opacity: format
            .color
            .map_or(1.0, |color| color.alpha().fraction() as f32),
        vertical_align: format.vertical_align.unwrap_or(VerticalAlign::Baseline),
    }
}

/// A text body's paragraphs, ready to lay out: their defaults filled in,
/// bullets and numbers made, and slide-number fields showing `number`.
fn box_paragraphs(text: &TextBody, defaults: &TextDefaults, number: usize) -> Vec<BoxParagraph> {
    let mut numbering = Numbering::default();
    text.paragraphs
        .iter()
        .map(|paragraph| box_paragraph(paragraph, defaults, number, &mut numbering))
        .collect()
}

fn box_paragraph(
    paragraph: &TextParagraph,
    defaults: &TextDefaults,
    number: usize,
    numbering: &mut Numbering,
) -> BoxParagraph {
    let level = paragraph.level.min(8);
    let end_style = box_style(
        &paragraph
            .runs
            .last()
            .map(|run| run.format.clone())
            .unwrap_or_default(),
        defaults,
        level,
    );
    let runs: Vec<BoxRun> = paragraph
        .runs
        .iter()
        .map(|run| BoxRun {
            text: match run.field.as_deref() {
                Some("slidenum") => number.to_string(),
                _ => run.text.clone(),
            },
            style: box_style(&run.format, defaults, level),
        })
        .collect();

    // The bullet: the paragraph's own, or the master's for body text.
    let bullet = match &paragraph.bullet {
        Some(bullet) => Some(bullet.clone()),
        None if defaults.bulleted(level) => Some(Bullet::Char {
            char: "•".into(),
            font: Some("Arial".into()),
        }),
        None => None,
    };
    let marker = match &bullet {
        Some(Bullet::Char { char, font }) => {
            numbering.interrupt(level);
            Some((symbol_bullet(char, font.as_deref()), font.clone()))
        }
        Some(Bullet::Numbered { scheme, start }) => {
            let n = numbering.next(level, scheme, *start);
            Some((number_label(scheme, n), None))
        }
        Some(Bullet::None) | None => {
            numbering.interrupt(level);
            None
        }
    };
    let bullet = marker.map(|(text, font)| {
        let first = runs.first().map_or(&end_style, |run| &run.style);
        BoxRun {
            text,
            style: BoxStyle {
                font: font
                    .filter(|font| !is_symbol_font(font))
                    .or(first.font.clone()),
                underline: false,
                strike: false,
                vertical_align: VerticalAlign::Baseline,
                ..first.clone()
            },
        }
    });

    // Margins, in EMU, as the master or the PPTX export give them.
    let level_margin = i64::from(level) * 457_200;
    let (margin, indent) = match (&paragraph.bullet, defaults.body) {
        (Some(Bullet::None), true) => (level_margin, 0),
        (_, true) if defaults.bulleted(level) || bullet.is_some() => {
            (228_600 + level_margin, -228_600)
        }
        (_, true) => (level_margin, 0),
        (Some(Bullet::Char { .. } | Bullet::Numbered { .. }), false) => {
            (285_750 + level_margin, -285_750)
        }
        (_, false) => (level_margin, 0),
    };

    let size = runs.first().map_or(end_style.size, |run| run.style.size);
    let spacing = |spacing: Option<Spacing>, default: f32| match spacing {
        // Space before and after in lines is a multiple of 1.2 times the
        // font size, a single line.
        Some(Spacing::Lines(lines)) => lines * size * 1.2,
        Some(Spacing::Points(points)) => points,
        None => default,
    };
    let before = if defaults.body {
        if level == 0 { 10.0 } else { 5.0 }
    } else {
        0.0
    };
    BoxParagraph {
        runs,
        alignment: paragraph.alignment.unwrap_or(defaults.alignment),
        margin_left: emu(margin),
        indent: emu(indent),
        bullet,
        line_spacing: match paragraph.line_spacing.unwrap_or(defaults.line_spacing) {
            Spacing::Lines(lines) => BoxSpacing::Lines(lines),
            Spacing::Points(points) => BoxSpacing::Points(points),
        },
        space_before: spacing(paragraph.space_before, before),
        space_after: spacing(paragraph.space_after, 0.0),
        end_style,
        ..BoxParagraph::default()
    }
}

/// Where each level's numbered list has got to.
#[derive(Default)]
struct Numbering {
    levels: [Option<(String, u32)>; 9],
}

impl Numbering {
    /// The number of the next numbered paragraph at `level`: one more than
    /// the last at that level in the same scheme, or `start`.
    fn next(&mut self, level: u8, scheme: &str, start: u32) -> u32 {
        let level = usize::from(level.min(8));
        for deeper in &mut self.levels[level + 1..] {
            *deeper = None;
        }
        let n = match &self.levels[level] {
            Some((last, n)) if last == scheme => n.saturating_add(1),
            _ => start,
        };
        self.levels[level] = Some((scheme.to_owned(), n));
        n
    }

    /// A paragraph at `level` without a number ends that level's list and
    /// those below it.
    fn interrupt(&mut self, level: u8) {
        for entry in &mut self.levels[usize::from(level.min(8))..] {
            *entry = None;
        }
    }
}

fn is_symbol_font(font: &str) -> bool {
    let font = font.to_ascii_lowercase();
    font.starts_with("wingdings") || font == "symbol" || font.starts_with("webdings")
}

/// A bullet character as Unicode: bullets in Wingdings and Symbol are
/// letters standing for the shapes those fonts draw.
fn symbol_bullet(char: &str, font: Option<&str>) -> String {
    let Some(font) = font.filter(|font| is_symbol_font(font)) else {
        return char.to_owned();
    };
    let wingdings = !font.eq_ignore_ascii_case("symbol");
    char.chars()
        .map(|ch| {
            // Symbol fonts' private-use code points, U+F020 to U+F0FF.
            let code = match ch as u32 {
                code @ 0xF020..=0xF0FF => code - 0xF000,
                code => code,
            };
            match (wingdings, code) {
                (true, 0x6C) => '●',
                (true, 0x6E) => '■',
                (true, 0x71) => '❑',
                (true, 0x75) => '◆',
                (true, 0x76) => '❖',
                (true, 0xA7) => '▪',
                (true, 0xD8) => '➢',
                (true, 0xFC) => '✓',
                (true, 0xFB) => '✗',
                (true, 0xE0) => '→',
                (false, 0xB7) => '•',
                (false, 0x2D) => '−',
                _ => '•',
            }
        })
        .collect()
}

/// The label of item `n` in a numbering scheme.
fn number_label(scheme: &str, n: u32) -> String {
    let n = n.max(1);
    let alpha = |upper: bool| {
        let mut n = n;
        let mut label = String::new();
        while n > 0 {
            let digit = ((n - 1) % 26) as u8;
            label.insert(0, char::from(if upper { b'A' } else { b'a' } + digit));
            n = (n - 1) / 26;
        }
        label
    };
    let roman = |upper: bool| {
        let mut n = n.min(3999);
        let mut label = String::new();
        for (value, symbol) in [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ] {
            while n >= value {
                label.push_str(symbol);
                n -= value;
            }
        }
        if upper { label.to_uppercase() } else { label }
    };
    let full_width = || {
        n.to_string()
            .chars()
            .map(|digit| char::from_u32(digit as u32 - '0' as u32 + 0xFF10).unwrap_or(digit))
            .collect::<String>()
    };
    let circled = |base: u32| {
        if (1..=20).contains(&n) {
            char::from_u32(base + n - 1).map_or_else(|| n.to_string(), String::from)
        } else {
            n.to_string()
        }
    };
    match scheme {
        "arabicPeriod" => format!("{n}."),
        "arabicParenR" => format!("{n})"),
        "arabicParenBoth" => format!("({n})"),
        "arabicPlain" => n.to_string(),
        "arabic1Minus" => format!("{n}-"),
        "arabic2Minus" => format!("-{n}-"),
        "alphaLcPeriod" => format!("{}.", alpha(false)),
        "alphaUcPeriod" => format!("{}.", alpha(true)),
        "alphaLcParenR" => format!("{})", alpha(false)),
        "alphaUcParenR" => format!("{})", alpha(true)),
        "alphaLcParenBoth" => format!("({})", alpha(false)),
        "alphaUcParenBoth" => format!("({})", alpha(true)),
        "romanLcPeriod" => format!("{}.", roman(false)),
        "romanUcPeriod" => format!("{}.", roman(true)),
        "romanLcParenR" => format!("{})", roman(false)),
        "romanUcParenR" => format!("{})", roman(true)),
        "romanLcParenBoth" => format!("({})", roman(false)),
        "romanUcParenBoth" => format!("({})", roman(true)),
        "circleNumDbPlain" | "circleNumWdWhitePlain" => circled(0x2460),
        "circleNumWdBlackPlain" if n <= 10 => circled(0x2776),
        "arabicDbPeriod" => format!("{}．", full_width()),
        "arabicDbPlain" => full_width(),
        "ea1ChsPeriod" | "ea1ChtPeriod" | "ea1JpnChsDbPeriod" | "ea1JpnKorPeriod" => {
            format!("{}．", chinese_number(n))
        }
        "ea1ChsPlain" | "ea1ChtPlain" | "ea1JpnKorPlain" => chinese_number(n),
        _ => format!("{n}."),
    }
}

/// A number in Chinese numerals, as Chinese lists count: 一, 十一, 二十.
fn chinese_number(n: u32) -> String {
    const DIGITS: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    match n {
        0..=9 => DIGITS[n as usize].to_string(),
        10..=19 => format!(
            "十{}",
            if n > 10 {
                DIGITS[(n - 10) as usize].to_string()
            } else {
                String::new()
            }
        ),
        20..=99 => format!(
            "{}十{}",
            DIGITS[(n / 10) as usize],
            if !n.is_multiple_of(10) {
                DIGITS[(n % 10) as usize].to_string()
            } else {
                String::new()
            }
        ),
        _ => n.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kernova_drawing::canvas::Stroke;
    use kernova_drawing::custom::{CustomGeometry, Freeform};
    use kernova_drawing::style::{Join, LineEndKind};
    use kernova_drawing::{NoPictures, Paint, Path, Rgba};
    use kernova_slides::{Dash, Outline};

    /// What a canvas was asked to draw.
    #[derive(Default)]
    pub(crate) struct Recorder {
        pub(crate) fills: Vec<(Path, Paint)>,
        pub(crate) strokes: Vec<(Path, Stroke)>,
        pub(crate) pictures: Vec<((f32, f32), bool)>,
        pub(crate) places: Vec<Affine>,
    }

    impl Canvas for Recorder {
        fn density(&self) -> f32 {
            1.0
        }
        fn push_transform(&mut self, transform: Affine) {
            self.places.push(transform);
        }
        fn push_clip(&mut self, _: &Path) {}
        fn pop(&mut self) {}
        fn fill(&mut self, path: &Path, paint: &Paint) {
            self.fills.push((path.clone(), paint.clone()));
        }
        fn letters(&mut self, _: &Path, _: &Paint) {}
        fn stroke(&mut self, path: &Path, stroke: &Stroke, _: &Paint) {
            self.strokes.push((path.clone(), stroke.clone()));
        }
        fn text(&mut self, _: &str, _: &kernova_drawing::canvas::Font, _: Rgba, _: f32, _: f32) {}
    }

    impl ShapeCanvas for Recorder {
        fn canvas(&mut self) -> &mut dyn Canvas {
            self
        }
        fn picture(&mut self, _: ImageId, shown: (f32, f32), _: Rect, clipped: bool) {
            self.pictures.push((shown, clipped));
        }
        fn dots(&mut self, _: ImageId) -> Option<Arc<Bitmap>> {
            None
        }
        fn text(&mut self, _: &TextBox, _: f32, _: f32) {}
    }

    #[test]
    fn numbers_in_each_scheme() {
        assert_eq!(number_label("arabicPeriod", 3), "3.");
        assert_eq!(number_label("alphaUcParenR", 28), "AB)");
        assert_eq!(number_label("romanLcPeriod", 14), "xiv.");
        assert_eq!(number_label("ea1ChsPeriod", 21), "二十一．");
        assert_eq!(number_label("ea1ChsPlain", 10), "十");
        assert_eq!(number_label("circleNumDbPlain", 2), "②");
        assert_eq!(number_label("arabicDbPeriod", 12), "１２．");
        assert_eq!(number_label("thaiNumPeriod", 4), "4.");
    }

    #[test]
    fn numbered_lists_count_by_level() {
        let mut numbering = Numbering::default();
        assert_eq!(numbering.next(0, "arabicPeriod", 1), 1);
        assert_eq!(numbering.next(1, "alphaLcPeriod", 1), 1);
        assert_eq!(numbering.next(1, "alphaLcPeriod", 1), 2);
        // Back at level 0, the list goes on and level 1 starts again.
        assert_eq!(numbering.next(0, "arabicPeriod", 1), 2);
        assert_eq!(numbering.next(1, "alphaLcPeriod", 1), 1);
        numbering.interrupt(0);
        assert_eq!(numbering.next(0, "arabicPeriod", 5), 5);
    }

    #[test]
    fn symbol_bullets_become_their_shapes() {
        assert_eq!(symbol_bullet("§", Some("Wingdings")), "▪");
        assert_eq!(symbol_bullet("\u{f0d8}", Some("Wingdings")), "➢");
        assert_eq!(symbol_bullet("·", Some("Symbol")), "•");
        assert_eq!(symbol_bullet("–", Some("Arial")), "–");
        assert_eq!(symbol_bullet("■", None), "■");
    }

    /// The one drawing of shapes is `kernova-drawing`'s: a slide only says
    /// what its shapes are.
    #[test]
    fn a_shape_is_drawn_as_its_preset_in_its_frame() {
        let mut outline = Outline::new(Color::rgb(1, 2, 3), 12_700 * 2);
        outline.dash = Dash::Dot;
        outline.tail = LineEndKind::Triangle.into();
        let geometry = Geometry {
            preset: "roundRect".into(),
            fill: Color::rgb(9, 8, 7).into(),
            outline: Some(outline),
            ..Geometry::default()
        };
        let frame = Frame {
            flip_h: true,
            ..Frame::new(12_700 * 5, 0, 12_700 * 60, 12_700 * 30)
        };
        let placed = place(&frame);
        assert_eq!(placed.transform().0, [-1.0, 0.0, 0.0, 1.0, 65.0, 0.0]);
        // Its text is not mirrored.
        assert_eq!(placed.text_transform().0, [1.0, 0.0, 0.0, 1.0, 5.0, 0.0]);
        let look = drawn(&geometry, placed.size());
        let mut canvas = Recorder::default();
        let scene = Scene {
            palette: &Palette::default(),
            pictures: &NoPictures,
            kept: None,
        };
        let style = shape_style(&geometry);
        let through = placed.transform();
        draw_shape(&mut canvas, &look, placed.size(), through, &style, &scene);
        assert_eq!(canvas.places, [through]);
        assert_eq!(canvas.fills[0].1, Paint::Solid(Rgba::rgb(9, 8, 7)));
        // Dots a line's width long, three apart, and no arrowhead: the line
        // has no ends.
        let (_, stroke) = &canvas.strokes[0];
        assert_eq!(canvas.fills.len(), 1);
        assert_eq!((stroke.width, stroke.join), (2.0, Join::default()));
        assert_eq!(stroke.dashes, [2.0, 6.0]);
    }

    #[test]
    fn a_freeform_is_drawn_as_the_shape_it_was_made_from() {
        let mut geometry = Geometry::default();
        geometry.set_preset("star5");
        let star = drawn(&geometry, (40.0, 20.0));
        let custom = CustomGeometry::from_drawn(&star, 40.0, 20.0);
        geometry.set_custom(Freeform::new(custom).unwrap());
        for (width, height) in [(40.0, 20.0), (80.0, 60.0)] {
            let (look, grown) = (
                drawn(&geometry, (width, height)),
                (width / 40.0, height / 20.0),
            );
            for (x, y) in [(20.0, 2.0), (20.0, 10.0), (3.0, 3.0), (20.0, 19.0)] {
                assert_eq!(
                    look.paths[0].path.contains(x * grown.0, y * grown.1),
                    star.paths[0].path.contains(x, y),
                    "{x} {y}"
                );
            }
        }
    }

    #[test]
    fn a_preset_nobody_knows_is_its_rectangle() {
        let geometry = Geometry {
            preset: "noSuchShape".into(),
            ..Geometry::default()
        };
        let look = drawn(&geometry, (40.0, 20.0));
        let bounds = look.bounds().unwrap();
        assert_eq!((bounds.width, bounds.height), (40.0, 20.0));
        // And every preset a presentation may have is one Kernova draws.
        for name in kernova_slides::PRESET_GEOMETRIES {
            assert!(kernova_drawing::presets::preset(name).is_some(), "{name}");
        }
    }
}
