//! Putting glyphs back together: glyphs on one baseline into lines, and
//! lines into paragraphs.
//!
//! Lines keep the order in which a page draws their first glyph, which for
//! the files word processors and TeX write is the reading order, columns
//! included. A line goes on with the paragraph before it unless something
//! says a paragraph ended: another direction or font size, a gap larger
//! than the paragraph's line spacing, a line that is indented or outdented
//! from the lines before, a bullet, or a line before it that ends short of
//! its column's right edge by more than the next line's first word.

use crate::extract::Extracted;
use crate::text::{is_bullet, is_closing_punctuation, is_east_asian};
use crate::{MAX_CHARS, MAX_PAGES};
use kernova_document::{Document, Imported, PageSetup, Paragraph, StyleId};

/// A glyph as a page draws it, in the coordinates of its line's direction:
/// x along the line, y across it, downwards; both in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Glyph {
    pub text: String,
    /// The line's direction, in quarter turns clockwise from left to
    /// right.
    pub frame: u8,
    /// The glyph's origin, on its baseline.
    pub x: f32,
    pub y: f32,
    /// How far the glyph advances along the line.
    pub width: f32,
    /// The font size.
    pub size: f32,
    /// Which run of text drew the glyph.
    pub run_key: u64,
}

impl Glyph {
    fn is_space(&self) -> bool {
        self.text.chars().all(char::is_whitespace)
    }

    fn end(&self) -> f32 {
        self.x + self.width
    }
}

/// How many of the latest lines a glyph may join: text drawn out of order
/// within a few lines, such as a marker drawn after its line, still finds
/// its line.
const LOOKBACK: usize = 8;
/// The widest gap, in ems, within a line; text further along the same
/// baseline starts a line of its own, as a table's next cell or the next
/// column does.
const MAX_GAP: f32 = 2.5;

/// Glyphs being gathered into a line.
struct Gathering {
    frame: u8,
    y: f32,
    size: f32,
    x0: f32,
    x1: f32,
    glyphs: Vec<Glyph>,
}

impl Gathering {
    fn new(glyph: Glyph) -> Self {
        Gathering {
            frame: glyph.frame,
            y: glyph.y,
            size: glyph.size,
            x0: glyph.x,
            x1: glyph.end(),
            glyphs: vec![glyph],
        }
    }

    fn accepts(&self, glyph: &Glyph) -> bool {
        let size = self.size.max(glyph.size);
        // Text may be drawn out of order, such as a list's number after
        // its item.
        self.frame == glyph.frame
            && (glyph.y - self.y).abs() <= 0.4 * size
            && glyph.end() >= self.x0 - MAX_GAP * size
            && glyph.x <= self.x1 + MAX_GAP * size
    }

    fn push(&mut self, glyph: Glyph) {
        if !glyph.is_space() {
            self.x0 = self.x0.min(glyph.x);
            self.x1 = self.x1.max(glyph.end());
        }
        self.glyphs.push(glyph);
    }

    /// The line's text and measures, or `None` for a line of spaces.
    fn finish(mut self) -> Option<Line> {
        self.glyphs.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut sizes: Vec<f32> = self
            .glyphs
            .iter()
            .filter(|glyph| !glyph.is_space())
            .map(|glyph| glyph.size)
            .collect();
        if sizes.is_empty() {
            return None;
        }
        sizes.sort_by(f32::total_cmp);
        let size = sizes[sizes.len() / 2];

        let mut text = String::new();
        let mut end = self.x0;
        let mut first_word: Option<f32> = None;
        let mut previous: Option<&Glyph> = None;
        for glyph in &self.glyphs {
            // The same glyph drawn twice in one place, as text made bold
            // or shadowed by drawing it again, is read once.
            if previous.is_some_and(|before| {
                before.text == glyph.text && (glyph.x - before.x).abs() < 0.15 * size
            }) {
                continue;
            }
            previous = Some(glyph);
            let last = text.chars().next_back();
            if glyph.is_space() {
                if last.is_some_and(|last| !last.is_whitespace()) {
                    first_word.get_or_insert(end - self.x0);
                    text.push(if glyph.text == "\u{3000}" {
                        '\u{3000}'
                    } else {
                        ' '
                    });
                }
                end = end.max(glyph.end());
                continue;
            }
            let first = glyph.text.chars().next().unwrap_or(' ');
            if let Some(last) = last.filter(|last| !last.is_whitespace()) {
                // Words placed apart without a space between them.
                let east_asian = is_east_asian(last) && is_east_asian(first);
                let gap = glyph.x - end;
                if gap > if east_asian { 0.8 } else { 0.2 } * size {
                    first_word.get_or_insert(end - self.x0);
                    text.push(' ');
                } else if (is_east_asian(last) || is_east_asian(first))
                    && !is_closing_punctuation(first)
                {
                    // Chinese text may break between any two characters.
                    first_word.get_or_insert(end - self.x0);
                }
            }
            text.push_str(&glyph.text);
            end = end.max(glyph.end());
        }
        let trailing_space = text.ends_with(char::is_whitespace);
        let text = text.trim().to_owned();
        if text.is_empty() {
            return None;
        }
        Some(Line {
            trailing_space,
            frame: self.frame,
            y: self.y,
            size,
            x0: self.x0,
            x1: self.x1,
            first_word: first_word.unwrap_or(self.x1 - self.x0),
            edge: self.x1,
            left: self.x0,
            text,
        })
    }
}

