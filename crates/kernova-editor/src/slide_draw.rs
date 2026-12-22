//! Drawing a slide, for any surface: the PDF a presentation is exported
//! to, or the screen.
//!
//! [`SlidePainter`] draws the slide's background, then its shapes from
//! back to front, turned and mirrored as their frames say: preset
//! geometries (the rectangles, rounded rectangles, ellipses, lines,
//! connectors, triangles and diamonds drawn as themselves, other presets as
//! their rectangle) with their fill and outline, pictures with their crop,
//! and tables as grids of cells. Text is laid out by [`crate::text_box`].
//! Formatting a presentation leaves unset is what Kernova's slide master
//! gives, which is PowerPoint's: titles in 44 point, body text in 28, 24
//! and 20 point by level with round bullets.
//!
//! What it draws goes to a [`Canvas`], in points from the slide's top left
//! corner, with y going down.

use crate::fonts::FontBook;
use crate::text_box::{BoxParagraph, BoxRun, BoxSpacing, BoxStyle, TextBox, layout_text_box};
use gpui_kit::WindowTextSystem;
use kernova_slides::{
    Alignment, BAND_TINT, Background, Bullet, Color, Crop, Dash, Frame, Geometry, Gradient,
    ImageId, LIGHT_BAND_TINT, Layout, LineEnd, Outline, Picture, PlaceholderKind, Presentation,
    RunFormat, Shape, ShapeId, ShapeKind, Slide, Spacing, Table, TextBody, TextParagraph, Theme,
    ThemeFonts, VerticalAlign, VerticalAnchor, tint,
};
use std::collections::HashMap;

/// Points per EMU.
const PT_PER_EMU: f32 = 1.0 / 12_700.0;
/// A text body's insets, PowerPoint's defaults: 0.1 inch at the sides and
/// 0.05 inch above and below.
pub(crate) const INSET_X: f32 = 7.2;
pub(crate) const INSET_Y: f32 = 3.6;
/// The table style "No Style, Table Grid": thin black lines, no fills.
const TABLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

/// A length in EMU, in points.
pub(crate) fn emu(value: i64) -> f32 {
    value as f32 * PT_PER_EMU
}

/// An affine transform `[a, b, c, d, e, f]`: `x' = a x + c y + e`,
/// `y' = b x + d y + f`, in points with y going down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Affine(pub(crate) [f32; 6]);

