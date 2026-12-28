//! Breaking a paragraph into shaped lines.

mod equation;

use super::floating::{Anchor, Anchors, Spans};
use super::markup::Look;
use super::shaped::{char_xs, slice_runs};
use super::{DEFAULT_FONT_SIZE_PT, pt, to_hsla};
use crate::breaking::{self, BreakWidths, Item, LineEnd, can_break_between, is_east_asian};
use crate::fonts::FontBook;
use gpui_kit::{
    Font, FontFeatures, FontStyle, FontWeight, Hsla, LineLayout as GlyphLayout, Pixels,
    ShapedGlyphs, ShapedLine, SharedString, StrikethroughStyle, TextRun, UnderlineStyle,
    WindowTextSystem, px,
};
use kernova_document::{
    Alignment, Document, IMAGE_CHAR, ImageId, LineSpacing, Paragraph, RunProps, StyleId, TableRow,
    TrackedEdit, VerticalAlign,
};
use std::ops::Range;

fn width_scale(width: Option<u16>) -> f32 {
    f32::from(width.unwrap_or(100).clamp(1, 600)) / 100.
}

/// Indent of each list level, matching the DOCX export.
const LIST_INDENT_PT: f32 = 21.0;
/// Distance between default tab stops: two Chinese characters at 10.5 pt.
const TAB_INTERVAL_PT: f32 = 21.0;

/// Break independently into each free span, then join spans on the same
/// baseline. The character positions include the gaps, so mouse hit testing
/// and keyboard navigation still use a single line.
fn wrap_lines(
    items: &[Item],
    widths: BreakWidths,
    spans: &Spans,
    offsets: &[usize],
    splits: &mut Vec<usize>,
) -> Vec<breaking::BrokenLine> {
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let line = if let Some(row) = spans.rows.get(&lines.len()) {
            let fit = |slot: &Range<Pixels>, start| {
                let available = BreakWidths {
                    first: f32::from(slot.end - slot.start),
                    first_offset: if lines.is_empty() {
                        widths.first_offset
                    } else {
                        0.
                    },
                    ..widths
                };
                breaking::break_line(items, start, available, true)
            };
            let mut part = fit(&row[0], start);
            for slot in &row[1..] {
                if part.end >= items.len() || part.ends_with != LineEnd::Wrap {
                    break;
                }
                let next = fit(slot, part.end);
                let x = f32::from(slot.start - row[0].start);
                splits.push(offsets[part.end]);
                part.xs.pop();
                part.xs
                    .extend(next.xs.into_iter().map(|advance| x + advance));
                part.end = next.end;
                part.ends_with = next.ends_with;
                part.width = x + next.width;
            }
            part
        } else {
            breaking::break_line(items, start, widths, lines.is_empty())
        };
        start = line.end;
        let done = start == items.len() && line.ends_with == LineEnd::Wrap;
        lines.push(line);
        if done {
            return lines;
        }
    }
}

/// Text on a line in one font size, as glyphs.
///
/// This keeps the glyphs themselves rather than GPUI's `ShapedLine`, which
/// is some kilobytes whatever it holds, and which could not be drawn at
/// another zoom than the one it was shaped at.
#[derive(Debug)]
pub struct TextPiece {
    /// Start, relative to the line's left edge.
    pub x: Pixels,
    /// The bytes it shows, of the paragraph's text or of the marker's.
    pub range: Range<usize>,
    /// The glyphs, placed from `x`; their indices count from the start of
    /// `range`.
    pub glyphs: GlyphLayout,
    /// Horizontal stretch of the ink. Positions above already include both
    /// this stretch and the extra space between characters.
    pub width_scale: f32,
    /// The colors, highlights and lines of the text in `range`.
    pub runs: Vec<TextRun>,
    /// Raises the text above the baseline (superscript) or below it.
    pub baseline_shift: Pixels,
    /// What it shows in place of the text in `range`: a field's value.
    pub shown: Option<SharedString>,
    /// Which of its text, counted like the glyphs, has its lines twice, as
    /// it was moved.
    pub moved: Vec<Range<usize>>,
}

impl TextPiece {
    /// What it shows of a paragraph's text.
    pub fn text<'a>(&'a self, paragraph: &'a str) -> &'a str {
        match &self.shown {
            Some(shown) => shown,
            None => &paragraph[self.range.clone()],
        }
    }

    pub(crate) fn new(x: Pixels, shaped: &ShapedLine, runs: Vec<TextRun>) -> Self {
        TextPiece {
            x,
            range: 0..shaped.len(),
            width_scale: 1.,
            glyphs: GlyphLayout {
                font_size: shaped.font_size,
                width: shaped.width,
                ascent: shaped.ascent,
                descent: shaped.descent,
                runs: shaped.runs.clone(),
                len: shaped.len,
            },
            runs,
            baseline_shift: px(0.),
            shown: None,
            moved: Vec::new(),
        }
    }

