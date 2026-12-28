//! A look at a file before it takes the place of the one it was made from:
//! does it hold together, and does it say what the document says?

use super::base;
use super::names::{Numbered, numbers_in, texts};
use super::props::formatted;
use crate::import::read;
use crate::units::{half_points, unsigned_twips};
use crate::{DocxError, theme};
use kernova_document::{
    BlockId, CommentThread, Document, IMAGE_CHAR, Paragraph, ParagraphProps, Position, Range,
    RunProps, Section, StoryId, StoryKind, StyleId, TableDef, TrackedEdit,
};
use kernova_ooxml::edit::new_faults;
use std::collections::HashMap;

/// What reading a file back showed.
pub(super) struct Checked {
    /// The numbers that what is in the file has in the document.
    pub ids: Vec<u64>,
    /// The first thing that looks otherwise than it is to, if something does.
    pub look: Option<String>,
}

/// Reads the file that was made for `now` from `source`. It is an error if
/// the file does not hold together or something is not in it. That
/// something only looks otherwise is no reason to keep a person from saving
/// their work.
pub(super) fn check(source: &[u8], bytes: &[u8], now: &Document) -> Result<Checked, DocxError> {
    let fault = |message: String| Err(DocxError::Check(message));
    let (faults, back) = std::thread::scope(|threads| {
        let faults = threads.spawn(|| new_faults(source, bytes));
        let back = read(bytes, false);
        (faults.join().expect("looking for faults"), back)
    });
    if let Some(found) = faults?.first() {
        return fault(found.clone());
    }
    let mut back = match back {
        Ok(read) => read,
        Err(error) => return fault(error.to_string()),
    };
    if back.document.settings().remove_personal_information {
        back.unname();
    }
    // Headers and footers that no section shows are not written.
    let now = now.without_unused();
    let mut stories = Vec::new();
    let mut look = None;
    if let Some(found) = difference(&back.document, &now, &mut stories, &mut look) {
        return fault(found);
    }
    let paragraphs: Vec<_> = (stories.iter())
        .flat_map(|(a, b)| {
            let (old, new) = both(&back.document, *a, &now, *b);
            let ends = last_filler(&back.document, *a).zip(last_filler(&now, *b));
            old.into_iter().zip(new).chain(ends)
        })
        .collect();
    Ok(Checked {
        ids: numbers_in(&back.document, &now, &stories, &paragraphs),
        look,
    })
}

/// What the document that was read back does not have, or has elsewhere.
/// Collects which text of the one is which of the other, and the first thing
/// that only looks otherwise.
fn difference(
    read: &Document,
    now: &Document,
    stories: &mut Vec<(StoryId, StoryId)>,
    look: &mut Option<String>,
) -> Option<String> {
    let (was_sections, sections) = (read.section_spans(), now.section_spans());
    if was_sections.len() != sections.len() {
        return Some(format!(
            "{} != {} sectPr",
            was_sections.len(),
            sections.len()
        ));
    }
    for (a, b) in was_sections.iter().zip(&sections) {
        let (Some(old), Some(new)) = (read.section(a.id), now.section(b.id)) else {
            return Some(format!("sectPr {}", b.id.0));
        };
        let found = section_difference(old, new);
        if let Some(what) = found.lost {
            return Some(format!("sectPr {} {what}", b.id.0));
        }
        if let Some(what) = found.look {
            look.get_or_insert_with(|| format!("sectPr {} {what}", b.id.0));
        }
    }
    if read.settings() != now.settings() || read.meta() != now.meta() {
        look.get_or_insert_with(|| "settings".into());
    }
    if theme::is_needed(now) && read.theme() != now.theme() {
        look.get_or_insert_with(|| "a:theme".into());
    }
    if let Some(found) = comment_difference(read, now, stories) {
        return Some(found);
    }
    let (old, new) = (page_texts(read), page_texts(now));
    if old.len() != new.len() {
        return Some(format!("{} != {} parts", old.len(), new.len()));
    }
    for (index, (a, b)) in old.into_iter().zip(new).enumerate() {
        let mut other = None;
        if let Some(found) = text_difference(read, a, now, b, &mut other) {
            return Some(format!("{index}: {found}"));
        }
        if let Some(found) = other {
            look.get_or_insert_with(|| format!("{index}: {found}"));
        }
        stories.push((a, b));
    }
    None
}