impl Affine {
    pub(crate) fn translate(x: f32, y: f32) -> Self {
        Affine([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub(crate) fn scale(x: f32, y: f32) -> Self {
        Affine([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Clockwise, as seen on the page.
    pub(crate) fn rotate(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Affine([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// `self` after `other`.
    pub(crate) fn then(self, other: Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [p, q, r, s, t, u] = other.0;
        Affine([
            a * p + c * q,
            b * p + d * q,
            a * r + c * s,
            b * r + d * s,
            a * t + c * u + e,
            b * t + d * u + f,
        ])
    }

    /// Where `(x, y)` goes.
    pub(crate) fn apply(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// How much lengths grow, on average over directions: the square root
    /// of the determinant's size.
    pub(crate) fn uniform_scale(self) -> f32 {
        let [a, b, c, d, _, _] = self.0;
        (a * d - b * c).abs().sqrt()
    }

    /// How far it turns the x axis, in degrees clockwise.
    pub(crate) fn turn_degrees(self) -> f32 {
        let [a, b, ..] = self.0;
        b.atan2(a).to_degrees()
    }

    /// Whether it only moves and scales, keeping the axes and their
    /// directions: no turn, no mirror.
    pub(crate) fn is_upright(self) -> bool {
        let [a, b, c, d, _, _] = self.0;
        b.abs() < 1e-4 && c.abs() < 1e-4 && a > 0.0 && d > 0.0
    }
}

/// A shape's frame in points, and the transforms from its own
/// coordinates, `(0, 0)` to `(width, height)`, to the slide's.
struct Placed {
    width: f32,
    height: f32,
    /// For what the shape draws: turned and mirrored.
    shape: Affine,
    /// For its text, which mirroring does not turn backwards: turned, and
    /// upside down when mirrored top to bottom, as PowerPoint draws it.
    text: Affine,
}

impl Placed {
    fn new(frame: &Frame) -> Self {
        let (width, height) = (emu(frame.width).max(0.0), emu(frame.height).max(0.0));
        let centre = Affine::translate(emu(frame.x) + width / 2.0, emu(frame.y) + height / 2.0);
        let to_corner = Affine::translate(-width / 2.0, -height / 2.0);
        let rotation = if frame.rotation.is_finite() {
            frame.rotation as f32
        } else {
            0.0
        };
        let flip = Affine::scale(
            if frame.flip_h { -1.0 } else { 1.0 },
            if frame.flip_v { -1.0 } else { 1.0 },
        );
        let shape = centre
            .then(Affine::rotate(rotation))
            .then(flip)
            .then(to_corner);
        let text_turn = rotation + if frame.flip_v { 180.0 } else { 0.0 };
        let text = centre.then(Affine::rotate(text_turn)).then(to_corner);
        Placed {
            width,
            height,
            shape,
            text,
        }
    }
}

/// One piece of a [`ShapePath`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Segment {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    /// To the last two numbers, with the first four as control points.
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// An outline to fill or stroke, in a shape's own points.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShapePath {
    pub(crate) segments: Vec<Segment>,
}

/// Builds a [`ShapePath`], as krilla's path builder does.
#[derive(Default)]
pub(crate) struct ShapePathBuilder {
    segments: Vec<Segment>,
}

impl ShapePath {
    pub(crate) fn builder() -> ShapePathBuilder {
        ShapePathBuilder::default()
    }
}

impl ShapePathBuilder {
    pub(crate) fn move_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::MoveTo(x, y));
    }

    pub(crate) fn line_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::LineTo(x, y));
    }

    pub(crate) fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.segments.push(Segment::CubicTo(x1, y1, x2, y2, x, y));
    }

    pub(crate) fn close(&mut self) {
        self.segments.push(Segment::Close);
    }

    pub(crate) fn push(&mut self, segment: Segment) {
        self.segments.push(segment);
    }

    /// The path, or `None` if it draws nothing: no line after its start,
    /// or a number that is not finite.
    pub(crate) fn finish(self) -> Option<ShapePath> {
        let finite = self.segments.iter().all(|segment| match *segment {
            Segment::MoveTo(x, y) | Segment::LineTo(x, y) => x.is_finite() && y.is_finite(),
            Segment::CubicTo(a, b, c, d, e, f) => [a, b, c, d, e, f].iter().all(|n| n.is_finite()),
            Segment::Close => true,
        });
        let draws = self
            .segments
            .iter()
            .any(|segment| matches!(segment, Segment::LineTo(..) | Segment::CubicTo(..)));
        (finite && draws && matches!(self.segments.first(), Some(Segment::MoveTo(..)))).then_some(
            ShapePath {
                segments: self.segments,
            },
        )
    }
}

/// Where a slide is drawn. Lengths are in points, in the coordinates the
/// pushed transforms make.
pub(crate) trait Canvas {
    /// How many times larger than its size in points text is laid out for
    /// this canvas: 1 for a PDF, which scales it itself; the screen lays it
    /// out at the size it is shown.
    fn text_scale(&self) -> f32 {
        1.0
    }

    /// Draws in the coordinates `transform` makes of the present ones,
    /// until the matching [`Canvas::pop_transform`].
    fn push_transform(&mut self, transform: Affine);

    fn pop_transform(&mut self);

    fn fill_path(&mut self, path: &ShapePath, color: Color);

    /// Fills a path with a linear gradient laid across `(width, height)`,
    /// the box the path fills. A canvas that draws no gradients fills it
    /// with the gradient's middle colour.
    fn fill_gradient(&mut self, path: &ShapePath, gradient: &Gradient, size: (f32, f32)) {
        let _ = size;
        self.fill_path(path, gradient.color_at(0.5));
    }

    fn stroke_path(&mut self, path: &ShapePath, outline: &Outline);

    /// Draws a picture whose whole is `(x, y, width, height)`, of which
    /// only `(0, 0) .. shown` shows when `clipped`, as a cropped picture.
    fn picture(
        &mut self,
        image: ImageId,
        shown: (f32, f32),
        whole: (f32, f32, f32, f32),
        clipped: bool,
    );

    /// Draws laid out text with its box's top left corner at `(x, y)`. The
    /// text was laid out [`Canvas::text_scale`] times larger.
    fn text(&mut self, text: &TextBox, x: f32, y: f32);
}

/// Draws slides of a presentation on a [`Canvas`].
pub(crate) struct SlidePainter<'a> {
    pub(crate) presentation: &'a Presentation,
    pub(crate) fonts: &'a FontBook,
    pub(crate) text_system: &'a WindowTextSystem,
    /// Frames to draw shapes in instead of their own: where a drag on
    /// the screen has them for now.
    pub(crate) moved: Option<&'a HashMap<ShapeId, Frame>>,
    /// Whether empty placeholders show their dashed outline and prompt,
    /// such as 单击此处添加标题, as PowerPoint's normal view does; not in a
    /// PDF or a thumbnail.
    pub(crate) prompts: bool,
    /// The shape whose text is being edited: its prompt gives way to the
    /// caret.
    pub(crate) editing: Option<ShapeId>,
}

/// Laid out text, and where it goes: the box's top left corner at `(x, y)`
/// in the coordinates `transform` makes.
pub(crate) struct PlacedText {
    pub(crate) laid: TextBox,
    pub(crate) transform: Affine,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// The most copies of a tiled picture a background draws; a smaller
/// picture is drawn larger, so a tiny one doesn't slow every frame.
const MAX_TILES: f32 = 1024.0;

/// Draws a background over a whole slide `(width, height)` points large: a
/// colour, a gradient, or a picture stretched over it or tiled at its own
/// size from the top left, over the theme's background colour.
pub(crate) fn draw_background(
    presentation: &Presentation,
    canvas: &mut impl Canvas,
    background: &Background,
    (width, height): (f32, f32),
) {
    let Some(path) = rect_path(0.0, 0.0, width, height) else {
        return;
    };
    match background {
        Background::Solid(color) => canvas.fill_path(&path, *color),
        Background::Gradient(gradient) => canvas.fill_gradient(&path, gradient, (width, height)),
        Background::Picture(picture) => {
            canvas.fill_path(&path, presentation.theme().background_color());
            let Some(image) = presentation.image(picture.image) else {
                return;
            };
            if !picture.tile {
                canvas.picture(
                    picture.image,
                    (width, height),
                    (0.0, 0.0, width, height),
                    false,
                );
                return;
            }
            // At its own size, 96 pixels to the inch.
            let (w, h) = if image.width == 0 || image.height == 0 {
                (width, height)
            } else {
                image.natural_size()
            };
            let (mut w, mut h) = (w.max(1.0), h.max(1.0));
            let tiles = (width / w).ceil() * (height / h).ceil();
            if tiles > MAX_TILES {
                let grow = (tiles / MAX_TILES).sqrt();
                w *= grow;
                h *= grow;
            }
            let mut y = 0.0;
            while y < height {
                let mut x = 0.0;
                while x < width {
                    let shown = ((width - x).min(w), (height - y).min(h));
                    canvas.push_transform(Affine::translate(x, y));
                    canvas.picture(picture.image, shown, (0.0, 0.0, w, h), true);
                    canvas.pop_transform();
                    x += w;
                }
                y += h;
            }
        }
    }
}

/// What an empty placeholder prompts for, as Chinese PowerPoint says it.
fn prompt(kind: PlaceholderKind) -> Option<&'static str> {
    use PlaceholderKind::*;
    match kind {
        Title | CenterTitle => Some("单击此处添加标题"),
        Subtitle => Some("单击此处添加副标题"),
        Body | Object => Some("单击此处添加文本"),
        Picture => Some("单击此处添加图片"),
        Table => Some("单击此处添加表格"),
        Chart => Some("单击此处添加图表"),
        Media => Some("单击此处添加媒体"),
        Diagram | ClipArt => Some("单击此处添加对象"),
        Date | Footer | SlideNumber | Header | SlideImage => None,
    }
}

/// Whether PowerPoint shrinks the text of a placeholder of this kind when
/// it overflows (溢出时缩排文字), as its default master has it.
fn shrinks(kind: PlaceholderKind) -> bool {
    use PlaceholderKind::*;
    matches!(kind, Title | CenterTitle | Subtitle | Body | Object)
}

/// How far an overflowing placeholder's text is shrunk, step by step.
const SHRINK_STEPS: [f32; 7] = [0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3];

impl SlidePainter<'_> {
    /// Draws `slide`, whose number is `number`, on a canvas `(width,
    /// height)` points large: the slide's size.
    pub(crate) fn slide(
        &self,
        canvas: &mut impl Canvas,
        slide: &Slide,
        number: usize,
        (width, height): (f32, f32),
    ) {
        let background = self.presentation.background_of(slide);
        draw_background(self.presentation, canvas, &background, (width, height));
        self.shapes(canvas, slide, number);
    }

    /// Draws `slide`'s shapes, from the back to the front, without its
    /// background: as a printed page draws what it adds over its slides.
    pub(crate) fn shapes(&self, canvas: &mut impl Canvas, slide: &Slide, number: usize) {
        for shape in &slide.shapes {
            let moved = self
                .moved
                .and_then(|moved| moved.get(&shape.id))
                .map(|frame| Shape {
                    frame: *frame,
                    ..shape.clone()
                });
            let shape = moved.as_ref().unwrap_or(shape);
            match &shape.kind {
                ShapeKind::Geometry(geometry) => {
                    self.geometry(canvas, slide, shape, geometry, number)
                }
                ShapeKind::Picture(picture) => self.picture(canvas, shape, picture),
                ShapeKind::Table(table) => self.table(canvas, shape, table, number),
            }
        }
    }

    fn geometry(
        &self,
        canvas: &mut impl Canvas,
        slide: &Slide,
        shape: &Shape,
        geometry: &Geometry,
        number: usize,
    ) {
        let placed = Placed::new(&shape.frame);
        let outline = preset_outline(geometry, placed.width, placed.height);
        canvas.push_transform(placed.shape);
        if let Some(path) = &outline.path {
            if let Some(color) = geometry.fill.filter(|_| !outline.open) {
                canvas.fill_path(path, color);
            }
            if let Some(line) = &geometry.outline {
                canvas.stroke_path(path, line);
            }
        }
        if let (Some(line), Some(points)) = (&geometry.outline, &outline.ends) {
            line_ends(canvas, line, points);
        }
        canvas.pop_transform();

        let editing = self.editing == Some(shape.id);
        if geometry.text.is_empty() && !editing {
            if self.prompts
                && let Some(placeholder) = shape.placeholder
            {
                self.prompt(canvas, slide, shape, placeholder.kind, &placed, number);
            }
            return;
        }
        if let Some(text) = self.shape_text(canvas.text_scale(), slide, shape, number) {
            canvas.push_transform(text.transform);
            canvas.text(&text.laid, text.x, text.y);
            canvas.pop_transform();
        }
    }

    /// An empty placeholder: its dashed outline, and its prompt in grey.
    fn prompt(
        &self,
        canvas: &mut impl Canvas,
        slide: &Slide,
        shape: &Shape,
        kind: PlaceholderKind,
        placed: &Placed,
        number: usize,
    ) {
        let grey = Color::rgb(0x8C, 0x8C, 0x8C);
        if let Some(path) = rect_path(0.0, 0.0, placed.width, placed.height) {
            canvas.push_transform(placed.shape);
            let mut dashed = Outline::new(Color::rgb(0xA6, 0xA6, 0xA6), 9_525);
            dashed.dash = Dash::Dash;
            canvas.stroke_path(&path, &dashed);
            canvas.pop_transform();
        }
        let Some(said) = prompt(kind) else {
            return;
        };
        let mut shown = shape.clone();
        if let Some(text) = shown.text_mut() {
            let mut paragraph = text.paragraphs.first().cloned().unwrap_or_default();
            let format = RunFormat {
                color: Some(grey),
                ..paragraph
                    .runs
                    .first()
                    .map(|run| run.format.clone())
                    .unwrap_or_default()
            };
            paragraph.runs = vec![kernova_slides::TextRun {
                format,
                ..kernova_slides::TextRun::new(said)
            }];
            text.paragraphs = vec![paragraph];
        }
        if let Some(text) = self.shape_text(canvas.text_scale(), slide, &shown, number) {
            canvas.push_transform(text.transform);
            canvas.text(&text.laid, text.x, text.y);
            canvas.pop_transform();
        }
    }

    /// A shape's text laid out for a canvas whose [`Canvas::text_scale`]
    /// is `scale`, and where it goes in the slide's coordinates; `None` for
    /// a shape without text of its own (a picture or a table).
    pub(crate) fn shape_text(
        &self,
        scale: f32,
        slide: &Slide,
        shape: &Shape,
        number: usize,
    ) -> Option<PlacedText> {
        let ShapeKind::Geometry(geometry) = &shape.kind else {
            return None;
        };
        let placed = Placed::new(&shape.frame);
        let outline = preset_outline(geometry, placed.width, placed.height);
        let defaults = TextDefaults::for_shape(self.presentation.theme(), slide, shape);
        let (x, y, width, height) = outline.text_rect;
        let shrink = shape.placeholder.is_some_and(|p| shrinks(p.kind));
        Some(self.place_text(
            &geometry.text,
            &defaults,
            placed.text,
            (
                x + INSET_X,
                y + INSET_Y,
                width - 2.0 * INSET_X,
                height - 2.0 * INSET_Y,
            ),
            number,
            scale,
            shrink,
        ))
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
    fn layout(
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

    fn picture(&self, canvas: &mut impl Canvas, shape: &Shape, picture: &Picture) {
        if self.presentation.image(picture.image).is_none() {
            return;
        }
        let placed = Placed::new(&shape.frame);
        let Crop {
            left,
            top,
            right,
            bottom,
        } = picture.crop;
        let (left, top) = (left as f32, top as f32);
        let shown_x = (1.0 - left - right as f32).max(0.001);
        let shown_y = (1.0 - top - bottom as f32).max(0.001);
        let (width, height) = (placed.width / shown_x, placed.height / shown_y);
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return;
        }
        canvas.push_transform(placed.shape);
        canvas.picture(
            picture.image,
            (placed.width, placed.height),
            (-left * width, -top * height, width, height),
            !picture.crop.is_none(),
        );
        canvas.pop_transform();
    }

    /// Where a table's rows, columns and cells lie, and its cells' text
    /// laid out for a canvas whose text scale is `scale`.
    pub(crate) fn table_grid(
        &self,
        scale: f32,
        shape: &Shape,
        table: &Table,
        number: usize,
    ) -> TableGrid {
        let columns: Vec<f32> = table.columns.iter().map(|w| emu(*w).max(0.0)).collect();
        let mut column_x = vec![0.0f32];
        for width in &columns {
            column_x.push(column_x.last().copied().unwrap_or(0.0) + width);
        }
        let covered = table.covered();
        let theme = self.presentation.theme();
        let look = TableLook::of(theme, table);

        // Each row is as tall as its height, or as its tallest cell's text.
        let mut laid: HashMap<(usize, usize), TextBox> = HashMap::new();
        let mut heights: Vec<f32> = Vec::with_capacity(table.rows.len());
        for (r, row) in table.rows.iter().enumerate() {
            let mut height = emu(row.height).max(0.0);
            for (c, cell) in row.cells.iter().enumerate() {
                if covered[r][c] {
                    continue;
                }
                let span = (cell.column_span.max(1) as usize).min(columns.len() - c);
                let width = column_x[c + span] - column_x[c] - 2.0 * INSET_X;
                let defaults = TextDefaults::table_cell(theme, look.header(r));
                let text = self.layout(&cell.text, &defaults, width, number, scale, 1.0);
                if cell.row_span <= 1 {
                    height = height.max(text.height / scale + 2.0 * INSET_Y);
                }
                laid.insert((r, c), text);
            }
            heights.push(height);
        }
        let mut row_y = vec![0.0f32];
        for height in &heights {
            row_y.push(row_y.last().copied().unwrap_or(0.0) + height);
        }
        TableGrid {
            origin: (emu(shape.frame.x), emu(shape.frame.y)),
            column_x,
            row_y,
            covered,
            look,
            laid,
            scale,
        }
    }

    fn table(&self, canvas: &mut impl Canvas, shape: &Shape, table: &Table, number: usize) {
        let grid = self.table_grid(canvas.text_scale(), shape, table, number);
        canvas.push_transform(Affine::translate(grid.origin.0, grid.origin.1));
        let cells: Vec<(usize, usize, &kernova_slides::TableCell)> = table
            .rows
            .iter()
            .enumerate()
            .flat_map(|(r, row)| {
                row.cells
                    .iter()
                    .enumerate()
                    .map(move |(c, cell)| (r, c, cell))
            })
            .filter(|(r, c, _)| !grid.covered[*r][*c])
            .collect();
        // Fills, then lines, then text.
        for &(r, c, cell) in &cells {
            if let Some(color) = cell.fill.or_else(|| grid.look.fill(r)) {
                let (x, y, w, h) = grid.bounds(r, c, cell);
                if let Some(path) = rect_path(x, y, w, h) {
                    canvas.fill_path(&path, color);
                }
            }
        }
        if let Some(line) = &grid.look.lines {
            for &(r, c, cell) in &cells {
                let (x, y, w, h) = grid.bounds(r, c, cell);
                if let Some(path) = rect_path(x, y, w, h) {
                    canvas.stroke_path(&path, line);
                }
            }
        }
        for &(r, c, cell) in &cells {
            let Some(text) = grid.laid.get(&(r, c)) else {
                continue;
            };
            let (x, y) = grid.text_at(r, c, cell, text);
            canvas.text(text, x, y);
        }
        canvas.pop_transform();
    }

    /// A table cell's text laid out for a canvas whose text scale is
    /// `scale`, and where it goes in the slide's coordinates.
    pub(crate) fn cell_text(
        &self,
        scale: f32,
        shape: &Shape,
        (row, column): (usize, usize),
        number: usize,
    ) -> Option<PlacedText> {
        let ShapeKind::Table(table) = &shape.kind else {
            return None;
        };
        let cell = table.cell(row, column)?;
        let mut grid = self.table_grid(scale, shape, table, number);
        let laid = grid.laid.remove(&(row, column))?;
        let (x, y) = grid.text_at(row, column, cell, &laid);
        Some(PlacedText {
            laid,
            transform: Affine::translate(grid.origin.0, grid.origin.1),
            x,
            y,
        })
    }
}

/// Where a table's rows and columns lie, in points from its top left; its
/// top left on the slide; and its cells' text, laid out.
pub(crate) struct TableGrid {
    pub(crate) origin: (f32, f32),
    /// Where each column starts, and the last one ends.
    pub(crate) column_x: Vec<f32>,
    /// Where each row starts, and the last one ends.
    pub(crate) row_y: Vec<f32>,
    pub(crate) covered: Vec<Vec<bool>>,
    look: TableLook,
    laid: HashMap<(usize, usize), TextBox>,
    scale: f32,
}

impl TableGrid {
    /// A cell's left, top, width and height, over the cells it spans.
    pub(crate) fn bounds(
        &self,
        r: usize,
        c: usize,
        cell: &kernova_slides::TableCell,
    ) -> (f32, f32, f32, f32) {
        let columns = self.column_x.len() - 1;
        let rows = self.row_y.len() - 1;
        let columns_spanned = (cell.column_span.max(1) as usize).min(columns - c);
        let rows_spanned = (cell.row_span.max(1) as usize).min(rows - r);
        (
            self.column_x[c],
            self.row_y[r],
            self.column_x[c + columns_spanned] - self.column_x[c],
            self.row_y[r + rows_spanned] - self.row_y[r],
        )
    }

    /// Where a cell's text starts, inside its insets and as its anchor
    /// puts it.
    fn text_at(
        &self,
        r: usize,
        c: usize,
        cell: &kernova_slides::TableCell,
        text: &TextBox,
    ) -> (f32, f32) {
        let (x, y, _, h) = self.bounds(r, c, cell);
        let inner = h - 2.0 * INSET_Y;
        let text_height = text.height / self.scale;
        let offset = match cell.text.anchor.unwrap_or(VerticalAnchor::Top) {
            VerticalAnchor::Top => 0.0,
            VerticalAnchor::Middle => (inner - text_height) / 2.0,
            VerticalAnchor::Bottom => inner - text_height,
        };
        (x + INSET_X, y + INSET_Y + offset)
    }

    /// The row and column of the cell shown at a point of the slide: the
    /// cell spanning it when another covers it; `None` outside the table.
    pub(crate) fn cell_at(&self, table: &Table, (x, y): (f32, f32)) -> Option<(usize, usize)> {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        let last_x = *self.column_x.last()?;
        let last_y = *self.row_y.last()?;
        if !(0.0..=last_x).contains(&x) || !(0.0..=last_y).contains(&y) {
            return None;
        }
        let column = self
            .column_x
            .windows(2)
            .position(|w| x < w[1])
            .unwrap_or(self.column_x.len() - 2);
        let row = self
            .row_y
            .windows(2)
            .position(|w| y < w[1])
            .unwrap_or(self.row_y.len() - 2);
        Some(table.owner(row, column))
    }

    /// Each row's height as drawn, in points.
    pub(crate) fn heights(&self) -> Vec<f32> {
        self.row_y.windows(2).map(|w| w[1] - w[0]).collect()
    }
}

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

/// How a table's style draws it, as near as Kernova knows the style: the
/// table grid has thin black lines; other styles look like PowerPoint's
/// default, "Medium Style 2 - Accent 1": a dark header row with white
/// bold text, light banded rows and white lines.
struct TableLook {
    styled: bool,
    header_row: bool,
    banded: bool,
    lines: Option<Outline>,
    /// The theme's first accent, and its tints for the bands.
    accent: Color,
}

impl TableLook {
    fn of(theme: &Theme, table: &Table) -> Self {
        let accent = theme.accent1();
        match table.style.as_deref() {
            None => TableLook {
                styled: false,
                header_row: false,
                banded: false,
                lines: None,
                accent,
            },
            Some(style) if style.eq_ignore_ascii_case(TABLE_GRID) => TableLook {
                styled: false,
                header_row: false,
                banded: false,
                lines: Some(Outline::new(theme.colors.dark1, 6_350)),
                accent,
            },
            Some(_) => TableLook {
                styled: true,
                header_row: table.first_row,
                banded: table.band_rows,
                lines: Some(Outline::new(theme.colors.light1, 12_700)),
                accent,
            },
        }
    }

    fn header(&self, row: usize) -> bool {
        self.styled && self.header_row && row == 0
    }

    fn fill(&self, row: usize) -> Option<Color> {
        if !self.styled {
            return None;
        }
        if self.header(row) {
            return Some(self.accent);
        }
        let body_row = row - usize::from(self.header_row);
        Some(if self.banded && body_row.is_multiple_of(2) {
            tint(self.accent, BAND_TINT)
        } else {
            tint(self.accent, LIGHT_BAND_TINT)
        })
    }
}

/// What a shape's preset draws, in the shape's own coordinates.
pub(crate) struct PresetOutline {
    pub(crate) path: Option<ShapePath>,
    /// A line, which takes no fill.
    pub(crate) open: bool,
    /// For a line, its start and end, where arrowheads go: each end and the
    /// point it comes from.
    pub(crate) ends: Option<[(f32, f32); 4]>,
    /// Where text goes, before the insets.
    pub(crate) text_rect: (f32, f32, f32, f32),
}

/// The value of a preset's adjustment, in 1/100000, or its default.
pub(crate) fn adjustment(geometry: &Geometry, name: &str, default: i32) -> f32 {
    geometry
        .adjustments
        .iter()
        .find(|adjustment| adjustment.name == name)
        .map_or(default, |adjustment| adjustment.value) as f32
        / 100_000.0
}

pub(crate) fn preset_outline(geometry: &Geometry, w: f32, h: f32) -> PresetOutline {
    if let Some(outline) = crate::slide_presets::outline(geometry, w, h) {
        return outline;
    }
    let whole = (0.0, 0.0, w, h);
    let closed = |path: Option<ShapePath>| PresetOutline {
        path,
        open: false,
        ends: None,
        text_rect: whole,
    };
    let polyline = |points: &[(f32, f32)]| {
        let mut builder = ShapePath::builder();
        builder.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            builder.line_to(x, y);
        }
        builder.finish()
    };
    let line = |points: &[(f32, f32)]| {
        let n = points.len();
        PresetOutline {
            path: polyline(points),
            open: true,
            ends: Some([points[0], points[1], points[n - 1], points[n - 2]]),
            text_rect: whole,
        }
    };
    let polygon = |points: &[(f32, f32)]| {
        let mut builder = ShapePath::builder();
        builder.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            builder.line_to(x, y);
        }
        builder.close();
        builder.finish()
    };
    match geometry.preset.as_str() {
        "roundRect" | "flowChartAlternateProcess" => {
            let radius = adjustment(geometry, "adj", 16_667).clamp(0.0, 0.5) * w.min(h);
            closed(round_rect_path(w, h, radius))
        }
        "ellipse" | "flowChartConnector" => {
            // Text goes in the rectangle inside the ellipse.
            let inset = (1.0 - std::f32::consts::FRAC_1_SQRT_2) / 2.0;
            PresetOutline {
                text_rect: (
                    inset * w,
                    inset * h,
                    w * (1.0 - 2.0 * inset),
                    h * (1.0 - 2.0 * inset),
                ),
                ..closed(ellipse_path(w, h))
            }
        }
        "triangle" | "flowChartExtract" => {
            let apex = adjustment(geometry, "adj", 50_000).clamp(0.0, 1.0) * w;
            PresetOutline {
                text_rect: (w / 4.0, h / 2.0, w / 2.0, h / 2.0),
                ..closed(polygon(&[(apex, 0.0), (w, h), (0.0, h)]))
            }
        }
        "rtTriangle" => closed(polygon(&[(0.0, h), (0.0, 0.0), (w, h)])),
        "diamond" | "flowChartDecision" => PresetOutline {
            text_rect: (w / 4.0, h / 4.0, w / 2.0, h / 2.0),
            ..closed(polygon(&[
                (w / 2.0, 0.0),
                (w, h / 2.0),
                (w / 2.0, h),
                (0.0, h / 2.0),
            ]))
        },
        "line" | "straightConnector1" => line(&[(0.0, 0.0), (w, h)]),
        "lineInv" => line(&[(0.0, h), (w, 0.0)]),
        "bentConnector2" => line(&[(0.0, 0.0), (w, 0.0), (w, h)]),
        "bentConnector3" => {
            let x = adjustment(geometry, "adj1", 50_000) * w;
            line(&[(0.0, 0.0), (x, 0.0), (x, h), (w, h)])
        }
        preset if preset.contains("Connector") => line(&[(0.0, 0.0), (w, h)]),
        _ => closed(rect_path(0.0, 0.0, w, h)),
    }
}

pub(crate) fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Option<ShapePath> {
    if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
        return None;
    }
    let (w, h) = (w.max(0.01), h.max(0.01));
    let mut builder = ShapePath::builder();
    builder.move_to(x, y);
    builder.line_to(x + w, y);
    builder.line_to(x + w, y + h);
    builder.line_to(x, y + h);
    builder.close();
    builder.finish()
}