    /// Convert the positions back to the painter's coordinates. The
    /// horizontal transform then scales the outlines exactly once, keeping
    /// tracking, justification, selection and hit testing in agreement.
    pub(crate) fn before_stretch(&self, zoom: f32, screen: bool) -> GlyphLayout {
        let mut runs = self.glyphs.runs.clone();
        for run in &mut runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                glyph.position *= zoom;
                // GPUI draws color emoji outside the glyph transform.
                if !(screen && glyph.is_emoji) {
                    glyph.position.x /= self.width_scale;
                }
            }
            run.glyphs = ShapedGlyphs::from_vec(glyphs);
        }
        GlyphLayout {
            font_size: self.glyphs.font_size * zoom,
            width: self.glyphs.width * zoom / self.width_scale,
            ascent: self.glyphs.ascent * zoom,
            descent: self.glyphs.descent * zoom,
            len: self.glyphs.len,
            runs,
        }
    }

    /// Where the text that was [moved](Self::moved) is, from the piece's
    /// start.
    pub fn moved_stretches(&self) -> impl Iterator<Item = Range<Pixels>> {
        let moved = self.moved.iter();
        moved.map(|moved| self.x_from(moved.start)..self.x_from(moved.end))
    }

    /// The stretches of its text that `look` says the same of, and what it
    /// says: from where to where, counted from the piece's start. Text that
    /// it says nothing of is left out.
    pub fn stretches<T: PartialEq>(
        &self,
        look: impl Fn(&TextRun) -> Option<T>,
    ) -> Vec<(Range<Pixels>, T)> {
        let mut stretches: Vec<(Range<usize>, T)> = Vec::new();
        let mut end = 0;
        for run in &self.runs {
            let start = end;
            end += run.len;
            let Some(look) = look(run) else { continue };
            match stretches.last_mut() {
                Some((last, same)) if last.end == start && *same == look => last.end = end,
                _ => stretches.push((start..end, look)),
            }
        }
        stretches
            .into_iter()
            .map(|(range, look)| (self.x_from(range.start)..self.x_from(range.end), look))
            .collect()
    }

    /// Where the text from `offset` on starts.
    fn x_from(&self, offset: usize) -> Pixels {
        self.glyphs
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .filter(|glyph| glyph.index >= offset)
            .map(|glyph| glyph.position.x)
            .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(self.glyphs.width)
    }

    /// Moves the glyphs from each of `gaps` on, byte offsets like those of
    /// the glyphs, right by `each`.
    fn spread(&mut self, gaps: &[usize], each: Pixels) {
        if gaps.is_empty() {
            return;
        }
        for run in &mut self.glyphs.runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                let before = gaps.partition_point(|gap| *gap <= glyph.index);
                glyph.position.x += each * before as f32;
            }
            run.glyphs = ShapedGlyphs::from_vec(glyphs);
        }
        self.glyphs.width += each * gaps.len() as f32;
    }
}

/// A list item's bullet or number.
#[derive(Debug)]
pub struct Marker {
    pub text: SharedString,
    /// Its glyphs, with their `x` from the content area's left edge.
    pub piece: TextPiece,
}

/// An inline image laid out on a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedImage {
    /// Byte offset of this occurrence in the laid-out paragraph.
    pub offset: usize,
    pub image: ImageId,
    /// Distance from the line's start to the image's left edge.
    pub x: Pixels,
    pub width: Pixels,
    pub height: Pixels,
    /// Set if it was put in or taken out, and that is to show.
    pub mark: Option<ImageMark>,
}

/// How an image shows that it is a tracked change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageMark {
    /// The colour of who made it.
    pub color: Hsla,
    pub is_deleted: bool,
}

/// One visual line of a paragraph.
#[derive(Debug)]
pub struct LineLayout {
    pub(super) cell_gap: Pixels,
    /// Horizontal interval before alignment or wrapping, in the column.
    pub(super) indents: Range<Pixels>,
    /// Bytes of the paragraph on this line, including a break character
    /// that ends it.
    pub range: Range<usize>,
    /// Distance from the content area's left edge to the line's start.
    pub left: Pixels,
    /// Each character boundary on the line and its x position from `left`,
    /// ending with `range.end`.
    pub positions: Vec<(usize, Pixels)>,
    pub pieces: Vec<TextPiece>,
    /// The inline images on the line, standing on its baseline.
    pub images: Vec<PlacedImage>,
    pub ascent: Pixels,
    pub descent: Pixels,
    /// Height including line spacing.
    pub height: Pixels,
    /// Distance from the line's top to its baseline.
    pub baseline: Pixels,
    pub ends_with: LineEnd,
    /// Whether anything on it is a tracked change, or was left out as one.
    pub is_changed: bool,
}

impl LineLayout {
    /// The x position of a character boundary, from `left`.
    pub fn x_of(&self, offset: usize) -> Pixels {
        match self
            .positions
            .binary_search_by_key(&offset, |&(offset, _)| offset)
        {
            Ok(index) => self.positions[index].1,
            Err(0) => self.positions.first().map_or(px(0.), |p| p.1),
            Err(index) => self.positions[index - 1].1,
        }
    }

    /// The x position after the line's last character.
    pub fn end_x(&self) -> Pixels {
        self.positions.last().map_or(px(0.), |p| p.1)
    }
}

