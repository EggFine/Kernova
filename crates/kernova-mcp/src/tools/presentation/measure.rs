//! How much room text takes, near enough to size a text box and to tell an
//! agent, which cannot see the slide, that text runs over. Only the window
//! has the fonts to lay text out.

use super::*;
use kernova_slides::{Bullet, Layout, Placeholder, PlaceholderKind, Spacing, Table, TextBody};

/// What text leaves to Kernova's slide master, as the editor's slide view
/// draws it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Master {
    /// The font size of the first level, and of the others.
    first: f64,
    others: [f64; 8],
    /// Body text, with the master's bullets and space between paragraphs.
    body: bool,
    /// Body text whose first level has no bullet, as a subtitle's.
    plain_first: bool,
    line_spacing: f64,
}

/// Body text by level, from the second.
const BODY_SIZES: [f64; 8] = [24.0, 20.0, 18.0, 18.0, 18.0, 18.0, 18.0, 18.0];
/// The size of text outside placeholders.
const OTHER_SIZE: f64 = 18.0;

impl Master {
    /// For text of a shape on a slide of `layout`.
    pub fn of(layout: Layout, placeholder: Option<Placeholder>) -> Self {
        use PlaceholderKind::*;
        let plain = |size: f64, line_spacing: f64| Master {
            first: size,
            others: [size; 8],
            body: false,
            plain_first: false,
            line_spacing,
        };
        let body = |first: f64, plain_first: bool| Master {
            first,
            others: BODY_SIZES,
            body: true,
            plain_first,
            line_spacing: 0.9,
        };
        match (placeholder.map(|p| p.kind), layout) {
            (None | Some(Header | SlideImage), _) => plain(OTHER_SIZE, 1.0),
            (Some(CenterTitle), _) | (Some(Title), Layout::SectionHeader) => plain(60.0, 0.9),
            (Some(Title), _) => plain(44.0, 0.9),
            (Some(Subtitle), _) | (Some(Body), Layout::SectionHeader) => body(24.0, true),
            (Some(Date | Footer | SlideNumber), _) => plain(12.0, 1.0),
            _ => body(28.0, false),
        }
    }

    /// Whether the layout gives paragraphs at `level` a bullet.
    fn bulleted(&self, level: u8) -> bool {
        self.body && !(level == 0 && self.plain_first)
    }

    /// The font size of text at `level` that has none of its own.
    pub fn size(&self, level: u8) -> f64 {
        match level.checked_sub(1) {
            None => self.first,
            Some(deeper) => self.others[usize::from(deeper).min(7)],
        }
    }
}

/// The room a shape keeps around its text: 0.1 inch at the sides, half
/// that above and below.
const INSET_X: f64 = 7.2;
const INSET_Y: f64 = 3.6;

/// About how tall text is in a shape `width` points wide, in points, with
/// the room around it.
fn text_height(text: &TextBody, master: &Master, width: f64) -> f64 {
    let mut height = 2.0 * INSET_Y;
    for (index, paragraph) in text.paragraphs.iter().enumerate() {
        let size = paragraph
            .runs
            .iter()
            .map(|run| {
                run.format
                    .size
                    .map_or(master.size(paragraph.level), f64::from)
            })
            .reduce(f64::max)
            .unwrap_or(master.size(paragraph.level));
        let bulleted = match &paragraph.bullet {
            Some(bullet) => *bullet != Bullet::None,
            None => master.bulleted(paragraph.level),
        };
        let margin = f64::from(paragraph.level) * 36.0 + if bulleted { 20.0 } else { 0.0 };
        let room = (width - 2.0 * INSET_X - margin).max(size);
        let mut lines = 0.0;
        for line in paragraph.text().split('\n') {
            let long = line.chars().map(char_width).sum::<f64>() * size;
            lines += if text.wrap {
                (long / room).ceil().max(1.0)
            } else {
                1.0
            };
        }
        let line = |spacing: Spacing| match spacing {
            Spacing::Lines(times) => f64::from(times) * size * 1.2,
            Spacing::Points(points) => f64::from(points),
        };
        height += lines
            * paragraph
                .line_spacing
                .map_or(master.line_spacing * size * 1.2, line);
        let before = match (master.body, paragraph.level) {
            (false, _) => 0.0,
            (true, 0) => 10.0,
            (true, _) => 5.0,
        };
        if index > 0 {
            height += paragraph.space_before.map_or(before, line);
        }
        height += paragraph.space_after.map_or(0.0, line);
    }
    height
}

/// About how wide a character is, in ems.
fn char_width(c: char) -> f64 {
    match c {
        '\u{2e80}'.. => 1.0,
        ' ' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' | 'i' | 'j' | 'l' | 'I' => 0.27,
        'm' | 'w' | 'M' | 'W' | '%' | '@' => 0.85,
        'A'..='Z' => 0.62,
        _ => 0.52,
    }
}