/// The body, and the headers and footers in the order the sections show them.
fn page_texts(doc: &Document) -> Vec<StoryId> {
    let mut texts = texts(doc);
    let kinds: HashMap<StoryId, StoryKind> = doc.stories().collect();
    texts.retain(|id| {
        let kind = kinds.get(id);
        kind.is_none_or(|kind| matches!(kind, StoryKind::Header | StoryKind::Footer))
    });
    texts
}

/// Whether the comments are on the same text, and say the same.
fn comment_difference(
    read: &Document,
    now: &Document,
    stories: &mut Vec<(StoryId, StoryId)>,
) -> Option<String> {
    let (old, new) = (read.comment_threads(), now.comment_threads());
    if old.len() != new.len() {
        return Some(format!("{} != {} comments", old.len(), new.len()));
    }
    let (a, b) = both(read, StoryId::BODY, now, StoryId::BODY);
    let numbered = |paragraphs: Paragraphs<'_>| -> HashMap<BlockId, usize> {
        let ids = paragraphs.into_iter().map(|(id, _)| id);
        ids.zip(0..).collect()
    };
    let (a, b) = (numbered(a), numbered(b));
    let place = |doc: &Document, at: Position| {
        let index = if std::ptr::eq(doc, read) { &a } else { &b };
        let letters = doc.paragraph(at.block).map(|paragraph| {
            let text = paragraph.text();
            text.get(..at.offset)
                .unwrap_or(&text)
                .chars()
                .filter(is_kept)
                .count()
        });
        (index.get(&at.block).copied(), letters)
    };
    let said = |doc: &Document, thread: &CommentThread| {
        let comments = thread.comments().map(|id| {
            let blocks = doc.story(id).unwrap_or_default().iter();
            let texts = blocks.filter_map(|block| Some(block.as_paragraph()?.text()));
            let text: String = texts
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .filter(is_kept)
                .collect();
            let comment = doc.comment(id);
            let author = comment.map(|comment| comment.by.author.name().trim().to_owned());
            (text, author, comment.map(|comment| comment.done))
        });
        comments.collect::<Vec<_>>()
    };
    let of = |doc: &Document, threads: Vec<CommentThread>| -> Vec<(_, _, Vec<StoryId>)> {
        let found = threads.iter().map(|thread| {
            let on = without_empty_ends(doc, thread.on);
            let on = [on.start, on.end].map(|at| place(doc, at));
            (on, said(doc, thread), thread.comments().collect())
        });
        found.collect()
    };
    let mut old = of(read, old);
    for (on, said, comments) in of(now, new) {
        // One that starts or ends within a formula is on all of that.
        let is_like = |(was, text, _): &(_, _, _)| {
            let [start, end]: &[(Option<usize>, Option<usize>); 2] = was;
            (start.0, end.0) == (on[0].0, on[1].0)
                && start.1 <= on[0].1
                && end.1 >= on[1].1
                && *text == said
        };
        let same = old
            .iter()
            .position(|(was, text, _)| *was == on && *text == said);
        match same.or_else(|| old.iter().position(is_like)) {
            Some(place) => stories.extend(old.swap_remove(place).2.into_iter().zip(comments)),
            None => return Some(format!("w:comment {on:?}")),
        }
    }
    None
}

/// Whether a file can hold a character.
fn is_kept(ch: &char) -> bool {
    !ch.is_control() && !matches!(ch, '\u{fffe}' | '\u{ffff}')
        || matches!(ch, '\n' | '\t' | '\u{c}' | '\u{e}')
}

type Paragraphs<'d> = Vec<Numbered<'d>>;