/// How far a cubic Bézier's control points sit along the tangents to draw
/// a quarter circle.
const KAPPA: f32 = 0.552_284_8;

fn ellipse_path(w: f32, h: f32) -> Option<ShapePath> {
    let (rx, ry) = (w / 2.0, h / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    let mut builder = ShapePath::builder();
    builder.move_to(w, ry);
    builder.cubic_to(w, ry + ky, rx + kx, h, rx, h);
    builder.cubic_to(rx - kx, h, 0.0, ry + ky, 0.0, ry);
    builder.cubic_to(0.0, ry - ky, rx - kx, 0.0, rx, 0.0);
    builder.cubic_to(rx + kx, 0.0, w, ry - ky, w, ry);
    builder.close();
    builder.finish()
}

fn round_rect_path(w: f32, h: f32, r: f32) -> Option<ShapePath> {
    if r <= 0.0 {
        return rect_path(0.0, 0.0, w, h);
    }
    let k = r * KAPPA;
    let mut builder = ShapePath::builder();
    builder.move_to(r, 0.0);
    builder.line_to(w - r, 0.0);
    builder.cubic_to(w - r + k, 0.0, w, r - k, w, r);
    builder.line_to(w, h - r);
    builder.cubic_to(w, h - r + k, w - r + k, h, w - r, h);
    builder.line_to(r, h);
    builder.cubic_to(r - k, h, 0.0, h - r + k, 0.0, h - r);
    builder.line_to(0.0, r);
    builder.cubic_to(0.0, r - k, r - k, 0.0, r, 0.0);
    builder.close();
    builder.finish()
}

/// The dashes and gaps of a line, in multiples of its width.
pub(crate) fn dash_pattern(dash: Dash) -> &'static [f32] {
    match dash {
        Dash::Solid => &[],
        Dash::Dot | Dash::SystemDot => &[1.0, 1.0],
        Dash::Dash => &[4.0, 3.0],
        Dash::LongDash => &[8.0, 3.0],
        Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
        Dash::LongDashDot => &[8.0, 3.0, 1.0, 3.0],
        Dash::LongDashDotDot => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        Dash::SystemDash => &[3.0, 1.0],
        Dash::SystemDashDot => &[3.0, 1.0, 1.0, 1.0],
        Dash::SystemDashDotDot => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
    }
}