/// The height in EMU for a new text box `width` EMU wide to hold `text`.
pub(super) fn text_box_height(text: &TextBody, width: i64) -> i64 {
    let master = Master::of(Layout::Blank, None);
    let height = text_height(text, &master, width as f64 / EMU_PER_POINT);
    (height * EMU_PER_POINT).round() as i64
}

/// About how tall a table is with its rows grown to their text, in EMU.
fn table_height(table: &Table) -> i64 {
    // The columns' left edges.
    let mut edges = vec![0.0];
    for width in &table.columns {
        edges.push(edges.last().copied().unwrap_or(0.0) + *width as f64 / EMU_PER_POINT);
    }
    let covered = table.covered();
    let master = Master::of(Layout::Blank, None);
    table
        .rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            row.cells
                .iter()
                .enumerate()
                .filter(|(c, cell)| !covered[r][*c] && cell.row_span <= 1)
                .map(|(c, cell)| {
                    let end = (c + cell.column_span as usize).min(table.columns.len());
                    let height = text_height(&cell.text, &master, edges[end] - edges[c]);
                    (height * EMU_PER_POINT).round() as i64
                })
                .fold(row.height, i64::max)
        })
        .fold(0, i64::saturating_add)
}

/// Where a shape is, for an answer, and what an agent should know of it:
/// that its text is likely too long for it, or that it leaves the slide.
pub(super) fn placed(presentation: &Presentation, id: ShapeId) -> Value {
    let (Some(shape), Some(slide)) = (presentation.shape(id), presentation.slide_of(id)) else {
        return json!({ "id": id.to_string() });
    };
    let mut entry = frame_info(&shape.frame);
    entry["id"] = json!(id.to_string());
    let mut height = shape.frame.height;
    match &shape.kind {
        ShapeKind::Geometry(geometry)
            if !geometry.text.is_empty() && !is_line(&geometry.preset) =>
        {
            let master = Master::of(slide.layout, shape.placeholder);
            let width = shape.frame.width as f64 / EMU_PER_POINT;
            let needs = text_height(&geometry.text, &master, width) * EMU_PER_POINT;
            // The estimate is a rough one, so a little too much is no
            // matter.
            if needs > shape.frame.height as f64 * 1.1 {
                entry["text_overflows"] = json!({ "needs_about_cm": cm(needs as i64) });
            }
        }
        ShapeKind::Table(table) => {
            height = table_height(table);
            if height > shape.frame.height {
                entry["shown_height_about_cm"] = json!(cm(height));
            }
        }
        _ => {}
    }
    let (x, y, width, height) = bounds(&Frame {
        height,
        ..shape.frame
    });
    let size = presentation.slide_size();
    // A hair past the edge is rounding.
    let slack = 1_800.0;
    if x < -slack
        || y < -slack
        || x + width > size.width as f64 + slack
        || y + height > size.height as f64 + slack
    {
        entry["leaves_slide"] = json!(true);
    }
    entry
}

/// The upright box around a frame as it lies turned: its left, top, width
/// and height, in EMU.
pub(super) fn bounds(frame: &Frame) -> (f64, f64, f64, f64) {
    let (width, height) = (frame.width as f64, frame.height as f64);
    let turn = frame.rotation.to_radians();
    let (sin, cos) = (turn.sin().abs(), turn.cos().abs());
    let across = width * cos + height * sin;
    let down = width * sin + height * cos;
    let (x, y) = (frame.x as f64 + width / 2.0, frame.y as f64 + height / 2.0);
    (x - across / 2.0, y - down / 2.0, across, down)
}

/// A frame by the names the tools take.
pub(super) fn frame_info(frame: &Frame) -> Value {
    let mut info = json!({
        "x_cm": cm(frame.x),
        "y_cm": cm(frame.y),
        "width_cm": cm(frame.width),
        "height_cm": cm(frame.height),
    });
    if frame.rotation != 0.0 {
        info["rotation"] = json!((frame.rotation * 100.0).round() / 100.0);
    }
    if frame.flip_h {
        info["flip_horizontal"] = json!(true);
    }
    if frame.flip_v {
        info["flip_vertical"] = json!(true);
    }
    info
}

/// Gives the text of a shape that stops being a placeholder the sizes the
/// slide's layout gave it, so that it keeps its look.
pub(super) fn own_sizes(shape: &mut Shape, presentation: &Presentation, like: ShapeId) {
    let Some(slide) = presentation.slide_of(like) else {
        return;
    };
    let master = Master::of(slide.layout, shape.placeholder);
    if let Some(text) = shape.text_mut() {
        for paragraph in &mut text.paragraphs {
            let size = master.size(paragraph.level) as f32;
            if master.bulleted(paragraph.level) && paragraph.bullet.is_none() {
                paragraph.bullet = Some(Bullet::dot());
            }
            for run in &mut paragraph.runs {
                run.format.size.get_or_insert(size);
            }
        }
    }
}
