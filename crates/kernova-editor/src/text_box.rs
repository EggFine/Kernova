//! Formatted text laid out in a box, for drawing in PDFs: the text of a
//! slide's shapes and table cells, or of a sheet's cells.
//!
//! [`layout_text_box`] shapes paragraphs of formatted runs with the text
//! system and breaks them into lines with [`crate::breaking`], as the
//! document layout does: Chinese text breaks between any two characters,
//! closing punctuation never starts a line and Latin text breaks at spaces.
//! [`draw_text_box`] draws the lines as real text, through the
//! [`GlyphWriter`] of the PDF being written. Lengths are in points, from
//! the box's top left corner.

use crate::breaking::{self, BreakWidths, Item, LineEnd, can_break_between, is_east_asian};
use crate::fonts::FontBook;
use crate::layout::{Fragment, PX_PER_PT, char_xs, slice_runs, to_hsla};
use crate::pdf::GlyphWriter;
use gpui_kit::{
    Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, ShapedLine, SharedString,
    StrikethroughStyle, TextRun, UnderlineStyle, WindowTextSystem, px,
};
use kernova_document::{Alignment, Color, VerticalAlign};
use krilla::surface::Surface;
use std::ops::Range;

/// Character formatting of text in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxStyle {
    /// Font size in points.
    pub size: f32,
    /// The font for Latin and other text, as a document names it; `None` is
    /// the platform's default.
    pub font: Option<String>,
    /// The font for Chinese, Japanese and Korean text.
    pub font_east_asian: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Color,
    /// How opaque it is, from 0 to 1.
    pub opacity: f32,
    pub vertical_align: VerticalAlign,
}

impl Default for BoxStyle {
    /// Black 18 pt text in the default fonts, as PowerPoint's text boxes.
    fn default() -> Self {
        BoxStyle {
            size: 18.0,
            font: None,
            font_east_asian: None,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            color: Color::BLACK,
            opacity: 1.0,
            vertical_align: VerticalAlign::Baseline,
        }
    }
}

/// A stretch of text in one style. `'\n'` in it breaks the line and `'\t'`
/// moves to the next tab stop.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxRun {
    pub text: String,
    pub style: BoxStyle,
}

/// The space a paragraph's lines take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxSpacing {
    /// A multiple of the lines' natural height: 1.0 is single spacing.
    Lines(f32),
    /// Exactly this many points from line to line.
    Points(f32),
}

/// A paragraph of text in a box.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxParagraph {
    pub runs: Vec<BoxRun>,
    pub alignment: Alignment,
    /// Where the lines start, in points from the box's left edge.
    pub margin_left: f32,
    /// Where the first line, or its bullet, starts, from `margin_left`;
    /// negative hangs it out to the left.
    pub indent: f32,
    /// A bullet or number drawn before the first line, at `margin_left +
    /// indent`; the first line's text then starts at `margin_left`, or
    /// after the bullet if it is wider.
    pub bullet: Option<BoxRun>,
    pub line_spacing: BoxSpacing,
    /// Space above and below the paragraph, in points.
    pub space_before: f32,
    pub space_after: f32,
    /// The style an empty paragraph's line takes its height from.
    pub end_style: BoxStyle,
    /// Distance between default tab stops, in points: an inch, as in
    /// PowerPoint and Excel.
    pub tab_interval: f32,
}

impl Default for BoxParagraph {
    fn default() -> Self {
        BoxParagraph {
            runs: Vec::new(),
            alignment: Alignment::Left,
            margin_left: 0.0,
            indent: 0.0,
            bullet: None,
            line_spacing: BoxSpacing::Lines(1.0),
            space_before: 0.0,
            space_after: 0.0,
            end_style: BoxStyle::default(),
            tab_interval: TAB_INTERVAL_PT,
        }
    }
}