fn paragraphs(doc: &Document, story: StoryId) -> Paragraphs<'_> {
    let blocks = doc.story(story).unwrap_or_default().iter();
    let mut paragraphs: Paragraphs<'_> = blocks
        .filter_map(|block| Some((block.id, block.as_paragraph()?)))
        .collect();
    if last_filler(doc, story).is_some() {
        paragraphs.pop();
    }
    paragraphs
}

/// The empty paragraph that a text which ends with a table is given, and so
/// is a last section without any.
fn last_filler(doc: &Document, story: StoryId) -> Option<Numbered<'_>> {
    let mut blocks = doc.story(story)?.iter().rev();
    let last = blocks.next()?;
    let before = blocks.next()?.as_paragraph()?;
    let needs_more = before.cell.is_some() || before.section.is_some();
    let paragraph = last.as_paragraph().filter(|last| last.is_empty());
    Some((last.id, paragraph.filter(|_| needs_more)?))
}

/// The paragraphs of a text that was read back and of what it was made
/// from.
fn both<'d>(
    read: &'d Document,
    a: StoryId,
    now: &'d Document,
    b: StoryId,
) -> (Paragraphs<'d>, Paragraphs<'d>) {
    let (mut old, new) = (paragraphs(read, a), paragraphs(now, b));
    // A cell of a table within a cell has a paragraph even when it lost all
    // that it had.
    let place = |doc: &Document, paragraph: &Paragraph| {
        let cell = paragraph.cell?;
        doc.table(cell.table)?.cell_index(cell)
    };
    let is_like = |own: &Paragraph, other: &Paragraph| {
        place(read, own) == place(now, other)
            && paragraph_difference(read, own, now, other).is_nothing()
    };
    let mut more = old.len().saturating_sub(new.len());
    let mut at = 0;
    old.retain(|(_, own)| {
        let is_filler = more > 0
            && own.cell.is_some()
            && own.is_empty()
            && !(new.get(at)).is_some_and(|(_, other)| is_like(own, other));
        match is_filler {
            true => more -= 1,
            false => at += 1,
        }
        !is_filler
    });
    (old, new)
}

fn text_difference(
    read: &Document,
    a: StoryId,
    now: &Document,
    b: StoryId,
    look: &mut Option<String>,
) -> Option<String> {
    let (old, new) = both(read, a, now, b);
    if old.len() != new.len() {
        return Some(format!("{} != {} w:p", old.len(), new.len()));
    }
    let mut last = None;
    for (at, ((_, a), (_, b))) in old.into_iter().zip(new).enumerate() {
        let found = paragraph_difference(read, a, now, b);
        if let Some(what) = found.lost {
            return Some(format!("w:p {}: {what}", at + 1));
        }
        if let Some(what) = found.look {
            look.get_or_insert_with(|| format!("w:p {}: {what}", at + 1));
        }
        if let (Some(a), Some(b)) = (a.cell, b.cell) {
            if last != Some(b.table) {
                let tables = read.table(a.table).zip(now.table(b.table));
                let Some((a, b)) = tables.filter(|(a, b)| has_same_cells(a, b)) else {
                    return Some(format!("w:tbl at w:p {}", at + 1));
                };
                if !looks_the_same(a, b) {
                    look.get_or_insert_with(|| format!("w:tblPr at w:p {}", at + 1));
                }
            }
            last = Some(b.table);
            let places = (read.table(a.table).and_then(|table| table.cell_index(a)))
                .zip(now.table(b.table).and_then(|table| table.cell_index(b)));
            if !places.is_some_and(|(a, b)| a == b) {
                return Some(format!("w:tc at w:p {}", at + 1));
            }
        } else if a.cell.is_some() || b.cell.is_some() {
            return Some(format!("w:tbl at w:p {}", at + 1));
        }
    }
    None
}

/// What two that should be the same differ in: the first thing that one of
/// them does not have, and the first that only looks otherwise.
#[derive(Default)]
struct Difference {
    lost: Option<&'static str>,
    look: Option<&'static str>,
}

impl Difference {
    fn is_nothing(&self) -> bool {
        self.lost.is_none() && self.look.is_none()
    }
}