/// A line's width in points: one of no width is drawn as thin as can be
/// seen.
pub(crate) fn line_width(outline: &Outline) -> f32 {
    emu(outline.width).max(0.25)
}

/// Arrowheads and other ends of a line: `[start, after start, end, before
/// end]`.
fn line_ends(canvas: &mut impl Canvas, outline: &Outline, points: &[(f32, f32); 4]) {
    let width = emu(outline.width).max(0.75);
    for (end, tip, from) in [
        (outline.head, points[0], points[1]),
        (outline.tail, points[2], points[3]),
    ] {
        if end == LineEnd::None {
            continue;
        }
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let length = (dx * dx + dy * dy).sqrt();
        if length < 0.01 {
            continue;
        }
        // Along the line towards its tip, and across it.
        let (ux, uy) = (dx / length, dy / length);
        let (vx, vy) = (-uy, ux);
        let size = width * 3.0;
        let at = |along: f32, across: f32| {
            (
                tip.0 + ux * along + vx * across,
                tip.1 + uy * along + vy * across,
            )
        };
        let mut builder = ShapePath::builder();
        let points: Vec<(f32, f32)> = match end {
            LineEnd::Triangle | LineEnd::Arrow => {
                vec![at(0.0, 0.0), at(-size, size / 2.0), at(-size, -size / 2.0)]
            }
            LineEnd::Stealth => vec![
                at(0.0, 0.0),
                at(-size, size / 2.0),
                at(-size * 0.6, 0.0),
                at(-size, -size / 2.0),
            ],
            LineEnd::Diamond => vec![
                at(size / 2.0, 0.0),
                at(0.0, size / 2.0),
                at(-size / 2.0, 0.0),
                at(0.0, -size / 2.0),
            ],
            LineEnd::Oval => {
                let r = size / 2.0;
                let k = r * KAPPA;
                let (cx, cy) = tip;
                builder.move_to(cx + r, cy);
                builder.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
                builder.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
                builder.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
                builder.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
                Vec::new()
            }
            LineEnd::None => Vec::new(),
        };
        if let Some((first, rest)) = points.split_first() {
            builder.move_to(first.0, first.1);
            for point in rest {
                builder.line_to(point.0, point.1);
            }
        }
        builder.close();
        if let Some(path) = builder.finish() {
            canvas.fill_path(&path, outline.color);
        }
    }
}