/// A line of text laid out in a box.
#[derive(Clone, Debug)]
pub struct BoxLine {
    /// Where the line's fragments are placed from, in points from the box's
    /// left edge.
    pub x: f32,
    /// The line's top and baseline, in points from the box's top.
    pub top: f32,
    pub baseline: f32,
    /// The line's height, spacing included.
    pub height: f32,
    /// The width of its text, without spaces at its end.
    pub width: f32,
    /// The shaped pieces of the line; their `x` is in the layout's pixels
    /// (points times [`PX_PER_PT`]) from the line's `x`.
    pub fragments: Vec<Fragment>,
    /// A paragraph's bullet, on its first line, and where it starts in
    /// points from the box's left edge.
    pub marker: Option<(f32, Fragment)>,
    /// Which paragraph the line is of, counted from 0.
    pub paragraph: usize,
    /// Where each place between characters of the line is: a byte offset
    /// in the paragraph's text (its runs' text one after another), and the
    /// distance from the line's `x` in the layout's pixels. The first and
    /// last are the line's ends.
    pub stops: Vec<(usize, f32)>,
}

/// Paragraphs laid out in a box.
#[derive(Clone, Debug, Default)]
pub struct TextBox {
    pub lines: Vec<BoxLine>,
    /// From the box's top to the end of the last line, spacing included,
    /// in points.
    pub height: f32,
    /// How far right the text reaches, in points from the box's left edge.
    pub width: f32,
}

/// Distance between default tab stops: an inch, as in PowerPoint and
/// Excel.
const TAB_INTERVAL_PT: f32 = 72.0;
/// The widest a line may be when lines do not wrap.
const UNWRAPPED: f32 = 1.0e9;

/// Lays out paragraphs in a box `width` points wide. Lines wrap at the
/// box's right edge if `wrap`; otherwise they end only at line breaks, and
/// alignment still places them within `width`, so that centred text centres
/// on the box even when it is wider.
pub fn layout_text_box(
    paragraphs: &[BoxParagraph],
    width: f32,
    wrap: bool,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> TextBox {
    let mut text_box = TextBox::default();
    let mut y = 0.0f32;
    for (index, paragraph) in paragraphs.iter().enumerate() {
        y += paragraph.space_before.max(0.0);
        let lines = layout_paragraph(paragraph, width.max(0.0), wrap, y, fonts, text_system);
        for mut line in lines {
            line.paragraph = index;
            y = line.top + line.height;
            text_box.width = text_box.width.max(line.x + line.width);
            text_box.lines.push(line);
        }
        if index + 1 < paragraphs.len() {
            y += paragraph.space_after.max(0.0);
        }
    }
    text_box.height = y;
    text_box
}

/// Draws laid out text with its box's top left corner at `(x, y)`, in
/// points in the surface's coordinates.
pub fn draw_text_box(
    glyphs: &mut GlyphWriter<'_>,
    surface: &mut Surface<'_>,
    text: &TextBox,
    x: f32,
    y: f32,
) {
    let px_of = |points: f32| px(points * PX_PER_PT);
    for line in &text.lines {
        let baseline = px_of(y + line.baseline);
        // The bullet first, so that the PDF's text reads in order.
        if let Some((marker_x, marker)) = &line.marker {
            glyphs.fragment(surface, marker, px_of(x + marker_x), baseline);
        }
        for fragment in &line.fragments {
            glyphs.fragment(surface, fragment, px_of(x + line.x), baseline);
        }
    }
}

/// A style resolved for shaping, in the layout's pixels.
#[derive(Clone, Debug, PartialEq)]
struct Shaping {
    size: Pixels,
    latin: Font,
    east_asian: Font,
    color: Hsla,
    underline: bool,
    strike: bool,
    shift: Pixels,
}

impl Shaping {
    fn new(style: &BoxStyle, fonts: &FontBook) -> Self {
        let full = px(style.size.clamp(1.0, 4000.0) * PX_PER_PT);
        let (size, shift) = match style.vertical_align {
            VerticalAlign::Superscript => (full * 0.65, full * 0.35),
            VerticalAlign::Subscript => (full * 0.65, full * -0.15),
            VerticalAlign::Baseline => (full, px(0.)),
        };
        let font = |family: SharedString| Font {
            family,
            features: FontFeatures::default(),
            fallbacks: fonts.fallbacks.clone(),
            weight: if style.bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if style.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        };
        Shaping {
            size,
            latin: font(fonts.latin(family(fonts, style.font.as_deref()))),
            east_asian: font(fonts.east_asian(family(fonts, style.font_east_asian.as_deref()))),
            color: Hsla {
                a: style.opacity.clamp(0.0, 1.0),
                ..to_hsla(style.color)
            },
            underline: style.underline,
            strike: style.strike,
            shift,
        }
    }

    fn font_for(&self, ch: char) -> &Font {
        if is_east_asian(ch) {
            &self.east_asian
        } else {
            &self.latin
        }
    }

    fn run(&self, font: &Font, len: usize) -> TextRun {
        TextRun {
            len,
            font: font.clone(),
            color: self.color,
            background_color: None,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(self.color),
                wavy: false,
            }),
            strikethrough: self.strike.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(self.color),
            }),
        }
    }

    /// Shapes text in this style alone, each character in its script's
    /// font.
    fn shape(&self, text: &str, text_system: &WindowTextSystem) -> (ShapedLine, Vec<TextRun>) {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut last: Option<&Font> = None;
        for ch in text.chars() {
            let font = self.font_for(ch);
            match runs.last_mut() {
                Some(run) if last == Some(font) => run.len += ch.len_utf8(),
                _ => {
                    runs.push(self.run(font, ch.len_utf8()));
                    last = Some(font);
                }
            }
        }
        let shaped =
            text_system.shape_line(SharedString::from(text.to_owned()), self.size, &runs, None);
        (shaped, runs)
    }

    /// The ascent and descent of a line in this style, measured as the
    /// document layout measures them: by shaping a Chinese character.
    fn metrics(&self, text_system: &WindowTextSystem) -> (Pixels, Pixels) {
        let sample = "国";
        let run = TextRun {
            underline: None,
            strikethrough: None,
            ..self.run(&self.east_asian, sample.len())
        };
        let shaped = text_system.shape_line(sample.into(), self.size, &[run], None);
        (shaped.ascent, shaped.descent)
    }
}

