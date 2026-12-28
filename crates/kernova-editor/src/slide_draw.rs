//! Drawing a slide, for any surface: the PDF a presentation is exported
//! to, or the screen.
//!
//! [`SlidePainter`] draws the slide's background, then its shapes from
//! back to front, turned and mirrored as their frames say: shapes, their
//! text and pictures as [`crate::shape_draw`] draws them, and tables as
//! grids of cells. Formatting a presentation leaves unset is what
//! Kernova's slide master gives, which is PowerPoint's: titles in 44 point,
//! body text in 28, 24 and 20 point by level with round bullets.
//!
//! What it draws goes to a [`ShapeCanvas`], in points from the slide's top
//! left corner, with y going down.

use crate::fonts::FontBook;
use crate::shape_draw::{
    INSET_X, INSET_Y, Loaded, PlacedText, ShapeCanvas, ShapePainter, TextDefaults, box_style,
    draw_text, emu, place,
};
use crate::table_style::TableLook;
use crate::text_box::{BoxStyle, TextBox};
use gpui_kit::WindowTextSystem;
use kernova_drawing::canvas::{Canvas, Stroke};
use kernova_drawing::{Affine, Path, PictureCache, Rect, Rgba, Scene, paint_of};
use kernova_slides::{
    Alignment, Color, Dash, Fill, Frame, Geometry, ImageId, Layout, Outline, PictureFill,
    PictureMode, PlaceholderKind, Presentation, RunFormat, Shape, ShapeId, ShapeKind, Slide,
    Spacing, Table, TableCell, Theme, VerticalAnchor, picture_fill,
};
use std::collections::HashMap;

/// Draws slides of a presentation on a [`ShapeCanvas`].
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

/// The most copies of a tiled picture a background draws; a smaller
/// picture is drawn larger, so a tiny one doesn't slow every frame.
const MAX_TILES: f32 = 1024.0;