/// A line of text and what paragraphs are found by.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    frame: u8,
    /// The baseline.
    y: f32,
    size: f32,
    x0: f32,
    x1: f32,
    /// How wide the line's first word is: where it could have broken
    /// first.
    first_word: f32,
    /// The right edge of the line's column: as far right as lines starting
    /// where it starts go.
    edge: f32,
    /// The left edge of the line's column: as far left as lines alongside
    /// it start, up to a few ems further left.
    left: f32,
    text: String,
    /// Whether the line ends with a space, which says that a Latin word
    /// and a Chinese one at its end and the next line's start had one
    /// between them.
    trailing_space: bool,
}

/// Gathers a page's glyphs into lines, in the order they are drawn.
fn lines(glyphs: Vec<Glyph>) -> Vec<Line> {
    let mut gathering: Vec<Gathering> = Vec::new();
    for glyph in glyphs {
        let line = gathering
            .iter_mut()
            .rev()
            .take(LOOKBACK)
            .find(|line| line.accepts(&glyph));
        match line {
            Some(line) => line.push(glyph),
            // A space starts no line.
            None if glyph.is_space() => {}
            None => gathering.push(Gathering::new(glyph)),
        }
    }
    let mut lines: Vec<Line> = gathering
        .into_iter()
        .filter_map(Gathering::finish)
        .collect();
    // A column's right edge: the furthest any line reaches that starts
    // where this one does and lies alongside it.
    let edges: Vec<f32> = lines
        .iter()
        .map(|line| {
            lines
                .iter()
                .filter(|other| {
                    other.frame == line.frame
                        && (other.x0 - line.x0).abs() < line.size
                        && other.x0 < line.x1
                })
                .fold(line.x1, |edge, other| edge.max(other.x1))
        })
        .collect();
    let lefts: Vec<f32> = lines
        .iter()
        .map(|line| {
            lines
                .iter()
                .filter(|other| {
                    other.frame == line.frame
                        && other.x0 < line.x1
                        && other.x1 > line.x0
                        && (0.0..4.0 * line.size).contains(&(line.x0 - other.x0))
                })
                .fold(line.x0, |left, other| left.min(other.x0))
        })
        .collect();
    for ((line, edge), left) in lines.iter_mut().zip(edges).zip(lefts) {
        line.edge = edge;
        line.left = left;
    }
    lines
}

/// The usual distance between baselines, as a multiple of the font size:
/// the median over neighbouring lines of one size.
fn typical_spacing(lines: &[Line]) -> f32 {
    let mut ratios: Vec<f32> = lines
        .windows(2)
        .filter(|pair| {
            pair[0].frame == pair[1].frame
                && (pair[0].size - pair[1].size).abs() <= 0.1 * pair[0].size.max(pair[1].size)
        })
        .map(|pair| (pair[1].y - pair[0].y) / pair[0].size)
        .filter(|ratio| (0.8..=2.5).contains(ratio))
        .collect();
    if ratios.is_empty() {
        return 1.2;
    }
    ratios.sort_by(f32::total_cmp);
    ratios[ratios.len() / 2]
}

/// A paragraph being put together.
struct Gathered {
    text: String,
    size: f32,
    lines: usize,
    /// The distance from its first line's baseline to its second's.
    spacing: Option<f32>,
    last: Line,
    /// The page it is on, among the pages read.
    page: usize,
    /// Whether it holds the cells of a table row, separated by tabs.
    row: bool,
}