/// The family to ask the font book for: a light or semibold face that is
/// not installed, such as Office's heading font "Calibri Light", gives way
/// to its family's regular face, rather than to the default font.
fn family<'a>(fonts: &FontBook, requested: Option<&'a str>) -> Option<&'a str> {
    let requested = requested?;
    if fonts.installed(requested).is_some() {
        return Some(requested);
    }
    for weight in [
        " Light",
        " Semilight",
        " SemiLight",
        " Semibold",
        " SemiBold",
    ] {
        if let Some(regular) = requested.strip_suffix(weight)
            && fonts.installed(regular).is_some()
        {
            return Some(regular);
        }
    }
    Some(requested)
}

/// A stretch of a paragraph shaped in one call: one size and baseline, no
/// control characters.
struct Segment {
    range: Range<usize>,
    shift: Pixels,
    size: Pixels,
    runs: Vec<TextRun>,
    last: Option<(Font, Shaping)>,
}

fn layout_paragraph(
    paragraph: &BoxParagraph,
    width: f32,
    wrap: bool,
    top: f32,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Vec<BoxLine> {
    let to_px = |points: f32| px(points * PX_PER_PT);
    let to_pt = |pixels: Pixels| f32::from(pixels) / PX_PER_PT;

    // The text, with what XML and PDFs cannot show taken out, and the
    // style of each run.
    let mut text = String::new();
    let mut styles: Vec<(Range<usize>, Shaping)> = Vec::new();
    for run in &paragraph.runs {
        let start = text.len();
        text.extend(
            run.text
                .chars()
                .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')),
        );
        if text.len() > start {
            styles.push((start..text.len(), Shaping::new(&run.style, fonts)));
        }
    }
    let end_style = Shaping::new(&paragraph.end_style, fonts);

    let mut segments: Vec<Segment> = Vec::new();
    for (range, style) in &styles {
        for (index, ch) in text[range.clone()].char_indices() {
            let at = range.start + index;
            let len = ch.len_utf8();
            if ch.is_control() {
                continue;
            }
            let font = style.font_for(ch);
            let joins = segments.last().is_some_and(|segment| {
                segment.range.end == at
                    && segment.size == style.size
                    && segment.shift == style.shift
            });
            if joins {
                let segment = segments.last_mut().expect("checked above");
                segment.range.end += len;
                let same = segment
                    .last
                    .as_ref()
                    .is_some_and(|(last_font, last_style)| {
                        last_font == font && last_style == style
                    });
                if same {
                    if let Some(run) = segment.runs.last_mut() {
                        run.len += len;
                    }
                } else {
                    segment.runs.push(style.run(font, len));
                    segment.last = Some((font.clone(), style.clone()));
                }
            } else {
                segments.push(Segment {
                    range: at..at + len,
                    shift: style.shift,
                    size: style.size,
                    runs: vec![style.run(font, len)],
                    last: Some((font.clone(), style.clone())),
                });
            }
        }
    }
    let shaped: Vec<ShapedLine> = segments
        .iter()
        .map(|segment| {
            text_system.shape_line(
                SharedString::from(text[segment.range.clone()].to_owned()),
                segment.size,
                &segment.runs,
                None,
            )
        })
        .collect();

    // One item per character, with its advance, and each character's byte
    // offset.
    let mut items = Vec::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len() + 1);
    let mut segment_index = 0;
    let mut xs: Vec<f32> = Vec::new();
    let mut in_segment_char = 0;
    for (offset, ch) in text.char_indices() {
        offsets.push(offset);
        while segment_index < segments.len() && segments[segment_index].range.end <= offset {
            segment_index += 1;
            xs.clear();
        }
        let advance = match segments.get(segment_index) {
            Some(segment) if segment.range.contains(&offset) => {
                if xs.is_empty() {
                    xs = char_xs(&shaped[segment_index], &text[segment.range.clone()]);
                    in_segment_char = 0;
                }
                let advance = xs[in_segment_char + 1] - xs[in_segment_char];
                in_segment_char += 1;
                advance
            }
            _ => 0.0,
        };
        items.push(Item { ch, advance });
    }
    offsets.push(text.len());

    // The bullet, and where the first line's text starts.
    let margin = to_px(paragraph.margin_left);
    let marker = paragraph
        .bullet
        .as_ref()
        .filter(|bullet| !bullet.text.is_empty())
        .map(|bullet| {
            let style = Shaping {
                underline: false,
                strike: false,
                shift: px(0.),
                ..Shaping::new(&bullet.style, fonts)
            };
            let (shaped, runs) = style.shape(&bullet.text, text_system);
            Fragment {
                x: px(0.),
                shaped,
                baseline_shift: px(0.),
                runs,
            }
        });
    let indent_at = margin + to_px(paragraph.indent);
    let first_start = match &marker {
        Some(marker) => {
            let after = indent_at + marker.shaped.width() + marker.shaped.font_size * 0.3;
            if paragraph.indent < 0.0 {
                margin.max(after)
            } else {
                after
            }
        }
        None => indent_at,
    };
    let box_width = to_px(width);
    let available = |start: Pixels| {
        if wrap {
            f32::from(box_width - start).max(1.0)
        } else {
            UNWRAPPED
        }
    };
    let widths = BreakWidths {
        first: available(first_start),
        rest: available(margin),
        first_offset: f32::from(first_start - margin),
        tab_interval: paragraph.tab_interval.max(1.0) * PX_PER_PT,
    };
    let broken = breaking::break_lines(&items, widths);
    let line_count = broken.len();

    let mut cursors: Vec<_> = shaped.iter().map(ShapedLine::cursor).collect();
    let mut cursor_at = vec![0usize; shaped.len()];
    let mut lines = Vec::with_capacity(line_count);
    let mut y = top;
    for (index, line) in broken.iter().enumerate() {
        let first = index == 0;
        let last = index + 1 == line_count;
        let start = if first { first_start } else { margin };
        let bytes = offsets[line.start]..offsets[line.end];
        let line_width = px(line.width);
        let room = box_width - start - line_width;
        let justify = wrap
            && paragraph.alignment == Alignment::Justify
            && line.ends_with == LineEnd::Wrap
            && !last;
        let shift = match paragraph.alignment {
            Alignment::Center => room / 2.,
            Alignment::Right => room,
            _ => px(0.),
        };
        let x = start + shift;

        // Justified lines spread their room over the places they could
        // break, which in Chinese text is between any two characters.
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
            f32::from(room.max(px(0.))) / gaps.len() as f32
        };
        let mut positions = Vec::with_capacity(line.end - line.start + 1);
        let mut gap_count = 0;
        for k in line.start..=line.end {
            while gap_count < gaps.len() && gaps[gap_count] <= k {
                gap_count += 1;
            }
            let at = line.xs[k - line.start] + per_gap * gap_count as f32;
            positions.push((offsets[k], px(at)));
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

        let mut fragments = Vec::new();
        for (segment_index, segment) in segments.iter().enumerate() {
            let from = segment.range.start.max(bytes.start);
            let to = segment.range.end.min(bytes.end);
            if from >= to {
                continue;
            }
            let mut cuts = vec![from];
            cuts.extend(gap_offsets.iter().copied().filter(|&g| g > from && g < to));
            cuts.push(to);
            if cursor_at[segment_index] < from - segment.range.start {
                cursors[segment_index].take_until(from - segment.range.start);
                cursor_at[segment_index] = from - segment.range.start;
            }
            for pair in cuts.windows(2) {
                let piece = cursors[segment_index].take_until(pair[1] - segment.range.start);
                cursor_at[segment_index] = pair[1] - segment.range.start;
                let start = segment.range.start;
                fragments.push(Fragment {
                    x: x_at(pair[0]),
                    shaped: piece,
                    baseline_shift: segment.shift,
                    runs: slice_runs(&segment.runs, pair[0] - start..pair[1] - start),
                });
            }
        }

        let (mut ascent, mut descent) = if fragments.is_empty() {
            let style = styles
                .iter()
                .find(|(range, _)| range.contains(&bytes.start))
                .map_or(&end_style, |(_, style)| style);
            style.metrics(text_system)
        } else {
            fragments
                .iter()
                .fold((px(0.), px(0.)), |(ascent, descent), f| {
                    (
                        ascent.max(f.ascent() + f.baseline_shift.max(px(0.))),
                        descent.max(f.descent() - f.baseline_shift.min(px(0.))),
                    )
                })
        };
        let line_marker = if first { marker.clone() } else { None };
        if let Some(marker) = &line_marker {
            ascent = ascent.max(marker.ascent());
            descent = descent.max(marker.descent());
        }
        let natural = ascent + descent;
        let height = match paragraph.line_spacing {
            BoxSpacing::Lines(lines) => natural * lines.clamp(0.1, 132.0),
            BoxSpacing::Points(points) => to_px(points.max(0.0)),
        };
        let baseline = (height - natural) / 2. + ascent;
        lines.push(BoxLine {
            x: to_pt(x),
            top: y,
            baseline: y + to_pt(baseline),
            height: to_pt(height),
            width: if justify {
                to_pt(box_width - start)
            } else {
                to_pt(line_width)
            },
            fragments,
            marker: line_marker.map(|marker| (to_pt(indent_at), marker)),
            paragraph: 0,
            stops: positions
                .iter()
                .map(|(offset, x)| (*offset, f32::from(*x)))
                .collect(),
        });
        y += to_pt(height);
    }
    lines
}