fn paragraph_difference(
    read: &Document,
    a: &Paragraph,
    now: &Document,
    b: &Paragraph,
) -> Difference {
    let list = |doc: &Document, paragraph: &Paragraph| {
        let list = paragraph.list?;
        Some((doc.list(list.list).cloned(), list.level))
    };
    let style = |doc: &Document, paragraph: &Paragraph| {
        doc.styles()
            .get(&paragraph.style)
            .map(|style| style.name.to_lowercase())
    };
    let mut found = Difference::default();
    if a.section.is_some() != b.section.is_some() {
        found.lost = Some("sectPr");
    } else if a.list.is_some() != b.list.is_some() {
        found.lost = Some("numPr");
    } else if list(read, a) != list(now, b) {
        found.look = Some("numPr");
    } else if style(read, a) != style(now, b)
        && (a.style == StyleId::NORMAL) != (b.style == StyleId::NORMAL)
    {
        found.look = Some("pStyle");
    } else if a.props.alignment != b.props.alignment {
        found.look = Some("jc");
    }
    // What someone put in or took out is not to become text like any other.
    let marks = |paragraph: &Paragraph| {
        let edits = [paragraph.mark_inserted(), paragraph.mark_deleted()];
        edits.map(|edit| edit.is_some())
    };
    if found.lost.is_none() && marks(a) != marks(b) {
        found.lost = Some("w:pPr w:ins w:del");
    }
    if found.look.is_none() {
        found.look = paragraph_change_difference(a, b);
    }
    let (mut old, mut new) = (letters(a), letters(b));
    while found.lost.is_none() {
        match (old.next(), new.next()) {
            (None, None) => break,
            (Some((one, old)), Some((other, new))) => {
                if one != other {
                    found.lost = Some("w:t");
                } else if matches!(
                    new.content(),
                    Some(kernova_document::scholar::Content::Note { .. })
                ) {
                    // Imported marks are small pictures. The note text and
                    // formatting must still be identical.
                    if old.content() != new.content() {
                        found.lost = Some("note text");
                    }
                } else if old.image.is_some() != new.image.is_some() || old.field != new.field {
                    found.lost = Some("w:drawing");
                } else if old.inserted().is_some() != new.inserted().is_some() {
                    found.lost = Some("w:ins");
                } else if old.deleted().is_some() != new.deleted().is_some() {
                    found.lost = Some("w:del");
                } else if found.look.is_none() {
                    found.look = look_difference(old, new);
                }
            }
            _ => found.lost = Some("w:t"),
        }
    }
    found
}

/// What a comment is on without the empty paragraphs at its ends, which are
/// not commented on unless there is nothing else.
fn without_empty_ends(doc: &Document, on: Range) -> Range {
    let is_empty = |at: Position| doc.paragraph(at.block).is_some_and(Paragraph::is_empty);
    let ends = [is_empty(on.start), is_empty(on.end)];
    if on.start.block == on.end.block || ends == [false, false] {
        return on;
    }
    let all = doc.paragraphs().skip_while(|(id, _)| *id != on.start.block);
    let mut inside = Vec::new();
    for (id, paragraph) in all {
        if !paragraph.is_empty() {
            inside.push(Range::new(
                Position::new(id, 0),
                Position::new(id, paragraph.len()),
            ));
        }
        if id == on.end.block {
            break;
        }
    }
    let (Some(first), Some(last)) = (inside.first(), inside.last()) else {
        return on;
    };
    Range::new(
        if ends[0] { first.start } else { on.start },
        if ends[1] { last.end } else { on.end },
    )
}

/// The letters of a paragraph that a file can hold, with their formatting.
fn letters(paragraph: &Paragraph) -> impl Iterator<Item = (char, &RunProps)> {
    paragraph.runs.iter().flat_map(|run| {
        let text = if matches!(
            run.props.content(),
            Some(kernova_document::scholar::Content::Note { .. })
        ) {
            "\u{fffc}"
        } else {
            run.text.as_str()
        };
        let letters = text.chars().filter(is_kept);
        // A picture without data cannot be written.
        letters.map(|ch| {
            (
                if run.props.is_object() {
                    IMAGE_CHAR
                } else {
                    ch
                },
                &run.props,
            )
        })
    })
}

