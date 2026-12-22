//! Drawing a slide, for any surface: the PDF a presentation is exported
//! to, or the screen.
//!
//! [`SlidePainter`] draws the slide's background, then its shapes from
//! back to front, turned and mirrored as their frames say: shapes with
//! their fill and outline as `kernova-drawing` draws them, pictures with
//! their crop, and tables as grids of cells. Text is laid out by
//! [`crate::text_box`]. Formatting a presentation leaves unset is what
//! Kernova's slide master gives, which is PowerPoint's: titles in 44 point,
//! body text in 28, 24 and 20 point by level with round bullets.
//!
//! What it draws goes to a [`SlideCanvas`], in points from the slide's top
//! left corner, with y going down.

use crate::fonts::FontBook;
use crate::text_box::{BoxParagraph, BoxRun, BoxSpacing, BoxStyle, TextBox, layout_text_box};
use gpui_kit::WindowTextSystem;
use kernova_drawing::canvas::{Bitmap, Canvas, Stroke};
use kernova_drawing::geometry::Drawn;
use kernova_drawing::style::{self, ShapeStyle};
use kernova_drawing::{
    Affine, Path, PictureCache, Pictures, Rect, Rgba, Scene, draw_shape, paint_of, presets,
};
use kernova_slides::{
    Alignment, BAND_TINT, Bullet, Color, Crop, Dash, Fill, Frame, Geometry, ImageId,
    LIGHT_BAND_TINT, Layout, Outline, Picture, PictureFill, PictureId, PictureMode,
    PlaceholderKind, Presentation, RunFormat, Shape, ShapeId, ShapeKind, Slide, Spacing, Table,
    TableCell, TextBody, TextParagraph, Theme, ThemeFonts, VerticalAlign, VerticalAnchor, image_of,
    picture_fill, tint,
};
use std::collections::HashMap;
use std::sync::Arc;

/// A text body's insets, PowerPoint's defaults: 0.1 inch at the sides and
/// 0.05 inch above and below.
pub(crate) const INSET_X: f32 = 7.2;
pub(crate) const INSET_Y: f32 = 3.6;
/// The table style "No Style, Table Grid": thin black lines, no fills.
const TABLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

/// A length in EMU, in points.
pub(crate) fn emu(value: i64) -> f32 {
    style::points(value)
}

/// Where a slide is drawn: a canvas for its shapes, and what a slide has
/// besides them.
pub(crate) trait SlideCanvas {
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
    /// text was laid out [`SlideCanvas::text_scale`] times larger.
    fn text(&mut self, text: &TextBox, x: f32, y: f32);
}

/// Draws slides of a presentation on a [`SlideCanvas`].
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
    /// Keeps the pictures made of shapes from one drawing to the next.
    pub(crate) kept: Option<&'a PictureCache>,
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

/// What a shape's preset draws at a size, with its adjustments; a preset
/// Kernova does not know is drawn as its rectangle.
pub(crate) fn drawn(geometry: &Geometry, (width, height): (f32, f32)) -> Drawn {
    let adjustments = geometry
        .adjustments
        .iter()
        .map(|adjustment| (adjustment.name.as_str(), adjustment.value));
    presets::preset(&geometry.preset)
        .or_else(|| presets::preset("rect"))
        .map(|definition| definition.draw(width, height, adjustments))
        .unwrap_or_default()
}

/// How a shape looks, for `kernova-drawing`.
fn shape_style(geometry: &Geometry) -> ShapeStyle {
    ShapeStyle {
        fill: geometry.fill.clone(),
        outline: geometry.outline.clone(),
        effects: geometry.effects.clone(),
    }
}

/// The pictures that fill something, read before it is drawn.
#[derive(Default)]
struct Loaded(HashMap<PictureId, (Arc<Bitmap>, (f32, f32))>);

