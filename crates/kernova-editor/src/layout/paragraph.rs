//! Breaking a paragraph into shaped lines.

use super::{Context, DEFAULT_FONT_SIZE_PT, Scale, to_hsla};
use crate::breaking::{self, BreakWidths, Item, LineEnd, can_break_between, is_east_asian};
use crate::fonts::FontBook;
use gpui_kit::{
    Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, ShapedLine, SharedString,
    StrikethroughStyle, TextRun, UnderlineStyle, WindowTextSystem, px,
};
use kernova_document::{
    Alignment, Document, ImageId, LineSpacing, Paragraph, RunProps, StyleId, VerticalAlign,
};
use std::ops::Range;

/// Indent of each list level, matching the DOCX export.
const LIST_INDENT_PT: f32 = 21.0;
/// Distance between default tab stops: two Chinese characters at 10.5 pt.
const TAB_INTERVAL_PT: f32 = 21.0;
/// A shaped piece of a line, painted as a unit.
#[derive(Clone, Debug)]
pub struct Fragment {
    /// Start, relative to the line's left edge.
    pub x: Pixels,
    pub shaped: ShapedLine,
    /// Raises the fragment above the baseline (superscript) or below it.
    pub baseline_shift: Pixels,
    /// The fragment's text runs: their colors, highlights and lines, for
    /// drawing it other than on screen, as in a PDF.
    pub runs: Vec<TextRun>,
}

impl Fragment {
    pub fn ascent(&self) -> Pixels {
        self.shaped.ascent
    }

    pub fn descent(&self) -> Pixels {
        self.shaped.descent
    }
}

/// An inline image laid out on a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedImage {
    pub image: ImageId,
    /// Distance from the line's start to the image's left edge.
    pub x: Pixels,
    pub width: Pixels,
    pub height: Pixels,
}

/// One visual line of a paragraph.
#[derive(Clone, Debug)]
pub struct LineLayout {
    /// Bytes of the paragraph on this line, including a break character
    /// that ends it.
    pub range: Range<usize>,
    /// Distance from the content area's left edge to the line's start.
    pub left: Pixels,
    /// Each character boundary on the line and its x position from `left`,
    /// ending with `range.end`.
    pub positions: Vec<(usize, Pixels)>,
    pub fragments: Vec<Fragment>,
    /// The inline images on the line, standing on its baseline.
    pub images: Vec<PlacedImage>,
    pub ascent: Pixels,
    pub descent: Pixels,
    /// Height including line spacing.
    pub height: Pixels,
    /// Distance from the line's top to its baseline.
    pub baseline: Pixels,
    pub ends_with: LineEnd,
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
#[derive(Clone, Debug)]
pub struct ParagraphLayout {
    pub lines: Vec<LineLayout>,
    pub space_before: Pixels,
    pub space_after: Pixels,
    pub page_break_before: bool,
    pub keep_with_next: bool,
    /// The list marker, placed on the first line's baseline. Its `x` is from
    /// the content area's left edge.
    pub marker: Option<Fragment>,
    /// Drawn as a horizontal rule across the content width.
    pub rule: bool,
    /// Length of the paragraph's text in bytes.
    pub len: usize,
}

impl ParagraphLayout {
    pub(super) fn lines_height(&self) -> Pixels {
        self.lines.iter().map(|line| line.height).sum()
    }
}

/// The ascent and descent of text with `props` in `paragraph`, as a line of
/// it would measure: for the caret before such text is typed.
pub fn text_metrics(
    doc: &Document,
    fonts: &FontBook,
    text_system: &WindowTextSystem,
    scale: Scale,
    paragraph: &Paragraph,
    props: &RunProps,
) -> (Pixels, Pixels) {
    let context = Context {
        doc,
        fonts,
        text_system,
        scale,
        content_width: px(0.),
        content_height: px(0.),
    };
    context.font_metrics(&context.text_style(paragraph, props))
}

/// Resolved character formatting, ready for shaping.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextStyle {
    size: Pixels,
    latin: Font,
    east_asian: Font,
    color: Hsla,
    background: Option<Hsla>,
    underline: bool,
    strikethrough: bool,
    baseline_shift: Pixels,
}

impl TextStyle {
    fn run(&self, font: &Font, len: usize) -> TextRun {
        TextRun {
            len,
            font: font.clone(),
            color: self.color,
            background_color: self.background,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(self.color),
                wavy: false,
            }),
            strikethrough: self.strikethrough.then_some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(self.color),
            }),
        }
    }

    fn same_look(&self, other: &TextStyle) -> bool {
        self.color == other.color
            && self.background == other.background
            && self.underline == other.underline
            && self.strikethrough == other.strikethrough
    }
}