/// Whether two say that the same person did something, by moving it or not.
fn is_by_same(a: Option<&TrackedEdit>, b: Option<&TrackedEdit>) -> bool {
    let says = |edit: Option<&TrackedEdit>| {
        edit.map(|edit| {
            let name = edit.by.author.name().trim().to_owned();
            (name, edit.moved.is_some())
        })
    };
    says(a) == says(b)
}

/// What the tracked changes of two paragraphs as wholes differ in.
fn paragraph_change_difference(a: &Paragraph, b: &Paragraph) -> Option<&'static str> {
    if !is_by_same(a.mark_inserted(), b.mark_inserted())
        || !is_by_same(a.mark_deleted(), b.mark_deleted())
    {
        return Some("w:pPr w:author");
    }
    let is_same = match (base::formatted(a), base::formatted(b)) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let (x, y) = (&a.format, &b.format);
            a.by.author.name().trim() == b.by.author.name().trim()
                && x.props.alignment == y.props.alignment
                && x.list.map(|list| list.level) == y.list.map(|list| list.level)
        }
        // What the file does not say is what a table's style says, so that
        // it can be as it was once the file is read.
        (None, Some(was)) => {
            let (was, now) = (&was.format.props, &a.props);
            let lengths = |props: &ParagraphProps| {
                [
                    props.indent_left,
                    props.indent_right,
                    props.first_line_indent,
                    props.space_before,
                    props.space_after,
                ]
            };
            let mut lengths = lengths(was).into_iter().zip(lengths(now));
            lengths.all(|(a, b)| a.zip(b).map_or(a == b, |(a, b)| (a - b).abs() < 0.1))
                && was.alignment == now.alignment
                && was.line_spacing == now.line_spacing
        }
        (Some(_), None) => false,
    };
    (!is_same).then_some("w:pPrChange")
}

/// What letters with these properties look different in.
fn look_difference(a: &RunProps, b: &RunProps) -> Option<&'static str> {
    let size = |props: &RunProps| props.font_size.map(half_points);
    let name = |name: &Option<String>| name.as_deref().map(|name| name.trim().to_owned());
    let color = |props: &RunProps| props.color.map(|color| color.to_hex());
    let same = [
        ("w:b", a.bold == b.bold),
        ("w:i", a.italic == b.italic),
        ("w:u", a.underline == b.underline),
        ("w:strike", a.strikethrough == b.strikethrough),
        ("w:vertAlign", a.vertical_align == b.vertical_align),
        ("w:highlight", a.highlight == b.highlight),
        ("w:color", color(a) == color(b)),
        ("w:sz", size(a) == size(b)),
        ("w:rFonts", name(&a.font_family) == name(&b.font_family)),
        ("w:ins w:author", is_by_same(a.inserted(), b.inserted())),
        ("w:del w:author", is_by_same(a.deleted(), b.deleted())),
        ("w:rPrChange", {
            match (formatted(a), formatted(b)) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.by.author.name().trim() == b.by.author.name().trim()
                        && look_difference(&a.props, &b.props).is_none()
                }
                _ => false,
            }
        }),
    ];
    same.iter().find(|(_, same)| !same).map(|(name, _)| *name)
}

fn has_same_cells(a: &TableDef, b: &TableDef) -> bool {
    let areas = |table: &TableDef| {
        let mut areas: Vec<(usize, usize, usize, usize)> = (table.areas().into_iter())
            .map(|(rows, columns)| (rows.start, rows.end, columns.start, columns.end))
            .collect();
        areas.sort_unstable();
        areas
    };
    let changed = |table: &TableDef| -> Vec<[bool; 2]> {
        let rows = table.rows.iter();
        rows.map(|row| [row.inserted(), row.deleted()].map(|edit| edit.is_some()))
            .collect()
    };
    changed(a) == changed(b) && a.columns.len() == b.columns.len() && areas(a) == areas(b)
}