/// A paragraph laid out into lines.
#[derive(Debug, Default)]
pub struct ParagraphLayout {
    pub(super) anchors: Anchors,
    pub(crate) column_x: Pixels,
    pub(super) cell_height: Pixels,
    pub(super) column_width: Pixels,
    pub(super) wrapped: bool,
    pub lines: Vec<LineLayout>,
    /// Width left for inline objects after indents, column gaps and cell padding.
    pub available_width: Pixels,
    pub space_before: Pixels,
    pub space_after: Pixels,
    pub page_break_before: bool,
    pub keep_with_next: bool,
    pub keep_lines: bool,
    pub widow_control: bool,
    /// The list marker, placed on the first line's baseline.
    pub marker: Option<Marker>,
    /// Where a horizontal rule goes across, from the content area's left
    /// edge, if the paragraph is drawn as one.
    pub rule: Option<Range<Pixels>>,
    /// The paragraph's text, which the lines' ranges are of.
    pub text: SharedString,
}

impl ParagraphLayout {
    /// The lines from `from` on that may go on one page: up to a page break,
    /// if there is one.
    pub(super) fn unbroken(&self, from: usize) -> Range<usize> {
        let broken = (self.lines.iter().skip(from))
            .position(|line| matches!(line.ends_with, LineEnd::PageBreak | LineEnd::ColumnBreak))
            .map(|at| from + at + 1);
        // A line always follows a page break, if only an empty one.
        from..broken.unwrap_or(self.lines.len()).min(self.lines.len())
    }

    pub(super) fn lines_height(&self) -> Pixels {
        self.height_of(0..self.lines.len())
    }

    pub(super) fn height_of(&self, lines: Range<usize>) -> Pixels {
        self.lines[lines].iter().map(|line| line.height).sum()
    }

    /// Marks the lines that a tracked change is on.
    pub(super) fn mark_changed(&mut self, changed: &Range<usize>) {
        let last = self.lines.len() - 1;
        for (index, line) in self.lines.iter_mut().enumerate() {
            let Range { start, end } = line.range;
            let is_at_end = index == last && changed.end >= end;
            let is_on = changed.start < end && changed.end.max(changed.start + 1) > start;
            line.is_changed |= is_on || is_at_end;
        }
    }

    /// Moves the text right by `x`, as for a table cell.
    pub(super) fn shift(&mut self, x: Pixels) {
        self.column_x += x;
        for line in &mut self.lines {
            line.left += x;
        }
        if let Some(marker) = &mut self.marker {
            marker.piece.x += x;
        }
        if let Some(rule) = &mut self.rule {
            *rule = rule.start + x..rule.end + x;
        }
    }
}

/// The ascent and descent of text with `props` in `paragraph`, as a line of
/// it would measure: for the caret before such text is typed.
pub fn text_metrics(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    paragraph: &Paragraph,
    props: &RunProps,
) -> (Pixels, Pixels) {
    let context = Context {
        doc,
        fonts,
        text_system,
        look: &Look::default(),
        row: None,
        width: px(0.),
        height: px(0.),
    };
    context.font_metrics(&context.text_style(paragraph, props))
}

/// What paragraphs are laid out with.
#[derive(Clone, Copy)]
pub(super) struct Context<'a> {
    pub doc: &'a Document,
    pub fonts: &'a FontBook,
    pub text_system: &'a WindowTextSystem,
    /// How tracked changes show.
    pub look: &'a Look,
    /// The row of a table that what is laid out is in, if that shows as one
    /// that was put in or taken out.
    pub row: Option<&'a TableRow>,
    /// The width of what they are in: the page's text or a table cell.
    pub width: Pixels,
    /// The most height an image can take.
    pub height: Pixels,
}

/// Resolved character formatting, ready for shaping.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextStyle {
    typography: Option<std::sync::Arc<kernova_document::Typography>>,
    size: Pixels,
    latin: Font,
    east_asian: Font,
    color: Hsla,
    background: Option<Hsla>,
    /// The lines under and through it, by their colour.
    underline: Option<Hsla>,
    strikethrough: Option<Hsla>,
    /// Whether it was moved, so that its lines are double.
    is_moved: bool,
    baseline_shift: Pixels,
}