/// Whether `next` goes on with the paragraph whose last line is
/// `paragraph.last`.
fn continues(paragraph: &Gathered, next: &Line, typical: f32) -> bool {
    let last = &paragraph.last;
    let size = last.size.max(next.size);
    if paragraph.row
        || last.frame != next.frame
        || (last.size - next.size).abs() > 0.15 * size
        || next.text.starts_with(is_bullet)
    {
        return false;
    }
    // Whether the next line's first word would have fitted after the line
    // before, with a space between Latin words: then that line ended
    // short, and so did its paragraph.
    let east_asian = last.text.ends_with(is_east_asian) || next.text.starts_with(is_east_asian);
    let space = if east_asian { 0.0 } else { 0.3 * size };
    let ended_short = |room: f32| room > next.first_word + space + 0.1 * size;

    let dy = next.y - last.y;
    if dy < 0.5 * last.size.min(next.size) {
        // On the same baseline or above: a table's next cell, or the top of
        // the next column, where a paragraph that fills its column to the
        // end goes on unless the line there is indented.
        return dy < -2.0 * size
            && next.x0 >= last.x1 - 0.5 * size
            && next.x0 <= next.left + 0.5 * size
            && !ended_short(last.edge - last.x1);
    }
    // A gap larger than the lines' spacing: the paragraph's own, or, for
    // its second line, the page's usual spacing, which is less sure.
    let limit = match paragraph.spacing {
        Some(spacing) => spacing * 1.2 + 0.05 * size,
        None => typical * last.size * 1.25 + 0.1 * size,
    };
    if dy > limit {
        return false;
    }
    // Lines side by side, rather than one under the other.
    if next.x0 > last.x1 || next.x1 < last.x0 {
        return false;
    }
    // Indented or outdented from a paragraph's lines after its first.
    if paragraph.lines >= 2 && (next.x0 - last.x0).abs() > 0.8 * size {
        return false;
    }
    let edge = last.edge.max(next.x1);
    let room = edge - last.x1;
    if ended_short(room) {
        return false;
    }
    // A sentence that ends well before the edge ends its paragraph, even
    // when the next line's first word is long.
    let ends_sentence = last
        .text
        .ends_with(['。', '！', '？', '：', '.', '!', '?', ':']);
    !(ends_sentence && room > (4.0 * size).max(0.25 * (edge - last.x0)))
}

/// Whether `next` is the next cell of a table row whose cells so far are
/// `paragraph`: a line of its own on the same baseline, further right.
fn next_cell(paragraph: &Gathered, next: &Line) -> bool {
    let last = &paragraph.last;
    let size = last.size.max(next.size);
    paragraph.lines == 1
        && last.frame == next.frame
        && (next.y - last.y).abs() < 0.3 * size
        && next.x0 >= last.x1
}

/// Joins a line to its paragraph's text: Chinese without a space, Latin
/// with one, and a Latin word hyphenated at the line's end back into one.
/// Between Chinese and Latin text there is a space only where the line
/// before ended with one.
fn join(text: &mut String, next: &str, spaced: bool) {
    let trimmed = text.trim_end().len();
    text.truncate(trimmed);
    let next = next.trim_start();
    let mut chars = text.chars().rev();
    let last = chars.next();
    let before = chars.next();
    let first = next.chars().next();
    match (before, last, first) {
        (Some(before), Some('-' | '\u{2010}'), Some(first))
            if before.is_ascii_alphabetic() && first.is_ascii_lowercase() =>
        {
            text.pop();
        }
        (_, Some('\u{ad}'), _) => {
            text.pop();
        }
        (_, Some(last), Some(first)) if is_east_asian(last) && is_east_asian(first) => {}
        (_, Some(last), Some(first)) if is_east_asian(last) || is_east_asian(first) => {
            if spaced {
                text.push(' ');
            }
        }
        (_, Some(_), Some(_)) => text.push(' '),
        _ => {}
    }
    text.push_str(next);
}

