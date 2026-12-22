//! Edits to a shape's paragraphs at places in its text: inserting, deleting
//! and formatting, as typing in a PowerPoint text box makes them. A place
//! is a paragraph and a byte offset in its text, its runs' text one after
//! another. A field, such as a slide number, is one piece: a place never
//! falls inside it.

use kernova_slides::{RunFormat, TextParagraph, TextRun};

/// A place in the text: a paragraph, and a byte offset in its text.
pub(super) type Spot = (usize, usize);

fn text(paragraph: &TextParagraph) -> String {
    paragraph.text()
}

/// `spot` moved onto the nearest place that exists: a paragraph there is,
/// a character boundary, outside a field.
pub(super) fn clamp(paragraphs: &[TextParagraph], (paragraph, offset): Spot) -> Spot {
    let Some(last) = paragraphs.len().checked_sub(1) else {
        return (0, 0);
    };
    let paragraph = paragraph.min(last);
    let mut at = offset.min(text(&paragraphs[paragraph]).len());
    let body = text(&paragraphs[paragraph]);
    while !body.is_char_boundary(at) {
        at -= 1;
    }
    let mut start = 0;
    for run in &paragraphs[paragraph].runs {
        let end = start + run.text.len();
        if run.field.is_some() && at > start && at < end {
            at = end;
        }
        start = end;
    }
    (paragraph, at)
}

/// The place before `spot`: a character back, or the end of the paragraph
/// before.
pub(super) fn before(paragraphs: &[TextParagraph], (paragraph, offset): Spot) -> Spot {
    if offset == 0 {
        return match paragraph.checked_sub(1) {
            Some(previous) => (previous, text(&paragraphs[previous]).len()),
            None => (0, 0),
        };
    }
    let body = text(&paragraphs[paragraph]);
    let back = body[..offset]
        .char_indices()
        .next_back()
        .map_or(0, |(at, _)| at);
    // Back over a whole field.
    let mut start = 0;
    for run in &paragraphs[paragraph].runs {
        let end = start + run.text.len();
        if run.field.is_some() && back >= start && back < end {
            return (paragraph, start);
        }
        start = end;
    }
    (paragraph, back)
}

/// The place after `spot`: a character on, or the start of the next
/// paragraph.
pub(super) fn after(paragraphs: &[TextParagraph], (paragraph, offset): Spot) -> Spot {
    let body = text(&paragraphs[paragraph]);
    if offset >= body.len() {
        return if paragraph + 1 < paragraphs.len() {
            (paragraph + 1, 0)
        } else {
            (paragraph, body.len())
        };
    }
    let on = body[offset..]
        .chars()
        .next()
        .map_or(body.len(), |ch| offset + ch.len_utf8());
    clamp(paragraphs, (paragraph, on))
}

/// The word around `spot`, for a double click: letters and digits, or one
/// Chinese character and those like it beside it, or the spaces there.
pub(super) fn word(paragraphs: &[TextParagraph], (paragraph, offset): Spot) -> (Spot, Spot) {
    let body = text(&paragraphs[paragraph]);
    let kind = |ch: char| -> u8 {
        if ch.is_whitespace() {
            0
        } else if ch.is_alphanumeric() && ch.is_ascii() {
            1
        } else if ch.is_alphanumeric() {
            2
        } else {
            3
        }
    };
    let at = body[offset..]
        .chars()
        .next()
        .or_else(|| body[..offset].chars().next_back());
    let Some(at) = at else {
        return ((paragraph, offset), (paragraph, offset));
    };
    let wanted = kind(at);
    let start = body[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, ch)| kind(*ch) == wanted)
        .last()
        .map_or(offset, |(index, _)| index);
    let end = body[offset..]
        .char_indices()
        .take_while(|(_, ch)| kind(*ch) == wanted)
        .last()
        .map_or(offset, |(index, ch)| offset + index + ch.len_utf8());
    ((paragraph, start), (paragraph, end))
}