/// What a run of a shape's text shows as once the master fills in what it
/// leaves unset, at a paragraph's `level`; and the alignment and anchor a
/// paragraph and the text box leave unset get.
pub(crate) fn shape_defaults(
    theme: &Theme,
    slide: &Slide,
    shape: &Shape,
    level: u8,
    format: &RunFormat,
) -> (BoxStyle, Alignment, VerticalAnchor) {
    // A table's text is its cells', which its style formats, not the
    // placeholder it may fill.
    let defaults = match &shape.kind {
        ShapeKind::Table(_) => TextDefaults::table_cell(theme, false),
        _ => TextDefaults::for_shape(theme, slide, shape),
    };
    (
        box_style(format, &defaults, level),
        defaults.alignment,
        defaults.anchor,
    )
}

/// What a run of a table cell's text in `row` shows as once the table's
/// style fills in what `format` leaves unset.
pub(crate) fn cell_defaults(
    theme: &Theme,
    table: &Table,
    row: usize,
    format: &RunFormat,
) -> BoxStyle {
    let look = TableLook::of(theme, table);
    box_style(
        format,
        &TextDefaults::table_cell(theme, look.header(row)),
        0,
    )
}

/// What a text body's paragraphs and runs leave unset comes from Kernova's
/// slide master, by the kind of shape the text is in.
#[derive(Clone, Debug)]
struct TextDefaults {
    /// The font size of each level.
    sizes: [f32; 9],
    /// Level 0 of a title slide's subtitle, or of a section header's
    /// text, which has no bullet and a size of its own.
    first_level: Option<f32>,
    alignment: Alignment,
    anchor: VerticalAnchor,
    /// The theme's heading fonts, rather than its body fonts.
    heading_fonts: bool,
    /// Body text: the master's bullets and their hanging indents.
    body: bool,
    line_spacing: Spacing,
    color: Color,
    bold: bool,
    /// The theme's fonts and its link colour.
    fonts: ThemeFonts,
    link: Color,
}