/// Draws a background over a whole slide `(width, height)` points large,
/// over the theme's background colour where it does not cover that. A
/// picture stretched over the slide, or tiled at its own size from the top
/// left, is drawn as the slide's other pictures are.
pub(crate) fn draw_background(
    presentation: &Presentation,
    canvas: &mut impl ShapeCanvas,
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
                **picture == plain
            };
            let tiled = is(PictureMode::tiled());
            (tiled || is(PictureMode::default())).then_some((image, tiled))
        }
        _ => None,
    };
    let Some((picture, tiled)) = plain else {
        let scene = Scene {
            palette: &theme.palette(),
            pictures: &Loaded::of(presentation.images(), canvas, [background]),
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

impl SlidePainter<'_> {
    /// What draws the slide's shapes, pictures and text.
    fn painter(&self) -> ShapePainter<'_> {
        ShapePainter {
            images: self.presentation.images(),
            palette: self.presentation.theme().palette(),
            fonts: self.fonts,
            text_system: self.text_system,
            kept: self.kept,
        }
    }

    /// Draws `slide`, whose number is `number`, on a canvas `(width,
    /// height)` points large: the slide's size.
    pub(crate) fn slide(
        &self,
        canvas: &mut impl ShapeCanvas,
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
    pub(crate) fn shapes(&self, canvas: &mut impl ShapeCanvas, slide: &Slide, number: usize) {
        self.visible_shapes(canvas, slide, number, usize::MAX);
    }
    pub(crate) fn visible_shapes(
        &self,
        canvas: &mut impl ShapeCanvas,
        slide: &Slide,
        number: usize,
        step: usize,
    ) {
        for (shape, paragraphs) in slide.frame_at(step) {
            let mut subset;
            let shape = if paragraphs != usize::MAX {
                subset = shape.clone();
                if let Some(body) = subset.text_mut() {
                    body.paragraphs.truncate(paragraphs);
                }
                &subset
            } else {
                shape
            };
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
                ShapeKind::Picture(picture) => {
                    self.painter()
                        .picture(canvas, picture, &place(&shape.frame))
                }
                ShapeKind::Table(table) => self.table(canvas, shape, table, number),
            }
        }
    }

    fn geometry(
        &self,
        canvas: &mut impl ShapeCanvas,
        slide: &Slide,
        shape: &Shape,
        geometry: &Geometry,
        number: usize,
    ) {
        if matches!(shape.binding, Some(kernova_slides::Binding::Process))
            && self.editing != Some(shape.id)
            && !geometry.text.is_empty()
        {
            let width = shape.frame.width / geometry.text.paragraphs.len().max(1) as i64;
            for (index, row) in geometry.text.paragraphs.iter().enumerate() {
                let mut text = geometry.text.clone();
                text.anchor = Some(VerticalAnchor::Middle);
                let mut p = row.clone();
                p.alignment = Some(Alignment::Center);
                for run in &mut p.runs {
                    run.format.size = Some(18.);
                    run.format.color = Some(Color::rgb(255, 255, 255));
                }
                text.paragraphs = vec![p];
                let geom = Geometry {
                    preset: "chevron".into(),
                    fill: Color::rgb(18, 111, 130).into(),
                    text,
                    ..Default::default()
                };
                let f = Frame::new(
                    shape.frame.x + index as i64 * width,
                    shape.frame.y,
                    width * 97 / 100,
                    shape.frame.height,
                );
                let card = Shape::new(shape.id, "", f, ShapeKind::Geometry(geom));
                if let ShapeKind::Geometry(g) = &card.kind {
                    self.geometry(canvas, slide, &card, g, number);
                }
            }
            return;
        }
        self.painter().shape(canvas, geometry, &place(&shape.frame));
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
            draw_text(canvas, &text);
        }
    }

    /// An empty placeholder: its dashed outline, and its prompt in grey.
    fn prompt(
        &self,
        canvas: &mut impl ShapeCanvas,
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
            draw_text(canvas, &text);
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
        let defaults = defaults_of(self.presentation.theme(), slide, shape);
        let shrink = shape.placeholder.is_some_and(|p| shrinks(p.kind));
        let painter = self.painter();
        Some(painter.shape_text(scale, geometry, &frame, &defaults, number, shrink))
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
        let painter = self.painter();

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
                let defaults = table_defaults(theme, look.text(r), cell);
                let text = painter.layout(&cell.text, &defaults, width, number, scale, 1.0);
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

    fn table(&self, canvas: &mut impl ShapeCanvas, shape: &Shape, table: &Table, number: usize) {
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
            pictures: &Loaded::of(self.presentation.images(), canvas, shape.fills()),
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
        let size = (table.rows.len(), table.columns.len());
        for &(r, c, cell) in &cells {
            let bounds = grid.bounds(r, c, cell);
            let rows = r..(r + cell.row_span.max(1) as usize).min(size.0);
            let columns = c..(c + cell.column_span.max(1) as usize).min(size.1);
            grid.look
                .stroke_cell(canvas.canvas(), bounds, (rows, columns), size);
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
        ShapeKind::Table(table) => {
            let style = TableLook::of(theme, table).text(1);
            table_defaults(theme, style, &TableCell::default())
        }
        _ => defaults_of(theme, slide, shape),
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
    let style = TableLook::of(theme, table).text(row);
    let plain = TableCell::default();
    let cell = table.cell(row, column).unwrap_or(&plain);
    box_style(format, &table_defaults(theme, style, cell), 0)
}

/// Body text by level, as Kernova's master sizes it.
const BODY_SIZES: [f32; 9] = [28.0, 24.0, 20.0, 18.0, 18.0, 18.0, 18.0, 18.0, 18.0];
/// The size of text outside placeholders.
const OTHER_SIZE: f32 = 18.0;

/// Text outside placeholders.
fn plain_defaults(theme: &Theme) -> TextDefaults {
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

/// A table cell's text where it sets nothing: the colour and weight its
/// table's style gives its row, `style`; on a fill of the cell's own, the
/// theme's text colour that can be read there.
fn table_defaults(theme: &Theme, style: (Color, bool), cell: &TableCell) -> TextDefaults {
    let own = cell.fill.as_ref();
    let color = own.and_then(|fill| theme.text_color_on(fill));
    TextDefaults {
        color: color.unwrap_or(style.0),
        bold: style.1,
        ..plain_defaults(theme)
    }
}

/// A shape's text, by its placeholder and its slide's layout.
fn defaults_of(theme: &Theme, slide: &Slide, shape: &Shape) -> TextDefaults {
    use PlaceholderKind::*;
    let mut other = plain_defaults(theme);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape_draw::tests::Recorder;
    use kernova_drawing::Paint;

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
}