/// Splits the paragraph's runs so that one starts at `offset`, and gives
/// its index: the number of runs before it.
fn split_runs(paragraph: &mut TextParagraph, offset: usize) -> usize {
    let mut start = 0;
    for index in 0..paragraph.runs.len() {
        let length = paragraph.runs[index].text.len();
        if offset == start {
            return index;
        }
        if offset < start + length {
            if paragraph.runs[index].field.is_some() {
                return index + 1;
            }
            let rest = paragraph.runs[index].text.split_off(offset - start);
            let mut tail = paragraph.runs[index].clone();
            tail.text = rest;
            paragraph.runs.insert(index + 1, tail);
            return index + 1;
        }
        start += length;
    }
    paragraph.runs.len()
}

/// The formatting text typed at `spot` takes: that of the character before
/// it, or after it at a paragraph's start.
pub(super) fn format_at(paragraphs: &[TextParagraph], (paragraph, offset): Spot) -> RunFormat {
    let Some(paragraph_runs) = paragraphs.get(paragraph).map(|p| &p.runs) else {
        return RunFormat::default();
    };
    let mut start = 0;
    let mut found = None;
    for run in paragraph_runs {
        let end = start + run.text.len();
        if offset > start && offset <= end {
            found = Some(run);
            break;
        }
        if offset == 0 && start == 0 {
            found = Some(run);
            break;
        }
        start = end;
    }
    found
        .or(paragraph_runs.last())
        .map(|run| run.format.clone())
        .or_else(|| {
            // An empty paragraph takes the formatting of the one before.
            paragraph
                .checked_sub(1)
                .and_then(|before| paragraphs[before].runs.last())
                .map(|run| run.format.clone())
        })
        .unwrap_or_default()
}

/// Inserts `typed` at `at` in `format`: `'\n'` starts a new paragraph,
/// `'\u{b}'` breaks the line inside one. Gives the place after it.
pub(super) fn insert(
    paragraphs: &mut Vec<TextParagraph>,
    at: Spot,
    typed: &str,
    format: &RunFormat,
) -> Spot {
    let mut at = clamp(paragraphs, at);
    for (index, piece) in typed.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
        if index > 0 {
            at = split_paragraph(paragraphs, at);
        }
        let piece = piece.replace('\u{b}', "\n");
        if piece.is_empty() {
            continue;
        }
        let paragraph = &mut paragraphs[at.0];
        let place = split_runs(paragraph, at.1);
        paragraph.runs.insert(
            place,
            TextRun {
                format: format.clone(),
                ..TextRun::new(piece.clone())
            },
        );
        paragraph.normalize();
        at = clamp(paragraphs, (at.0, at.1 + piece.len()));
    }
    at
}

/// Breaks the paragraph at `at` into two, the second with the first's
/// level, alignment, bullet and spacing. Gives the second's start.
pub(super) fn split_paragraph(paragraphs: &mut Vec<TextParagraph>, at: Spot) -> Spot {
    let (index, offset) = clamp(paragraphs, at);
    let paragraph = &mut paragraphs[index];
    let place = split_runs(paragraph, offset);
    let tail = paragraph.runs.split_off(place);
    let mut next = TextParagraph {
        runs: tail,
        ..paragraph.clone()
    };
    next.normalize();
    paragraph.normalize();
    paragraphs.insert(index + 1, next);
    (index + 1, 0)
}