/// Body text by level, as Kernova's master sizes it.
const BODY_SIZES: [f32; 9] = [28.0, 24.0, 20.0, 18.0, 18.0, 18.0, 18.0, 18.0, 18.0];
/// The size of text outside placeholders.
const OTHER_SIZE: f32 = 18.0;

impl TextDefaults {
    fn other(theme: &Theme) -> Self {
        TextDefaults {
            sizes: [OTHER_SIZE; 9],
            first_level: None,
            alignment: Alignment::Left,
            anchor: VerticalAnchor::Top,
            heading_fonts: false,
            body: false,
            line_spacing: Spacing::Lines(1.0),
            color: theme.text_color(),
            bold: false,
            fonts: theme.fonts.clone(),
            link: theme.colors.link,
        }
    }

    /// A table's style writes its body in the theme's first dark colour on
    /// light tints, and its header in the first light colour on the
    /// accent, whether the theme is dark or light.
    fn table_cell(theme: &Theme, header: bool) -> Self {
        TextDefaults {
            color: if header {
                theme.colors.light1
            } else {
                theme.colors.dark1
            },
            bold: header,
            ..TextDefaults::other(theme)
        }
    }

    fn for_shape(theme: &Theme, slide: &Slide, shape: &Shape) -> Self {
        use PlaceholderKind::*;
        let other = TextDefaults::other(theme);
        let Some(placeholder) = shape.placeholder else {
            return other;
        };
        let title = |size: f32, alignment: Alignment, anchor: VerticalAnchor| TextDefaults {
            sizes: [size; 9],
            alignment,
            anchor,
            heading_fonts: true,
            line_spacing: Spacing::Lines(0.9),
            ..other.clone()
        };
        let body = TextDefaults {
            sizes: BODY_SIZES,
            body: true,
            line_spacing: Spacing::Lines(0.9),
            ..other.clone()
        };
        let small = |alignment: Alignment| TextDefaults {
            sizes: [12.0; 9],
            alignment,
            anchor: VerticalAnchor::Middle,
            ..other.clone()
        };
        match (placeholder.kind, slide.layout) {
            (CenterTitle, _) => title(60.0, Alignment::Center, VerticalAnchor::Bottom),
            (Title, Layout::SectionHeader) => title(60.0, Alignment::Left, VerticalAnchor::Bottom),
            (Title, _) => title(44.0, Alignment::Left, VerticalAnchor::Middle),
            (Subtitle, _) => TextDefaults {
                first_level: Some(24.0),
                alignment: Alignment::Center,
                ..body
            },
            (Body, Layout::SectionHeader) => TextDefaults {
                first_level: Some(24.0),
                ..body
            },
            (Date, _) => small(Alignment::Left),
            (Footer, _) => small(Alignment::Center),
            (SlideNumber, _) => small(Alignment::Right),
            (Header | SlideImage, _) => other,
            _ => body,
        }
    }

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
fn box_style(format: &RunFormat, defaults: &TextDefaults, level: u8) -> BoxStyle {
    let fonts = if defaults.heading_fonts {
        &defaults.fonts.heading
    } else {
        &defaults.fonts.body
    };
    let (latin, east_asian) = (fonts.latin.as_str(), fonts.east_asian.as_str());
    let link = format.link.is_some();
    BoxStyle {
        size: format.size.unwrap_or_else(|| defaults.size(level)),
        font: Some(format.font.clone().unwrap_or_else(|| latin.to_owned())),
        font_east_asian: Some(
            format
                .font_east_asian
                .clone()
                .unwrap_or_else(|| east_asian.to_owned()),
        ),
        bold: format.bold.unwrap_or(defaults.bold),
        italic: format.italic.unwrap_or(false),
        underline: format.underline.unwrap_or(link),
        strike: format.strike.unwrap_or(false),
        color: format
            .color
            .unwrap_or(if link { defaults.link } else { defaults.color }),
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
mod tests {
    use super::*;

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

    /// What a background asks a canvas to draw.
    #[derive(Default)]
    struct Recorder {
        fills: Vec<Color>,
        gradients: Vec<(Gradient, (f32, f32))>,
        pictures: Vec<((f32, f32), bool)>,
    }

    impl Canvas for Recorder {
        fn push_transform(&mut self, _: Affine) {}
        fn pop_transform(&mut self) {}
        fn fill_path(&mut self, _: &ShapePath, color: Color) {
            self.fills.push(color);
        }
        fn fill_gradient(&mut self, _: &ShapePath, gradient: &Gradient, size: (f32, f32)) {
            self.gradients.push((gradient.clone(), size));
        }
        fn stroke_path(&mut self, _: &ShapePath, _: &Outline) {}
        fn picture(
            &mut self,
            _: ImageId,
            shown: (f32, f32),
            _: (f32, f32, f32, f32),
            clipped: bool,
        ) {
            self.pictures.push((shown, clipped));
        }
        fn text(&mut self, _: &TextBox, _: f32, _: f32) {}
    }

    /// A PNG header of `width` by `height` pixels, all the model reads.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn backgrounds_fill_tile_and_stretch() {
        use kernova_slides::{BackgroundPicture, ImageData, Origin};
        let mut presentation = Presentation::new();
        let (image, big) = presentation
            .edit(Origin::User, |tx| {
                Ok((
                    tx.add_image(ImageData::from_bytes(png(96, 64)).unwrap())?,
                    tx.add_image(ImageData::from_bytes(png(2, 2)).unwrap())?,
                ))
            })
            .unwrap()
            .0;
        let size = (200.0, 100.0);

        let mut canvas = Recorder::default();
        let gradient = Gradient::two(Color::BLACK, Color::rgb(0xFF, 0xFF, 0xFF), 45.0);
        draw_background(
            &presentation,
            &mut canvas,
            &Background::Gradient(gradient.clone()),
            size,
        );
        assert_eq!(canvas.gradients, vec![(gradient, size)]);

        // Stretched: one picture over the whole slide, on the theme's white.
        let mut canvas = Recorder::default();
        let stretched = BackgroundPicture { image, tile: false };
        draw_background(
            &presentation,
            &mut canvas,
            &Background::Picture(stretched),
            size,
        );
        assert_eq!(canvas.fills, vec![Color::rgb(0xFF, 0xFF, 0xFF)]);
        assert_eq!(canvas.pictures, vec![(size, false)]);

        // Tiled at 72 by 48 points: three across and three down, the last
        // ones cut at the slide's edges.
        let mut canvas = Recorder::default();
        let tiled = BackgroundPicture { image, tile: true };
        draw_background(
            &presentation,
            &mut canvas,
            &Background::Picture(tiled),
            size,
        );
        assert_eq!(canvas.pictures.len(), 9);
        assert_eq!(canvas.pictures[0], ((72.0, 48.0), true));
        assert_eq!(canvas.pictures[2], ((56.0, 48.0), true));
        assert_eq!(canvas.pictures[8], ((56.0, 4.0), true));

        // A tiny picture is drawn larger rather than tens of thousands of
        // times.
        let mut canvas = Recorder::default();
        let tiny = BackgroundPicture {
            image: big,
            tile: true,
        };
        draw_background(
            &presentation,
            &mut canvas,
            &Background::Picture(tiny),
            (960.0, 540.0),
        );
        assert!(canvas.pictures.len() <= 1100, "{}", canvas.pictures.len());
    }

    #[test]
    fn transforms_turn_clockwise_and_compose() {
        let turn = Affine::rotate(90.0);
        let [a, b, c, d, _, _] = turn.0;
        // (1, 0) goes to (0, 1): down the page, clockwise.
        assert!((a - 0.0).abs() < 1e-6 && (b - 1.0).abs() < 1e-6);
        assert!((c + 1.0).abs() < 1e-6 && (d - 0.0).abs() < 1e-6);
        let moved = Affine::translate(10.0, 20.0).then(Affine::scale(2.0, 3.0));
        assert_eq!(moved.0, [2.0, 0.0, 0.0, 3.0, 10.0, 20.0]);
        // A shape mirrored left to right keeps its frame.
        let frame = Frame {
            flip_h: true,
            ..Frame::new(0, 0, 12_700 * 10, 12_700 * 20)
        };
        let placed = Placed::new(&frame);
        let [a, _, _, d, e, f] = placed.shape.0;
        assert_eq!((a, d, e, f), (-1.0, 1.0, 10.0, 0.0));
        // Its text is not mirrored.
        assert_eq!(placed.text.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    }
}