fn looks_the_same(a: &TableDef, b: &TableDef) -> bool {
    let widths = |table: &TableDef| -> Vec<i64> {
        let columns = table.columns.iter();
        columns
            .map(|column| unsigned_twips(column.width).max(1))
            .collect()
    };
    a.borders == b.borders
        && a.rows
            .iter()
            .map(|row| row.header)
            .eq(b.rows.iter().map(|row| row.header))
        && a.rows.iter().zip(&b.rows).all(|(a, b)| {
            is_by_same(a.inserted(), b.inserted()) && is_by_same(a.deleted(), b.deleted())
        })
        && (widths(a).iter().zip(widths(b))).all(|(a, b)| a.abs_diff(b) <= 1)
}

/// What two sections differ in.
fn section_difference(a: &Section, b: &Section) -> Difference {
    let near = |a: f32, b: f32| (a - b).abs() < 0.06;
    let (one, other) = (&a.page, &b.page);
    let (m, n) = (&one.margins, &other.margins);
    let sides = [
        (m.top, n.top),
        (m.right, n.right),
        (m.bottom, n.bottom),
        (m.left, n.left),
        (m.header, n.header),
        (m.footer, n.footer),
    ];
    let same = [
        ("w:type", a.start == b.start),
        (
            "w:pgNumType",
            a.first_page_number == b.first_page_number
                && a.page_number_format == b.page_number_format,
        ),
        (
            "w:titlePg",
            a.different_first_page == b.different_first_page,
        ),
        (
            "w:pgSz",
            near(one.width, other.width) && near(one.height, other.height),
        ),
        ("w:pgMar", sides.iter().all(|(a, b)| near(*a, *b))),
    ];
    let there = [
        (
            "w:headerReference",
            a.headers.iter().count() == b.headers.iter().count(),
        ),
        (
            "w:footerReference",
            a.footers.iter().count() == b.footers.iter().count(),
        ),
    ];
    let first = |all: &[(&'static str, bool)]| {
        let other = all.iter().find(|(_, same)| !same);
        other.map(|(name, _)| *name)
    };
    Difference {
        lost: first(&there),
        look: first(&same),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileKind, export_as};
    use kernova_document::{Color, Run};

    fn document(paragraphs: &[(&str, Option<Color>)]) -> Document {
        let mut builder = Document::builder();
        for (text, color) in paragraphs {
            let mut run = Run::new(*text);
            run.props.color = *color;
            builder.push(Paragraph::new().with_run(run));
        }
        builder.build()
    }

    /// What a check says of a file with `was` in it that is to have `now`.
    fn checked(was: &Document, now: &Document) -> Result<Option<String>, DocxError> {
        let bytes = export_as(was, FileKind::Document).unwrap().bytes;
        check(&bytes, &bytes, now).map(|checked| checked.look)
    }

    #[test]
    fn only_what_is_gone_keeps_a_file_from_being_saved() {
        let red = Some(Color::rgb(255, 0, 0));
        let plain = document(&[("一二三", None), ("四五六", None)]);
        let coloured = document(&[("一二三", None), ("四五六", red)]);
        assert_eq!(checked(&plain, &plain).unwrap(), None);
        for (was, now) in [(&plain, &coloured), (&coloured, &plain)] {
            assert_eq!(checked(was, now).unwrap().unwrap(), "0: w:p 2: w:color");
        }

        // A letter that is gone is told, also behind one that looks otherwise.
        let less = document(&[("一二三", None), ("四五", None)]);
        for (was, now) in [(&less, &coloured), (&coloured, &less), (&plain, &less)] {
            let Err(DocxError::Check(found)) = checked(was, now) else {
                panic!("a letter went missing without a word");
            };
            assert_eq!(found, "0: w:p 2: w:t");
        }
        let one = document(&[("一二三", None)]);
        assert!(checked(&one, &plain).is_err() && checked(&plain, &one).is_err());
    }
}