impl Loaded {
    /// The pictures of `fills`, which a canvas reads its own way.
    fn of<'a>(
        presentation: &Presentation,
        canvas: &mut impl SlideCanvas,
        fills: impl IntoIterator<Item = &'a Fill>,
    ) -> Self {
        let mut loaded = Loaded::default();
        for (picture, image) in fills
            .into_iter()
            .filter_map(|fill| Some((fill.picture()?, image_of(fill)?)))
        {
            let Some(data) = presentation.image(image) else {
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

/// Strokes a box with a plain or dashed line.
fn stroke_box(canvas: &mut dyn Canvas, at: Rect, line: &Outline) {
    let Some(color) = line.color() else {
        return;
    };
    let width = kernova_drawing::line::width(line);
    let stroke = Stroke {
        join: line.join,
        dashes: line.dash.lengths().iter().map(|l| l * width).collect(),
        ..Stroke::new(width)
    };
    canvas.stroke(&Path::rect(at), &stroke, &Rgba::from(color).into());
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

/// Draws a background over a whole slide `(width, height)` points large,
/// over the theme's background colour where it does not cover that. A
/// picture stretched over the slide, or tiled at its own size from the top
/// left, is drawn as the slide's other pictures are.
pub(crate) fn draw_background(
    presentation: &Presentation,
    canvas: &mut impl SlideCanvas,
    background: &Fill,
    (width, height): (f32, f32),
    kept: Option<&PictureCache>,
) {
    let whole = Rect::new(0.0, 0.0, width, height);
    let path = Path::rect(whole);
    let theme = presentation.theme();
    if !background.is_opaque() {
        let paper = Rgba::from(theme.background_color());
        canvas.canvas().fill(&path, &paper.into());
    }
    let plain = match background {
        Fill::Picture(picture) => {
            let image = ImageId(picture.picture.0);
            let is = |mode: PictureMode| {
                let plain = PictureFill {
                    mode,
                    ..picture_fill(image)
                };
                *picture == plain
            };
            let tiled = is(PictureMode::tiled());
            (tiled || is(PictureMode::default())).then_some((image, tiled))
        }
        _ => None,
    };
    let Some((picture, tiled)) = plain else {
        let scene = Scene {
            palette: &theme.palette(),
            pictures: &Loaded::of(presentation, canvas, [background]),
            kept,
        };
        let density = canvas.canvas().density();
        if let Some(paint) = paint_of(background, whole, density, Some(&path), &scene) {
            canvas.canvas().fill(&path, &paint);
        }
        return;
    };
    let Some(image) = presentation.image(picture) else {
        return;
    };
    if !tiled {
        canvas.picture(picture, (width, height), whole, false);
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
            canvas.canvas().push_transform(Affine::translate(x, y));
            canvas.picture(picture, shown, Rect::new(0.0, 0.0, w, h), true);
            canvas.canvas().pop();
            x += w;
        }
        y += h;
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
        canvas: &mut impl SlideCanvas,
        slide: &Slide,
        number: usize,
        (width, height): (f32, f32),
    ) {
        let background = self.presentation.background_of(slide);
        let size = (width, height);
        draw_background(self.presentation, canvas, &background, size, self.kept);
        self.shapes(canvas, slide, number);
    }

    /// Draws `slide`'s shapes, from the back to the front, without its
    /// background: as a printed page draws what it adds over its slides.
    pub(crate) fn shapes(&self, canvas: &mut impl SlideCanvas, slide: &Slide, number: usize) {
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
        canvas: &mut impl SlideCanvas,
        slide: &Slide,
        shape: &Shape,
        geometry: &Geometry,
        number: usize,
    ) {
        let frame = place(&shape.frame);
        let look = drawn(geometry, frame.size());
        let scene = Scene {
            palette: &self.presentation.theme().palette(),
            pictures: &Loaded::of(self.presentation, canvas, shape.fills()),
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

        let editing = self.editing == Some(shape.id);
        if geometry.text.is_empty() && !editing {
            if self.prompts
                && let Some(placeholder) = shape.placeholder
            {
                self.prompt(canvas, slide, shape, placeholder.kind, number);
            }
            return;
        }
        if let Some(text) = self.shape_text(canvas.text_scale(), slide, shape, number) {
            canvas.canvas().push_transform(text.transform);
            canvas.text(&text.laid, text.x, text.y);
            canvas.canvas().pop();
        }
    }

    /// An empty placeholder: its dashed outline, and its prompt in grey.
    fn prompt(
        &self,
        canvas: &mut impl SlideCanvas,
        slide: &Slide,
        shape: &Shape,
        kind: PlaceholderKind,
        number: usize,
    ) {
        let grey = Color::rgb(0x8C, 0x8C, 0x8C);
        let frame = place(&shape.frame);
        let (width, height) = frame.size();
        let mut dashed = Outline::new(Color::rgb(0xA6, 0xA6, 0xA6), 9_525);
        dashed.dash = Dash::Dash;
        canvas.canvas().push_transform(frame.transform());
        stroke_box(canvas.canvas(), Rect::new(0.0, 0.0, width, height), &dashed);
        canvas.canvas().pop();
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
            canvas.canvas().push_transform(text.transform);
            canvas.text(&text.laid, text.x, text.y);
            canvas.canvas().pop();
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
        let frame = place(&shape.frame);
        let area = drawn(geometry, frame.size()).text;
        let defaults = TextDefaults::for_shape(self.presentation.theme(), slide, shape);
        let shrink = shape.placeholder.is_some_and(|p| shrinks(p.kind));
        Some(self.place_text(
            &geometry.text,
            &defaults,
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

    fn picture(&self, canvas: &mut impl SlideCanvas, shape: &Shape, picture: &Picture) {
        if self.presentation.image(picture.image).is_none() {
            return;
        }
        let frame = place(&shape.frame);
        let size = frame.size();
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
                let defaults = TextDefaults::table_cell(theme, look.header(r), cell);
                let text = self.layout(&cell.text, &defaults, width, number, scale, 1.0);
                if cell.row_span <= 1 {
                    height = height.max(text.height / scale + 2.0 * INSET_Y);
                }
                laid.insert((r, c), text);
            }
            heights.push(height);
        }
        // What does not fit a cell over several rows makes its last one
        // taller, as PowerPoint does.
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                let last = (r + cell.row_span.max(1) as usize).min(heights.len());
                let Some(text) = laid.get(&(r, c)).filter(|_| last > r + 1) else {
                    continue;
                };
                let needed = text.height / scale + 2.0 * INSET_Y;
                let have: f32 = heights[r..last].iter().sum();
                heights[last - 1] += (needed - have).max(0.0);
            }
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

    fn table(&self, canvas: &mut impl SlideCanvas, shape: &Shape, table: &Table, number: usize) {
        let grid = self.table_grid(canvas.text_scale(), shape, table, number);
        let (left, top) = grid.origin;
        canvas.canvas().push_transform(Affine::translate(left, top));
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
        let scene = Scene {
            palette: &self.presentation.theme().palette(),
            pictures: &Loaded::of(self.presentation, canvas, shape.fills()),
            kept: self.kept,
        };
        for &(r, c, cell) in &cells {
            let (x, y, w, h) = grid.bounds(r, c, cell);
            let fill = match &cell.fill {
                Some(fill) => fill.clone(),
                None => grid.look.fill(r).into(),
            };
            let (whole, density) = (Rect::new(x, y, w, h), canvas.canvas().density());
            let path = Path::rect(whole);
            if let Some(paint) = paint_of(&fill, whole, density, Some(&path), &scene) {
                canvas.canvas().fill(&path, &paint);
            }
        }
        if let Some(line) = &grid.look.lines {
            for &(r, c, cell) in &cells {
                let (x, y, w, h) = grid.bounds(r, c, cell);
                stroke_box(canvas.canvas(), Rect::new(x, y, w, h), line);
            }
        }
        for &(r, c, cell) in &cells {
            let Some(text) = grid.laid.get(&(r, c)) else {
                continue;
            };
            let (x, y) = grid.text_at(r, c, cell, text);
            canvas.text(text, x, y);
        }
        canvas.canvas().pop();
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
        ShapeKind::Table(_) => TextDefaults::table_cell(theme, false, &TableCell::default()),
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
    (row, column): (usize, usize),
    format: &RunFormat,
) -> BoxStyle {
    let header = TableLook::of(theme, table).header(row);
    let plain = TableCell::default();
    let cell = table.cell(row, column).unwrap_or(&plain);
    box_style(format, &TextDefaults::table_cell(theme, header, cell), 0)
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
    /// accent, whether the theme is dark or light. On a fill of the cell's
    /// own it is the one of them that can be read there.
    fn table_cell(theme: &Theme, header: bool, cell: &TableCell) -> Self {
        let own = cell.fill.as_ref();
        let color = own.and_then(|fill| theme.text_color_on(fill));
        let styled = if header {
            theme.colors.light1
        } else {
            theme.colors.dark1
        };
        TextDefaults {
            color: color.unwrap_or(styled),
            bold: header,
            ..TextDefaults::other(theme)
        }
    }

    fn for_shape(theme: &Theme, slide: &Slide, shape: &Shape) -> Self {
        use PlaceholderKind::*;
        let mut other = TextDefaults::other(theme);
        let Some(placeholder) = shape.placeholder else {
            // Over a fill, a colour that can be read there.
            other.color = shape.text_color(theme).unwrap_or(other.color);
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
mod tests {
    use super::*;
    use kernova_drawing::style::{Join, LineEndKind};
    use kernova_drawing::{NoPictures, Paint, Palette};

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

    /// What a slide asks a canvas to draw.
    #[derive(Default)]
    struct Recorder {
        fills: Vec<(Path, Paint)>,
        strokes: Vec<(Path, Stroke)>,
        pictures: Vec<((f32, f32), bool)>,
        places: Vec<Affine>,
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

    impl SlideCanvas for Recorder {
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
        use kernova_slides::{Gradient, ImageData, Origin};
        let mut presentation = Presentation::new();
        let (image, tiny) = presentation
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
        let gradient = Gradient::linear(Color::BLACK, Color::WHITE, 90.0);
        draw_background(&presentation, &mut canvas, &gradient.into(), size, None);
        let Paint::Linear { from, to, stops } = &canvas.fills[0].1 else {
            panic!("not a gradient: {:?}", canvas.fills);
        };
        // Straight down the middle, from edge to edge.
        assert!((from.0 - 100.0).abs() < 1e-3 && from.1.abs() < 1e-3);
        assert!((to.0 - 100.0).abs() < 1e-3 && (to.1 - 100.0).abs() < 1e-3);
        assert_eq!(stops[..], [(0.0, Rgba::BLACK), (1.0, Rgba::WHITE)]);

        // Stretched: one picture over the whole slide, on the theme's white.
        let mut canvas = Recorder::default();
        let stretched = picture_fill(image);
        draw_background(&presentation, &mut canvas, &stretched.into(), size, None);
        assert_eq!(canvas.fills.len(), 1);
        assert_eq!(canvas.fills[0].1, Paint::Solid(Rgba::WHITE));
        assert_eq!(canvas.pictures, vec![(size, false)]);

        // Tiled at 72 by 48 points: three across and three down, the last
        // ones cut at the slide's edges.
        let mut canvas = Recorder::default();
        let tiled = |image: ImageId| PictureFill {
            mode: PictureMode::tiled(),
            ..picture_fill(image)
        };
        draw_background(&presentation, &mut canvas, &tiled(image).into(), size, None);
        assert_eq!(canvas.pictures.len(), 9);
        assert_eq!(canvas.pictures[0], ((72.0, 48.0), true));
        assert_eq!(canvas.pictures[2], ((56.0, 48.0), true));
        assert_eq!(canvas.pictures[8], ((56.0, 4.0), true));

        // A tiny picture is drawn larger rather than tens of thousands of
        // times.
        let mut canvas = Recorder::default();
        draw_background(
            &presentation,
            &mut canvas,
            &tiled(tiny).into(),
            (960.0, 540.0),
            None,
        );
        assert!(canvas.pictures.len() <= 1100, "{}", canvas.pictures.len());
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
            assert!(presets::preset(name).is_some(), "{name}");
        }
    }
}