/// A stretch of a paragraph shaped in one call: same font size, no control
/// characters.
struct Segment {
    range: Range<usize>,
    size: Pixels,
    baseline_shift: Pixels,
    runs: Vec<TextRun>,
    /// The style of the last run, to decide whether the next character joins
    /// it.
    last_style: TextStyle,
    last_font: Font,
}

impl Context<'_> {
    pub(super) fn text_style(&self, paragraph: &Paragraph, run: &RunProps) -> TextStyle {
        let props = self.doc.effective_run_props(paragraph, run);
        let full_size = self
            .scale
            .pt(props.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT));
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
            fallbacks: None,
            weight,
            style,
        };
        TextStyle {
            size,
            latin: font(self.fonts.latin(props.font_family.as_deref())),
            east_asian: font(
                self.fonts
                    .east_asian(props.font_family_east_asia.as_deref()),
            ),
            color: props.color.map_or(gpui_kit::black(), to_hsla),
            background: props.highlight.map(to_hsla),
            underline: props.underline == Some(true),
            strikethrough: props.strikethrough == Some(true),
            baseline_shift,
        }
    }

    pub(super) fn layout_paragraph(
        &self,
        paragraph: &Paragraph,
        marker: Option<&str>,
    ) -> ParagraphLayout {
        let props = self.doc.effective_paragraph_props(paragraph);
        let scale = self.scale;
        let mut left = scale.pt(props.indent_left.unwrap_or(0.0));
        let right = scale.pt(props.indent_right.unwrap_or(0.0));
        let mut first_line = scale.pt(props.first_line_indent.unwrap_or(0.0));
        let (segments, styles) = self.segments(paragraph);

        // A list item's marker sits in the hanging indent before `left`, and
        // its text starts at `left` on every line, as Word lays it out. A
        // marker wider than the indent pushes the first line's text right.
        let mut marker_fragment = None;
        if let Some(list) = paragraph.list {
            left += scale.pt(LIST_INDENT_PT * (f32::from(list.level) + 1.0));
            let hanging = match paragraph.props.first_line_indent {
                Some(indent) if indent < 0.0 => scale.pt(-indent),
                _ => scale.pt(LIST_INDENT_PT),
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
                marker_fragment = Some(Fragment {
                    x: left - hanging,
                    shaped,
                    baseline_shift: px(0.),
                    runs,
                });
            }
        }
        let available = (self.content_width - left - right).max(px(1.));
        let alignment = props.alignment.unwrap_or_default();

        let text = paragraph.text();
        // Images too large for the page shrink to fit, keeping their shape.
        let images: Vec<(usize, PlacedImage)> = paragraph
            .images()
            .map(|(offset, image)| {
                let (mut width, mut height) = (scale.pt(image.width), scale.pt(image.height));
                let fit = (available / width.max(px(0.01)))
                    .min(self.content_height.max(px(1.)) / height.max(px(0.01)))
                    .min(1.0);
                width *= fit;
                height *= fit;
                (
                    offset,
                    PlacedImage {
                        image: image.image,
                        x: px(0.),
                        width,
                        height,
                    },
                )
            })
            .collect();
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

        // One item per character, and each character's byte offset.
        let mut items = Vec::with_capacity(text.len());
        let mut offsets = Vec::with_capacity(text.len() + 1);
        let mut segment_index = 0;
        let mut segment_xs: Vec<f32> = Vec::new();
        let mut segment_char = 0;
        for (offset, ch) in text.char_indices() {
            offsets.push(offset);
            while segment_index < segments.len() && segments[segment_index].range.end <= offset {
                segment_index += 1;
                segment_xs.clear();
            }
            let in_segment = segments
                .get(segment_index)
                .is_some_and(|segment| segment.range.contains(&offset));
            let advance = if in_segment {
                let segment = &segments[segment_index];
                if segment_xs.is_empty() {
                    segment_xs = char_xs(&shaped[segment_index], &text[segment.range.clone()]);
                    segment_char = 0;
                }
                let advance = segment_xs[segment_char + 1] - segment_xs[segment_char];
                segment_char += 1;
                advance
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
            tab_interval: f32::from(scale.pt(TAB_INTERVAL_PT)),
        };
        let broken = breaking::break_lines(&items, widths);
        let line_count = broken.len();

        let mut cursors: Vec<_> = shaped.iter().map(ShapedLine::cursor).collect();
        let mut cursor_at = vec![0usize; shaped.len()];
        let line_spacing = props.line_spacing.unwrap_or(LineSpacing::Multiple(1.0));
        let mut lines = Vec::with_capacity(line_count);

        for (line_index, line) in broken.iter().enumerate() {
            let is_first = line_index == 0;
            let is_last = line_index + 1 == line_count;
            let byte_range = offsets[line.start]..offsets[line.end];
            let line_available = if is_first {
                available - first_line
            } else {
                available
            };
            let width = px(line.width);
            let slack = (line_available - width).max(px(0.));
            let justify =
                alignment == Alignment::Justify && line.ends_with == LineEnd::Wrap && !is_last;
            let shift = match alignment {
                Alignment::Center => slack / 2.,
                Alignment::Right => slack,
                _ => px(0.),
            };
            let line_left = left + if is_first { first_line } else { px(0.) } + shift;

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
            for (index, segment) in segments.iter().enumerate() {
                let from = segment.range.start.max(byte_range.start);
                let to = segment.range.end.min(byte_range.end);
                if from >= to {
                    continue;
                }
                let mut cuts: Vec<usize> = vec![from];
                cuts.extend(gap_offsets.iter().copied().filter(|&g| g > from && g < to));
                cuts.push(to);
                if cursor_at[index] < from - segment.range.start {
                    cursors[index].take_until(from - segment.range.start);
                    cursor_at[index] = from - segment.range.start;
                }
                for pair in cuts.windows(2) {
                    let piece = cursors[index].take_until(pair[1] - segment.range.start);
                    cursor_at[index] = pair[1] - segment.range.start;
                    let start = segment.range.start;
                    fragments.push(Fragment {
                        x: x_at(pair[0]),
                        shaped: piece,
                        baseline_shift: segment.baseline_shift,
                        runs: slice_runs(&segment.runs, pair[0] - start..pair[1] - start),
                    });
                }
            }

            let line_images: Vec<PlacedImage> = images
                .iter()
                .filter(|(offset, _)| byte_range.contains(offset))
                .map(|(offset, image)| PlacedImage {
                    x: x_at(*offset),
                    ..*image
                })
                .collect();
            let (ascent, descent) = if fragments.is_empty() {
                let style = &styles[style_index_at(&styles, byte_range.start)].1;
                self.font_metrics(style)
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
            let ascent = line_images
                .iter()
                .fold(ascent, |ascent, image| ascent.max(image.height));
            let natural = ascent + descent;
            let height = match line_spacing {
                LineSpacing::Multiple(multiple) => natural * multiple.max(0.1),
                LineSpacing::Exact(points) => scale.pt(points),
                LineSpacing::AtLeast(points) => natural.max(scale.pt(points)),
            };
            lines.push(LineLayout {
                range: byte_range,
                left: line_left,
                positions,
                fragments,
                images: line_images,
                ascent,
                descent,
                height,
                baseline: (height - natural) / 2. + ascent,
                ends_with: line.ends_with,
            });
        }

        ParagraphLayout {
            lines,
            space_before: scale.pt(props.space_before.unwrap_or(0.0)),
            space_after: scale.pt(props.space_after.unwrap_or(0.0)),
            page_break_before: props.page_break_before == Some(true),
            keep_with_next: props.keep_with_next == Some(true),
            marker: marker_fragment,
            rule: paragraph.style == StyleId::HORIZONTAL_RULE,
            len: text.len(),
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
            // Images are drawn, not shaped.
            if run.props.image.is_some() {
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
                        && segment.size == style.size
                        && segment.baseline_shift == style.baseline_shift
                });
                if joins {
                    let segment = segments.last_mut().expect("checked above");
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

/// The runs covering `range` of the text that `runs` cover.
pub(crate) fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut sliced = Vec::new();
    let mut at = 0;
    for run in runs {
        let (from, to) = (at.max(range.start), (at + run.len).min(range.end));
        if from < to {
            sliced.push(TextRun {
                len: to - from,
                ..run.clone()
            });
        }
        at += run.len;
    }
    sliced
}

/// The index of the style in effect at an offset.
fn style_index_at(styles: &[(usize, TextStyle)], offset: usize) -> usize {
    styles
        .iter()
        .rposition(|(start, _)| *start <= offset)
        .unwrap_or(0)
}

/// The x position of each character boundary in a shaped segment, ending
/// with its width.
pub(crate) fn char_xs(shaped: &ShapedLine, text: &str) -> Vec<f32> {
    let mut glyphs: Vec<(usize, f32)> = shaped
        .runs
        .iter()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|glyph| (glyph.index, f32::from(glyph.position.x)))
        })
        .collect();
    glyphs.sort_by_key(|glyph| glyph.0);
    let width = f32::from(shaped.width());
    let mut xs = Vec::with_capacity(text.len() + 1);
    let mut next = 0;
    for (offset, _) in text.char_indices() {
        while next < glyphs.len() && glyphs[next].0 < offset {
            next += 1;
        }
        xs.push(glyphs.get(next).map_or(width, |glyph| glyph.1));
    }
    xs.push(width);
    // Keep positions from going backwards when glyphs overlap.
    for i in 1..xs.len() {
        if xs[i] < xs[i - 1] {
            xs[i] = xs[i - 1];
        }
    }
    xs
}