impl TextStyle {
    fn run(&self, font: &Font, len: usize) -> TextRun {
        TextRun {
            len,
            font: font.clone(),
            color: self.color,
            background_color: self.background,
            underline: self.underline.map(|color| UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: self.strikethrough.map(|color| StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
        }
    }

    fn same_look(&self, other: &TextStyle) -> bool {
        self.color == other.color
            && self.background == other.background
            && self.underline == other.underline
            && self.strikethrough == other.strikethrough
            && self.is_moved == other.is_moved
    }
}

/// A stretch of a paragraph shaped in one call: same font size, no control
/// characters.
struct Segment {
    range: Range<usize>,
    size: Pixels,
    baseline_shift: Pixels,
    runs: Vec<TextRun>,
    /// Which of its text was moved, from its start.
    moved: Vec<Range<usize>>,
    /// The style of the last run, to decide whether the next character joins
    /// it.
    last_style: TextStyle,
    last_font: Font,
}

impl Segment {
    /// Takes in that text of the paragraph was moved.
    fn add_moved(&mut self, text: Range<usize>) {
        let text = text.start - self.range.start..text.end - self.range.start;
        match self.moved.last_mut() {
            Some(last) if last.end == text.start => last.end = text.end,
            _ => self.moved.push(text),
        }
    }

    /// Which of a part of it was moved, from the part's start.
    fn moved_in(&self, part: Range<usize>) -> Vec<Range<usize>> {
        let within = self.moved.iter().map(|moved| {
            let (start, end) = (moved.start.max(part.start), moved.end.min(part.end));
            start.saturating_sub(part.start)..end.saturating_sub(part.start)
        });
        within.filter(|moved| moved.start < moved.end).collect()
    }
}

/// What a field shows, shaped.
struct ShapedField {
    /// Where the field is in the paragraph's text.
    offset: usize,
    text: SharedString,
    shaped: ShapedLine,
    runs: Vec<TextRun>,
    style: TextStyle,
}

impl Context<'_> {
    pub(super) fn text_style(&self, paragraph: &Paragraph, run: &RunProps) -> TextStyle {
        let props = self.doc.effective_run_props(paragraph, run);
        let full_size = pt(props.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT));
        let (size, baseline_shift) = match props.vertical_align {
            Some(VerticalAlign::Superscript) => (full_size * 0.65, full_size * 0.35),
            Some(VerticalAlign::Subscript) => (full_size * 0.65, full_size * -0.15),
            _ => (full_size, px(0.)),
        };
        let weight = if props.bold == Some(true) {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        let style = if props.italic == Some(true) {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        let font = |family: SharedString| Font {
            family,
            features: FontFeatures::default(),
            fallbacks: self.fonts.fallbacks.clone(),
            weight,
            style,
        };
        // Text says who put it in by its colour and the line under it, and
        // who took it out by the line through it. If only that was done, by
        // its colour too.
        let color = props.color.map_or(gpui_kit::black(), to_hsla);
        let by = |edit: Option<&TrackedEdit>| Some(self.look.color_of(edit?));
        let (inserted, deleted) = self.edits(run);
        let (inserted_by, deleted_by) = (by(inserted), by(deleted));
        let tracked = inserted_by.or(deleted_by);
        let is_moved =
            |edit: Option<&TrackedEdit>| edit.is_some_and(|edit| self.look.is_moved(edit));
        let color = tracked.unwrap_or(color);
        let line = |is_set: Option<bool>| (is_set == Some(true)).then_some(color);
        let extra = props.typography.as_deref();
        let rise = pt(extra.map_or(0., |e| e.rise_half_points as f32 / 2.));
        let (size, baseline_shift) = if extra.is_some_and(|e| e.drop_cap) {
            (size * 2., baseline_shift - size)
        } else {
            (size, baseline_shift + rise)
        };
        TextStyle {
            typography: props.typography.clone(),
            size,
            latin: font(self.fonts.latin(props.font_family.as_deref())),
            east_asian: font(
                self.fonts
                    .east_asian(props.font_family_east_asia.as_deref()),
            ),
            color,
            background: props.highlight.map(to_hsla),
            underline: inserted_by.or_else(|| line(props.underline)),
            strikethrough: deleted_by.or_else(|| line(props.strikethrough)),
            is_moved: is_moved(inserted) || is_moved(deleted),
            baseline_shift,
        }
    }

    /// Who put text in, and who took it out: that alone, or the row of a
    /// table that it is in.
    fn edits<'b>(
        &'b self,
        run: &'b RunProps,
    ) -> (Option<&'b TrackedEdit>, Option<&'b TrackedEdit>) {
        let of_row = |edit: fn(&TableRow) -> Option<&TrackedEdit>| edit(self.row?);
        (
            run.inserted().or(of_row(TableRow::inserted)),
            run.deleted().or(of_row(TableRow::deleted)),
        )
    }

    /// How an image shows that it was put in or taken out.
    fn image_mark(&self, paragraph: &Paragraph, offset: usize) -> Option<ImageMark> {
        let (inserted, deleted) = self.edits(run_at(paragraph, offset)?);
        let edit = deleted.or(inserted)?;
        Some(ImageMark {
            color: self.look.color_of(edit),
            is_deleted: deleted.is_some(),
        })
    }

    pub(super) fn layout_paragraph(
        &self,
        paragraph: &Paragraph,
        marker: Option<&str>,
        fields: &[SharedString],
        spans: Option<&Spans>,
        body: bool,
    ) -> ParagraphLayout {
        let mut props = self.doc.effective_paragraph_props(paragraph);
        let first_detail = paragraph
            .runs
            .first()
            .and_then(|r| r.props.typography.as_deref());
        let vertical = first_detail.is_some_and(|t| t.vertical)
            || paragraph
                .cell
                .and_then(|cell| self.doc.table(cell.table))
                .is_some_and(|grid| grid.margin.is_some() && grid.columns.len() == 1)
                && fields.is_empty()
                && paragraph.images().next().is_none();
        if vertical {
            props.indent_left = None;
            props.indent_right = None;
            props.first_line_indent = None;
            props.alignment = Some(Alignment::Center);
        }
        let mut left = pt(props.indent_left.unwrap_or(0.0));
        let right = pt(props.indent_right.unwrap_or(0.0));
        let mut first_line = pt(props.first_line_indent.unwrap_or(0.0));
        let (segments, styles) = self.segments(paragraph);

        // A list item's marker sits in the hanging indent before `left`, and
        // its text starts at `left` on every line, as Word lays it out. A
        // marker wider than the indent pushes the first line's text right.
        let mut marker_piece = None;
        if let Some(list) = paragraph.list {
            left += pt(LIST_INDENT_PT * (f32::from(list.level) + 1.0));
            let hanging = match paragraph.props.first_line_indent {
                Some(indent) if indent < 0.0 => pt(-indent),
                _ => pt(LIST_INDENT_PT),
            };
            first_line = px(0.);
            if let Some(marker) = marker {
                let (shaped, runs) =
                    self.shape_marker(marker, &styles[style_index_at(&styles, 0)].1);
                let gap = shaped.font_size * 0.4;
                let needed = shaped.width() + gap;
                if needed > hanging {
                    first_line = needed - hanging;
                }
                marker_piece = Some(Marker {
                    text: shaped.text.clone(),
                    piece: TextPiece::new(left - hanging, &shaped, runs),
                });
            }
        }
        let available = (self.width - left - right).max(px(1.));
        let alignment = props.alignment.unwrap_or_default();

        let text = paragraph.text();
        // Images too large for the page shrink to fit, keeping their shape.
        let mut anchors = Anchors::new();
        let images: Vec<(usize, PlacedImage)> = paragraph
            .images()
            .filter(|&(offset, image)| {
                if body && image.placement.is_some() {
                    let outline = run_at(paragraph, offset)
                        .and_then(|run| run.wrap_polygon.as_ref())
                        .and_then(|poly| kernova_ooxml::wrap::Contour::from_polygon(poly.points()))
                        .map(std::sync::Arc::new);
                    anchors.push(Anchor {
                        offset,
                        image,
                        mark: self.image_mark(paragraph, offset),
                        outline,
                    });
                    false
                } else {
                    true
                }
            })
            .map(|(offset, image)| {
                let (mut width, mut height) = (pt(image.width), pt(image.height));
                let fit = (available / width.max(px(0.01)))
                    .min(self.height.max(px(1.)) / height.max(px(0.01)))
                    .min(1.0);
                width *= fit;
                height *= fit;
                (
                    offset,
                    PlacedImage {
                        offset,
                        image: image.image,
                        x: px(0.),
                        width,
                        height,
                        mark: None,
                    },
                )
            })
            .collect();
        let fields = self.shape_fields(paragraph, fields);
        let field_at = |offset: usize| {
            let index = fields.binary_search_by_key(&offset, |field| field.offset);
            Some(&fields[index.ok()?])
        };
        let image_at = |offset: usize| {
            images
                .binary_search_by_key(&offset, |(at, _)| *at)
                .ok()
                .map(|ix| images[ix].1)
        };
        let shaped: Vec<ShapedLine> = segments
            .iter()
            .map(|segment| {
                self.text_system.shape_line(
                    SharedString::from(text[segment.range.clone()].to_owned()),
                    segment.size,
                    &segment.runs,
                    None,
                )
            })
            .collect();

        // A formula wraps as one object. Keep the source bytes available
        // for search, copy, and cursor movement within the expression.
        let mut equations = std::collections::BTreeMap::new();
        if !vertical {
            for segment in &segments {
                if let Some(math) = self.equation(segment, &text[segment.range.clone()], available)
                {
                    equations.insert(segment.range.start, math);
                }
            }
        }
        let mut items = Vec::with_capacity(text.len());
        let mut offsets = Vec::with_capacity(text.len() + 1);
        let mut segment_index = 0;
        let mut segment_xs: Vec<f32> = Vec::new();
        let mut segment_char = 0;
        for (offset, ch) in text.char_indices() {
            while segment_index < segments.len() && segments[segment_index].range.end <= offset {
                segment_index += 1;
                segment_xs.clear();
            }
            let in_segment = segments
                .get(segment_index)
                .is_some_and(|segment| segment.range.contains(&offset));
            if in_segment {
                let start = segments[segment_index].range.start;
                if let Some(formula) = equations.get(&start) {
                    if start == offset {
                        offsets.push(offset);
                        items.push(Item {
                            ch: IMAGE_CHAR,
                            advance: f32::from(formula.width),
                        });
                    }
                    continue;
                }
            }
            offsets.push(offset);
            let advance = if in_segment {
                let segment = &segments[segment_index];
                if segment_xs.is_empty() {
                    segment_xs = char_xs(&shaped[segment_index], &text[segment.range.clone()]);
                    segment_char = 0;
                }
                let advance = segment_xs[segment_char + 1] - segment_xs[segment_char];
                segment_char += 1;
                if let Some(t) = segment.last_style.typography.as_deref() {
                    let scaled = advance * width_scale(t.width);
                    (scaled + f32::from(pt(t.spacing_twips as f32 / 20.))).max(0.)
                } else {
                    advance
                }
            } else if let Some(field) = field_at(offset) {
                // Lines break around it as around the text it shows.
                items.push(Item {
                    ch: field.text.chars().next().unwrap_or(ch),
                    advance: f32::from(field.shaped.width()),
                });
                continue;
            } else {
                image_at(offset).map_or(0.0, |image| f32::from(image.width))
            };
            items.push(Item { ch, advance });
        }
        offsets.push(text.len());

        let widths = BreakWidths {
            first: f32::from(available - first_line),
            rest: f32::from(available),
            first_offset: f32::from(first_line),
            tab_interval: f32::from(pt(TAB_INTERVAL_PT)),
        };
        // A narrow margin note runs down the page. Keep the byte offsets
        // of the original text for selection and editing.
        let mut splits = Vec::new();
        let mut initial = Spans::default();
        let drop_cap = first_detail.is_some_and(|t| t.drop_cap) && !vertical && !items.is_empty();
        let spans = if drop_cap && spans.is_none() {
            let start = (left + px(items[0].advance) + pt(2.)).min(self.width - right - px(1.));
            initial.rows.insert(1, vec![start..self.width - right]);
            Some(&initial)
        } else {
            spans
        };
        let broken = if vertical && !items.is_empty() {
            items
                .iter()
                .enumerate()
                .map(|(index, item)| breaking::BrokenLine {
                    start: index,
                    end: index + 1,
                    xs: vec![0., item.advance],
                    width: item.advance,
                    ends_with: LineEnd::Wrap,
                })
                .collect()
        } else if let Some(spans) = spans {
            wrap_lines(&items, widths, spans, &offsets, &mut splits)
        } else {
            breaking::break_lines(&items, widths)
        };
        let line_count = broken.len();

        let mut cursors: Vec<_> = shaped.iter().map(ShapedLine::cursor).collect();
        let mut cursor_at = vec![0usize; shaped.len()];
        let line_spacing = props.line_spacing.unwrap_or(LineSpacing::Multiple(1.0));
        let mut lines = Vec::with_capacity(line_count);

        for (line_index, line) in broken.iter().enumerate() {
            let is_first = line_index == 0;
            let is_last = line_index + 1 == line_count;
            let byte_range = offsets[line.start]..offsets[line.end];
            let indent = left + if is_first { first_line } else { px(0.) };
            let indents = indent..self.width - right;
            let slots = spans.and_then(|all| all.rows.get(&line_index));
            let start = slots.and_then(|s| s.first()).unwrap_or(&indents);
            let line_available = start.end - start.start;
            if is_first && let Some(marker) = &mut marker_piece {
                marker.piece.x += start.start - indent;
            }
            let width = px(line.width);
            let slack = (line_available - width).max(px(0.));
            let justify =
                alignment == Alignment::Justify && line.ends_with == LineEnd::Wrap && !is_last;
            let shift = match alignment {
                Alignment::Center => slack / 2.,
                Alignment::Right => slack,
                _ => px(0.),
            };
            let line_left = start.start + shift;

            // Justification spreads the slack over the places a line could
            // break, which in Chinese text is between every two characters.
            let mut gaps = Vec::new();
            if justify {
                let content_end = (line.start..line.end)
                    .rev()
                    .find(|&k| {
                        let ch = items[k].ch;
                        breaking::classify(ch) != breaking::CharClass::Space && !ch.is_control()
                    })
                    .map_or(line.start, |k| k + 1);
                for k in line.start + 1..content_end {
                    if can_break_between(items[k - 1].ch, items[k].ch) {
                        gaps.push(k);
                    }
                }
            }
            let per_gap = if gaps.is_empty() {
                0.0
            } else {
                f32::from(slack) / gaps.len() as f32
            };
            let mut gap_count = 0;
            let mut positions = Vec::with_capacity(line.end - line.start + 1);
            for k in line.start..=line.end {
                while gap_count < gaps.len() && gaps[gap_count] <= k {
                    gap_count += 1;
                }
                let x = line.xs[k - line.start] + per_gap * gap_count as f32;
                positions.push((offsets[k], px(x)));
                if k < line.end
                    && let Some(eq) = equations.get(&offsets[k])
                {
                    let source = &text[offsets[k]..offsets[k + 1]];
                    let count = source.chars().count() as f32;
                    for (index, (byte, _)) in source.char_indices().enumerate().skip(1) {
                        positions
                            .push((offsets[k] + byte, px(x) + eq.width * (index as f32 / count)));
                    }
                }
            }
            let x_at = |offset: usize| {
                positions
                    .binary_search_by_key(&offset, |&(o, _)| o)
                    .map_or_else(
                        |i| positions[i.min(positions.len() - 1)].1,
                        |i| positions[i].1,
                    )
            };

            let gap_offsets: Vec<usize> = gaps.iter().map(|&k| offsets[k]).collect();
            let mut pieces = Vec::new();
            for (index, segment) in segments.iter().enumerate() {
                let from = segment.range.start.max(byte_range.start);
                let to = segment.range.end.min(byte_range.end);
                if from >= to {
                    continue;
                }
                if let Some(mut math) = equations.remove(&from) {
                    for part in &mut math.parts {
                        part.x += x_at(from);
                        part.baseline_shift += segment.baseline_shift;
                    }
                    pieces.extend(math.parts);
                    continue;
                }
                // Separate pieces keep underlines, highlights and glyphs
                // out of the gap between spans on the same baseline.
                let mut from = from;
                let first = splits.partition_point(|&at| at <= from);
                for to in splits[first..]
                    .iter()
                    .copied()
                    .take_while(|&at| at < to)
                    .chain([to])
                {
                    let start = segment.range.start;
                    if cursor_at[index] < from - start {
                        cursors[index].take_until(from - start);
                    }
                    let shaped = cursors[index].take_until(to - start);
                    cursor_at[index] = to - start;
                    let mut piece = TextPiece {
                        range: from..to,
                        baseline_shift: segment.baseline_shift,
                        moved: segment.moved_in(from - start..to - start),
                        ..TextPiece::new(
                            x_at(from),
                            &shaped,
                            slice_runs(&segment.runs, from - start..to - start),
                        )
                    };
                    let inside: Vec<usize> = gap_offsets
                        .iter()
                        .filter(|&&gap| gap > from && gap < to)
                        .map(|gap| gap - from)
                        .collect();
                    let style = &segment.last_style;
                    if let Some(t) = style.typography.as_deref()
                        && (t.width.is_some() || t.spacing_twips != 0)
                    {
                        piece.width_scale = width_scale(t.width);
                        for run in &mut piece.glyphs.runs {
                            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
                            for g in &mut glyphs {
                                g.position.x = x_at(from + g.index) - x_at(from);
                            }
                            run.glyphs = ShapedGlyphs::from_vec(glyphs);
                        }
                        piece.glyphs.width = x_at(to) - x_at(from);
                    } else {
                        piece.spread(&inside, px(per_gap));
                    }
                    if let Some(ruby) = style
                        .typography
                        .as_deref()
                        .and_then(|t| t.ruby.as_ref())
                        .filter(|text| !text.is_empty() && from == segment.range.start)
                    {
                        let runs = vec![style.run(&style.latin, ruby.len())];
                        let text = SharedString::from(ruby.clone());
                        let mut label = self.text_system.shape_line(
                            text.clone(),
                            style.size * 0.48,
                            &runs,
                            None,
                        );
                        let limit = piece.glyphs.width * 1.15;
                        if label.width > limit && limit > px(0.) {
                            label = self.text_system.shape_line(
                                text.clone(),
                                (style.size * 0.48 * (limit / label.width)).max(px(3.)),
                                &runs,
                                None,
                            );
                        }
                        pieces.push(TextPiece {
                            range: from..to,
                            baseline_shift: piece.baseline_shift
                                + piece.glyphs.ascent
                                + label.descent,
                            shown: Some(text),
                            ..TextPiece::new(
                                piece.x + (piece.glyphs.width - label.width) / 2.,
                                &label,
                                runs,
                            )
                        });
                    }
                    pieces.push(piece);
                    from = to;
                }
            }

            for field in &fields {
                if byte_range.contains(&field.offset) {
                    pieces.push(TextPiece {
                        range: field.offset..field.offset + IMAGE_CHAR.len_utf8(),
                        baseline_shift: field.style.baseline_shift,
                        shown: Some(field.text.clone()),
                        moved: (field.style.is_moved)
                            .then_some(0..field.text.len())
                            .into_iter()
                            .collect(),
                        ..TextPiece::new(x_at(field.offset), &field.shaped, field.runs.clone())
                    });
                }
            }
            if !fields.is_empty() {
                pieces.sort_by_key(|piece| piece.range.start);
            }

            let line_images: Vec<PlacedImage> = images
                .iter()
                .filter(|(offset, _)| byte_range.contains(offset))
                .map(|(offset, image)| PlacedImage {
                    x: x_at(*offset),
                    mark: self.image_mark(paragraph, *offset),
                    ..*image
                })
                .collect();
            let (ascent, descent) = if pieces.is_empty() {
                let style = &styles[style_index_at(&styles, byte_range.start)].1;
                self.font_metrics(style)
            } else {
                pieces
                    .iter()
                    .fold((px(0.), px(0.)), |(ascent, descent), piece| {
                        if drop_cap && piece.range.start == 0 {
                            return (
                                ascent.max(piece.glyphs.ascent / 2.),
                                descent.max(piece.glyphs.descent / 2.),
                            );
                        }
                        let shift = piece.baseline_shift;
                        (
                            ascent.max(piece.glyphs.ascent + shift.max(px(0.))),
                            descent.max(piece.glyphs.descent - shift.min(px(0.))),
                        )
                    })
            };
            let text_height = ascent + descent;
            let ascent = line_images
                .iter()
                .fold(ascent, |ascent, image| ascent.max(image.height));
            let natural = ascent + descent;
            let height = match line_spacing {
                _ if vertical => width.max(px(1.)),
                // Extra leading follows the text size. A tall inline
                // picture expands the line only as much as it needs.
                LineSpacing::Multiple(multiple) if !line_images.is_empty() => {
                    natural.max(text_height * multiple.max(0.1))
                }
                LineSpacing::Multiple(multiple) => natural * multiple.max(0.1),
                LineSpacing::Exact(points) => pt(points),
                LineSpacing::AtLeast(points) => natural.max(pt(points)),
            };
            lines.push(LineLayout {
                cell_gap: spans
                    .and_then(|all| all.gaps.get(&line_index))
                    .copied()
                    .unwrap_or_default(),
                indents,
                range: byte_range,
                left: line_left,
                positions,
                pieces,
                images: line_images,
                ascent,
                descent,
                height,
                baseline: (height - natural) / 2. + ascent,
                ends_with: line.ends_with,
                is_changed: false,
            });
        }

        ParagraphLayout {
            anchors,
            column_x: px(0.),
            cell_height: spans.map_or(px(0.), |all| all.cell_height),
            column_width: self.width,
            wrapped: spans.is_some(),
            lines,
            available_width: available,
            space_before: pt(props.space_before.unwrap_or(0.0)),
            space_after: pt(props.space_after.unwrap_or(0.0)),
            page_break_before: props.page_break_before == Some(true),
            keep_with_next: props.keep_with_next == Some(true),
            keep_lines: props.keep_lines == Some(true),
            widow_control: props.widow_control == Some(true),
            marker: marker_piece,
            rule: (paragraph.style == StyleId::HORIZONTAL_RULE).then(|| px(0.)..self.width),
            text: text.into(),
        }
    }

    /// Splits a paragraph into shaping segments, and returns the style of
    /// each run with the offset it starts at.
    fn segments(&self, paragraph: &Paragraph) -> (Vec<Segment>, Vec<(usize, TextStyle)>) {
        let mut segments: Vec<Segment> = Vec::new();
        let mut styles = Vec::new();
        let mut offset = 0;
        for run in &paragraph.runs {
            let style = self.text_style(paragraph, &run.props);
            styles.push((offset, style.clone()));
            // Pictures are drawn, not shaped, and fields are shaped as what
            // they show.
            if run.props.is_object() {
                offset += run.text.len();
                continue;
            }
            for (index, ch) in run.text.char_indices() {
                let at = offset + index;
                let len = ch.len_utf8();
                if ch.is_control() {
                    continue;
                }
                let font = if is_east_asian(ch) {
                    &style.east_asian
                } else {
                    &style.latin
                };
                let joins = segments.last().is_some_and(|segment| {
                    segment.range.end == at
                        && (index > 0 || run.props.content().is_none())
                        && segment.size == style.size
                        && segment.baseline_shift == style.baseline_shift
                        && segment.last_style.typography == style.typography
                });
                if joins {
                    let segment = segments.last_mut().expect("checked above");
                    if style.is_moved {
                        segment.add_moved(at..at + len);
                    }
                    segment.range.end += len;
                    if segment.last_font == *font && segment.last_style.same_look(&style) {
                        if let Some(run) = segment.runs.last_mut() {
                            run.len += len;
                        }
                    } else {
                        segment.runs.push(style.run(font, len));
                        segment.last_font = font.clone();
                        segment.last_style = style.clone();
                    }
                } else {
                    segments.push(Segment {
                        range: at..at + len,
                        size: style.size,
                        baseline_shift: style.baseline_shift,
                        runs: vec![style.run(font, len)],
                        moved: style.is_moved.then_some(0..len).into_iter().collect(),
                        last_style: style.clone(),
                        last_font: font.clone(),
                    });
                }
            }
            offset += run.text.len();
        }
        if styles.is_empty() {
            styles.push((0, self.text_style(paragraph, &RunProps::default())));
        }
        (segments, styles)
    }

    /// What a paragraph's fields show, given the texts, shaped.
    fn shape_fields(&self, paragraph: &Paragraph, texts: &[SharedString]) -> Vec<ShapedField> {
        let fields = paragraph.fields().zip(texts);
        let shaped = fields.map(|((offset, _), text)| {
            let props = run_at(paragraph, offset).cloned().unwrap_or_default();
            let style = self.text_style(paragraph, &props);
            let (shaped, runs) = self.shape_plain(text, &style);
            ShapedField {
                offset,
                text: text.clone(),
                shaped,
                runs,
                style,
            }
        });
        shaped.collect()
    }

    /// Text in one style, each character in the font for its script, and
    /// its runs.
    pub(super) fn shape_plain(&self, text: &str, style: &TextStyle) -> (ShapedLine, Vec<TextRun>) {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut last_font: Option<&Font> = None;
        for ch in text.chars() {
            let font = if is_east_asian(ch) {
                &style.east_asian
            } else {
                &style.latin
            };
            match runs.last_mut() {
                Some(run) if last_font == Some(font) => run.len += ch.len_utf8(),
                _ => {
                    runs.push(style.run(font, ch.len_utf8()));
                    last_font = Some(font);
                }
            }
        }
        let shaped = self.text_system.shape_line(
            SharedString::from(text.to_owned()),
            style.size,
            &runs,
            None,
        );
        (shaped, runs)
    }

    fn shape_marker(&self, marker: &str, style: &TextStyle) -> (ShapedLine, Vec<TextRun>) {
        let run = TextRun {
            underline: None,
            strikethrough: None,
            background_color: None,
            ..style.run(&style.latin, marker.len())
        };
        let shaped = self.text_system.shape_line(
            SharedString::from(marker.to_owned()),
            style.size,
            std::slice::from_ref(&run),
            None,
        );
        (shaped, vec![run])
    }

    /// The ascent and descent of a line of text in `style`, measured as
    /// lines of text measure theirs: by shaping a Chinese character. The
    /// font's own metrics would not do, since platforms differ in their sign
    /// and in what they include.
    fn font_metrics(&self, style: &TextStyle) -> (Pixels, Pixels) {
        const SAMPLE: &str = "国";
        let run = TextRun {
            underline: None,
            strikethrough: None,
            background_color: None,
            ..style.run(&style.east_asian, SAMPLE.len())
        };
        let shaped = self
            .text_system
            .shape_line(SAMPLE.into(), style.size, &[run], None);
        (shaped.ascent, shaped.descent)
    }
}

/// What the character at an offset is formatted like.
fn run_at(paragraph: &Paragraph, offset: usize) -> Option<&RunProps> {
    let mut end = 0;
    let mut runs = paragraph.runs.iter();
    let run = runs.find(|run| {
        end += run.text.len();
        offset < end
    });
    run.map(|run| &run.props)
}

/// The index of the style in effect at an offset.
fn style_index_at(styles: &[(usize, TextStyle)], offset: usize) -> usize {
    styles
        .iter()
        .rposition(|(start, _)| *start <= offset)
        .unwrap_or(0)
}