/// Deletes the text from `from` to `to`, joining paragraphs it crosses.
/// Gives where the text was.
pub(super) fn delete(paragraphs: &mut Vec<TextParagraph>, from: Spot, to: Spot) -> Spot {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    let (from, to) = (clamp(paragraphs, from), clamp(paragraphs, to));
    if from == to {
        return from;
    }
    let start = split_runs(&mut paragraphs[from.0], from.1);
    if from.0 == to.0 {
        let paragraph = &mut paragraphs[from.0];
        let end = split_runs(paragraph, to.1);
        paragraph.runs.drain(start..end);
        paragraph.normalize();
        return from;
    }
    let end = split_runs(&mut paragraphs[to.0], to.1);
    let kept: Vec<TextRun> = paragraphs[to.0].runs.split_off(end);
    paragraphs[from.0].runs.truncate(start);
    paragraphs[from.0].runs.extend(kept);
    paragraphs[from.0].normalize();
    paragraphs.drain(from.0 + 1..=to.0);
    from
}

/// The text from `from` to `to`, paragraphs ending in `'\n'` between them.
pub(super) fn text_between(paragraphs: &[TextParagraph], from: Spot, to: Spot) -> String {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    let mut out = String::new();
    let last = to.0.min(paragraphs.len().saturating_sub(1));
    for (index, paragraph) in paragraphs.iter().enumerate().take(last + 1).skip(from.0) {
        let body = text(paragraph);
        let start = if index == from.0 {
            from.1.min(body.len())
        } else {
            0
        };
        let end = if index == to.0 {
            to.1.min(body.len())
        } else {
            body.len()
        };
        if index > from.0 {
            out.push('\n');
        }
        out.push_str(&body[start..end.max(start)]);
    }
    out
}

/// Changes the formatting of the text from `from` to `to`.
pub(super) fn format_between(
    paragraphs: &mut [TextParagraph],
    from: Spot,
    to: Spot,
    mut change: impl FnMut(&mut RunFormat),
) {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    for index in from.0..=to.0.min(paragraphs.len().saturating_sub(1)) {
        let paragraph = &mut paragraphs[index];
        let length = text(paragraph).len();
        let start = if index == from.0 { from.1 } else { 0 };
        let end = if index == to.0 {
            to.1.min(length)
        } else {
            length
        };
        if end <= start {
            continue;
        }
        let first = split_runs(paragraph, start);
        let last = split_runs(paragraph, end);
        for run in &mut paragraph.runs[first..last] {
            change(&mut run.format);
        }
        paragraph.normalize();
    }
}

/// The formatting of each run from `from` to `to`; the formatting at
/// `from` when the stretch is empty.
pub(super) fn formats_between(
    paragraphs: &[TextParagraph],
    from: Spot,
    to: Spot,
) -> Vec<RunFormat> {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    let mut formats = Vec::new();
    let last = to.0.min(paragraphs.len().saturating_sub(1));
    for (index, paragraph) in paragraphs.iter().enumerate().take(last + 1).skip(from.0) {
        let length = text(paragraph).len();
        let start = if index == from.0 { from.1 } else { 0 };
        let end = if index == to.0 {
            to.1.min(length)
        } else {
            length
        };
        let mut at = 0;
        for run in &paragraph.runs {
            let run_end = at + run.text.len();
            if run_end > start && at < end {
                formats.push(run.format.clone());
            }
            at = run_end;
        }
    }
    if formats.is_empty() {
        formats.push(format_at(paragraphs, from));
    }
    formats
}

/// The text's end.
pub(super) fn end(paragraphs: &[TextParagraph]) -> Spot {
    let last = paragraphs.len().saturating_sub(1);
    (last, paragraphs.get(last).map_or(0, |p| text(p).len()))
}