/// Whether a line is only a page number, as running footers and headers
/// print: `12`, `- 12 -`, `第 12 页`, `12 / 30`, `Page 12 of 30`.
fn is_page_number(text: &str) -> bool {
    let words: String = text
        .to_lowercase()
        .replace("page", "")
        .replace("of", "/")
        .chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '-' | '–' | '—' | '第' | '页' | '共'))
        .collect();
    let numbers: Vec<&str> = words.split('/').collect();
    !words.is_empty()
        && numbers.len() <= 2
        && numbers.iter().all(|number| {
            !number.is_empty() && number.len() <= 5 && number.chars().all(|ch| ch.is_ascii_digit())
        })
}

/// Leaves out a page number standing apart above or below the page's
/// text. Returns whether one was left out.
fn drop_page_numbers(lines: &mut Vec<Line>, typical: f32) -> bool {
    let apart = |a: &Line, b: &Line| (b.y - a.y).abs() > 2.5 * typical * a.size.max(b.size);
    let mut dropped = false;
    if lines.len() >= 2 {
        let n = lines.len();
        if is_page_number(&lines[n - 1].text) && apart(&lines[n - 2], &lines[n - 1]) {
            lines.pop();
            dropped = true;
        }
    }
    if lines.len() >= 2 && is_page_number(&lines[0].text) && apart(&lines[0], &lines[1]) {
        lines.remove(0);
        dropped = true;
    }
    dropped
}

/// Puts the text read into a document, with notes on what was lost.
pub(crate) fn build(extracted: Extracted) -> Imported {
    let mut paragraphs: Vec<Gathered> = Vec::new();
    let mut table_like = false;
    let pages_read = extracted.pages.len();
    for (page, glyphs) in extracted.pages.into_iter().enumerate() {
        let mut lines = lines(glyphs);
        let typical = typical_spacing(&lines);
        drop_page_numbers(&mut lines, typical);
        // Two pieces of text on one baseline: a table, or columns.
        let side_by_side = lines
            .windows(2)
            .filter(|pair| {
                pair[0].frame == pair[1].frame && (pair[0].y - pair[1].y).abs() < 0.3 * pair[0].size
            })
            .count();
        table_like |= side_by_side >= 2;
        for line in lines {
            if let Some(paragraph) = paragraphs.last_mut()
                && paragraph.page == page
            {
                if next_cell(paragraph, &line) {
                    paragraph.text.push('\t');
                    paragraph.text.push_str(&line.text);
                    paragraph.row = true;
                    paragraph.last = line;
                    continue;
                }
                if continues(paragraph, &line, typical) {
                    join(
                        &mut paragraph.text,
                        &line.text,
                        paragraph.last.trailing_space,
                    );
                    paragraph.lines += 1;
                    if line.y > paragraph.last.y {
                        paragraph.spacing.get_or_insert(line.y - paragraph.last.y);
                    }
                    paragraph.last = line;
                    continue;
                }
            }
            paragraphs.push(Gathered {
                text: line.text.clone(),
                size: line.size,
                lines: 1,
                spacing: None,
                last: line,
                page,
                row: false,
            });
        }
    }

    let body_size = body_size(&paragraphs);
    let has_text = !paragraphs.is_empty();
    let mut builder = Document::builder();
    builder.meta = extracted.meta;
    if let Some((width, height)) = extracted.page_size
        && (216.0..=1584.0).contains(&width)
        && (216.0..=1584.0).contains(&height)
    {
        builder.last_section.page = PageSetup {
            width,
            height,
            ..PageSetup::a4()
        };
    }
    let mut headings = 0;
    let mut next = paragraphs.into_iter().peekable();
    for page in 0..pages_read {
        let mut first = true;
        while next.peek().is_some_and(|paragraph| paragraph.page == page) {
            let gathered = next.next().expect("peeked");
            let mut paragraph = Paragraph::with_text(gathered.text.clone());
            if let Some(level) = heading_level(&gathered, body_size) {
                paragraph = paragraph.with_style(StyleId::heading(level));
                headings += 1;
            }
            if first && page > 0 {
                paragraph.props.page_break_before = Some(true);
            }
            first = false;
            builder.push(paragraph);
        }
        // A page without text keeps its place, as an empty page.
        if first && has_text && page > 0 {
            let mut paragraph = Paragraph::new();
            paragraph.props.page_break_before = Some(true);
            builder.push(paragraph);
        }
    }

    let mut warnings = Vec::new();
    if has_text {
        warnings.push(
            "PDF 只读入了文字：页面的版面（文字的位置、分栏、页眉页脚和页码）没有保留，段落是按文字的位置推断的，可能与原文不同。"
                .to_owned(),
        );
        let headings = if headings > 0 {
            "，字号明显较大的行设为标题"
        } else {
            ""
        };
        warnings.push(format!(
            "PDF 中的字体、字号和颜色没有保留，文字使用默认格式{headings}。"
        ));
        if table_like {
            warnings
                .push("PDF 中的表格和分栏变成了普通段落，单元格和各栏的文字依次排列。".to_owned());
        }
        if extracted.images > 0 {
            warnings.push(format!("PDF 中的 {} 张图片没有读入。", extracted.images));
        }
    } else if extracted.images > 0 {
        warnings.push(
            "这个 PDF 中没有可以读取的文字，看起来是扫描件或图片。Kernova 暂时无法识别图片中的文字，打开后是一篇空白文档。"
                .to_owned(),
        );
    } else {
        warnings.push("这个 PDF 中没有找到可以读取的文字，打开后是一篇空白文档。".to_owned());
    }
    if extracted.unmapped > 0 {
        warnings.push(format!(
            "PDF 中有 {} 个字符的字体没有给出对应的文字，这些字符没有读入。",
            extracted.unmapped
        ));
    }
    if extracted.vertical {
        warnings.push("PDF 中的竖排文字改为横排。".to_owned());
    }
    if extracted.truncated {
        warnings.push(format!(
            "PDF 中的文字太多，只读入了前 {} 万个字符。",
            MAX_CHARS / 10_000
        ));
    }
    if extracted.page_count > MAX_PAGES {
        warnings.push(format!(
            "这个 PDF 有 {} 页，Kernova 只读入了前 {MAX_PAGES} 页。",
            extracted.page_count
        ));
    }
    Imported {
        document: builder.build(),
        warnings,
        kept: Vec::new(),
    }
}