/// The paragraphs a stretch from `from` to `to` covers, in order.
pub(super) fn paragraphs_between(from: Spot, to: Spot) -> std::ops::RangeInclusive<usize> {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    from.0..=to.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> RunFormat {
        RunFormat {
            bold: Some(true),
            ..RunFormat::default()
        }
    }

    fn paragraphs(lines: &[&str]) -> Vec<TextParagraph> {
        lines
            .iter()
            .map(|line| TextParagraph::plain(line))
            .collect()
    }

    fn texts(paragraphs: &[TextParagraph]) -> Vec<String> {
        paragraphs.iter().map(TextParagraph::text).collect()
    }

    #[test]
    fn typing_inserts_text_and_breaks_paragraphs() {
        let mut text = paragraphs(&["你好世界"]);
        let at = insert(&mut text, (0, 6), "，", &RunFormat::default());
        assert_eq!(texts(&text), ["你好，世界"]);
        assert_eq!(at, (0, 9));
        let at = split_paragraph(&mut text, at);
        assert_eq!(texts(&text), ["你好，", "世界"]);
        assert_eq!(at, (1, 0));
        let at = insert(&mut text, (1, 6), "\n再见\u{b}了", &RunFormat::default());
        assert_eq!(texts(&text), ["你好，", "世界", "再见\n了"]);
        assert_eq!(at, (2, 10));
    }

    #[test]
    fn a_new_paragraph_keeps_the_level_and_bullet() {
        let mut text = paragraphs(&["一二"]);
        text[0].level = 2;
        text[0].bullet = Some(kernova_slides::Bullet::dot());
        split_paragraph(&mut text, (0, 3));
        assert_eq!(text[1].level, 2);
        assert_eq!(text[1].bullet, text[0].bullet);
    }

    #[test]
    fn typed_text_takes_the_formatting_given_and_keeps_runs_apart() {
        let mut text = paragraphs(&["ab"]);
        insert(&mut text, (0, 1), "X", &bold());
        assert_eq!(text[0].runs.len(), 3);
        assert_eq!(text[0].runs[1].text, "X");
        assert_eq!(text[0].runs[1].format, bold());
        // Typing on after it goes into the same run.
        insert(&mut text, (0, 2), "Y", &bold());
        assert_eq!(text[0].runs[1].text, "XY");
        assert_eq!(format_at(&text, (0, 3)), bold());
        assert_eq!(format_at(&text, (0, 1)), RunFormat::default());
    }

    #[test]
    fn deleting_joins_paragraphs() {
        let mut text = paragraphs(&["第一段", "第二段", "第三段"]);
        let at = delete(&mut text, (0, 6), (2, 6));
        assert_eq!(texts(&text), ["第一段"]);
        assert_eq!(at, (0, 6));
        // Backspace at a paragraph's start joins it to the one before.
        let mut text = paragraphs(&["甲", "乙"]);
        let back = before(&text, (1, 0));
        assert_eq!(back, (0, 3));
        delete(&mut text, back, (1, 0));
        assert_eq!(texts(&text), ["甲乙"]);
    }

    #[test]
    fn formatting_a_stretch_splits_runs_at_its_ends() {
        let mut text = paragraphs(&["一二三四", "五六"]);
        format_between(&mut text, (0, 3), (1, 3), |format| format.bold = Some(true));
        assert_eq!(text[0].runs.len(), 2);
        assert_eq!(text[0].runs[1].text, "二三四");
        assert_eq!(text[1].runs[0].text, "五");
        assert_eq!(text[1].runs[0].format, bold());
        assert_eq!(text[1].runs[1].format, RunFormat::default());
        let formats = formats_between(&text, (0, 3), (0, 9));
        assert!(formats.iter().all(|format| format.bold == Some(true)));
        assert_eq!(text_between(&text, (0, 3), (1, 3)), "二三四\n五");
    }

    #[test]
    fn places_step_over_characters_and_whole_fields() {
        let mut text = paragraphs(&["页 "]);
        text[0].runs.push(TextRun {
            field: Some("slidenum".into()),
            ..TextRun::new("12")
        });
        text[0].runs.push(TextRun::new("张"));
        assert_eq!(after(&text, (0, 0)), (0, 3));
        assert_eq!(after(&text, (0, 4)), (0, 6));
        assert_eq!(before(&text, (0, 6)), (0, 4));
        assert_eq!(clamp(&text, (0, 5)), (0, 6));
        assert_eq!(word(&paragraphs(&["hello 世界"]), (0, 2)), ((0, 0), (0, 5)));
    }
}