/// The size most of the text is in, by characters.
fn body_size(paragraphs: &[Gathered]) -> f32 {
    let mut counts: Vec<(i32, usize)> = Vec::new();
    for paragraph in paragraphs {
        let key = (paragraph.size * 2.0).round() as i32;
        let chars = paragraph.text.chars().count();
        match counts.iter_mut().find(|(size, _)| *size == key) {
            Some((_, count)) => *count += chars,
            None => counts.push((key, chars)),
        }
    }
    counts
        .iter()
        .max_by_key(|(_, count)| *count)
        .map_or(0.0, |(size, _)| *size as f32 / 2.0)
}

/// A short paragraph much larger than the body text is a heading.
fn heading_level(paragraph: &Gathered, body_size: f32) -> Option<u8> {
    let chars = paragraph.text.chars().count();
    if body_size <= 0.0 || paragraph.lines > 2 || chars > 80 {
        return None;
    }
    if paragraph.size >= 1.4 * body_size {
        Some(1)
    } else if paragraph.size >= 1.15 * body_size {
        Some(2)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyphs for `text` from `x` on the baseline `y`, each `size / 2`
    /// wide, or `size` for Chinese characters.
    fn run(text: &str, x: f32, y: f32, size: f32) -> Vec<Glyph> {
        let mut at = x;
        text.chars()
            .map(|ch| {
                let width = if is_east_asian(ch) { size } else { size / 2.0 };
                let glyph = Glyph {
                    text: ch.to_string(),
                    x: at,
                    y,
                    width,
                    size,
                    ..Glyph::default()
                };
                at += width;
                glyph
            })
            .collect()
    }

    /// Paragraph texts of a page whose lines are `(text, x, y, size)`.
    fn paragraphs(page: &[(&str, f32, f32, f32)]) -> Vec<String> {
        let glyphs: Vec<Glyph> = page
            .iter()
            .flat_map(|&(text, x, y, size)| run(text, x, y, size))
            .collect();
        let imported = build(Extracted {
            meta: Default::default(),
            pages: vec![glyphs],
            page_size: None,
            page_count: 1,
            images: 0,
            unmapped: 0,
            truncated: false,
            vertical: false,
        });
        imported
            .document
            .paragraphs()
            .map(|(_, paragraph)| paragraph.text())
            .collect()
    }

    #[test]
    fn latin_lines_join_with_a_space_and_short_lines_end_paragraphs() {
        // 10 pt text, 40 em wide: 400 pt from x = 50.
        let page = [
            (
                "The quick brown fox jumps over the lazy dog and then it",
                50.0,
                100.0,
                10.0,
            ),
            ("runs far away.", 50.0, 112.0, 10.0),
            (
                "A second paragraph starts here and goes on for a while",
                50.0,
                130.0,
                10.0,
            ),
            ("until it ends.", 50.0, 142.0, 10.0),
        ];
        assert_eq!(
            paragraphs(&page),
            [
                "The quick brown fox jumps over the lazy dog and then it runs far away.",
                "A second paragraph starts here and goes on for a while until it ends.",
            ]
        );
    }

    #[test]
    fn chinese_lines_join_without_a_space() {
        let page = [
            ("中文的段落会在页面上折成好几行，导入", 50.0, 100.0, 10.0),
            ("的时候应当合成一段。", 50.0, 113.0, 10.0),
            ("一、准备材料", 50.0, 126.0, 10.0),
            ("二、填写表格", 50.0, 139.0, 10.0),
        ];
        assert_eq!(
            paragraphs(&page),
            [
                "中文的段落会在页面上折成好几行，导入的时候应当合成一段。",
                "一、准备材料",
                "二、填写表格",
            ]
        );
    }

    #[test]
    fn obvious_hyphenation_is_undone() {
        let mut text = "the inter-".to_owned();
        join(&mut text, "national agreement", false);
        assert_eq!(text, "the international agreement");
        // A capital after the hyphen, or a lone hyphen, stays.
        let mut text = "Franco-".to_owned();
        join(&mut text, "German", false);
        assert_eq!(text, "Franco- German");
        let mut text = "中文".to_owned();
        join(&mut text, "English", false);
        assert_eq!(text, "中文English");
        let mut text = "English".to_owned();
        join(&mut text, "中文", true);
        assert_eq!(text, "English 中文");
        let mut text = "中文".to_owned();
        join(&mut text, "排版", true);
        assert_eq!(text, "中文排版");
    }

    #[test]
    fn larger_text_and_larger_gaps_end_paragraphs() {
        let page = [
            ("Heading of the page", 50.0, 60.0, 20.0),
            (
                "Body text that is long enough to fill the whole line up",
                50.0,
                100.0,
                10.0,
            ),
            ("to its end.", 50.0, 112.0, 10.0),
            (
                "After a gap, a line as long as the others are, filling it",
                50.0,
                140.0,
                10.0,
            ),
        ];
        let paragraphs = paragraphs(&page);
        assert_eq!(paragraphs.len(), 3, "{paragraphs:?}");
        assert_eq!(paragraphs[0], "Heading of the page");
    }

    #[test]
    fn words_placed_apart_get_a_space_and_doubled_glyphs_are_read_once() {
        let mut glyphs = run("Hello", 50.0, 100.0, 10.0);
        glyphs.extend(run("world", 50.0 + 25.0 + 3.0, 100.0, 10.0));
        // The same word drawn again for its outline.
        glyphs.extend(run("Hello", 50.0, 100.0, 10.0));
        let lines = lines(glyphs);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Hello world");
    }

    #[test]
    fn cells_on_one_baseline_are_lines_of_their_own() {
        let mut glyphs = run("Name", 50.0, 100.0, 10.0);
        glyphs.extend(run("Age", 200.0, 100.0, 10.0));
        let lines = lines(glyphs);
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["Name", "Age"]);
    }

    #[test]
    fn page_numbers() {
        for text in [
            "12",
            "- 12 -",
            "第 3 页",
            "3 / 30",
            "Page 3 of 30",
            "第3页 共30页",
        ] {
            assert!(is_page_number(text), "{text}");
        }
        for text in ["2024 年", "12.5", "Chapter 1", ""] {
            assert!(!is_page_number(text), "{text}");
        }
    }

    #[test]
    fn a_page_number_apart_from_the_text_is_left_out() {
        let page = [
            ("Some text on the page.", 50.0, 100.0, 10.0),
            ("7", 250.0, 800.0, 10.0),
        ];
        assert_eq!(paragraphs(&page), ["Some text on the page."]);
    }

    #[test]
    fn bullets_start_paragraphs() {
        let page = [
            (
                "• First item that is long enough to fill up the line",
                50.0,
                100.0,
                10.0,
            ),
            ("• Second", 50.0, 112.0, 10.0),
        ];
        assert_eq!(paragraphs(&page).len(), 2);
    }
}
