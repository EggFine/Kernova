//! What several tests need: numbers, documents and edits that look random but
//! are the same every run.

use crate::{
    Color, Comment, Document, EditError, FieldKind, ImageData, InlineImage, ListDef, ListRef,
    Metadata, Moment, Origin, PageEdge, PageKind, Paragraph, ParagraphProps, Position, Range, Run,
    RunProps, SectionStart, Stamp, StoryId, StoryKind, Style, StyleId, TableDef, TableId, Theme,
    ThemeColor, ThemeSlot, Transaction, Tx,
};

/// Numbers that look random but are the same every run.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub(crate) fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// A document with some paragraphs, and maybe a table, a list and a picture.
pub(crate) fn random_document(rng: &mut Rng) -> Document {
    let mut builder = Document::builder();
    for _ in 0..rng.below(5) + 1 {
        builder.push(random_paragraph(rng));
    }
    let mut doc = builder.build();
    for _ in 0..rng.below(8) {
        random_edit(&mut doc, rng);
    }
    doc
}

pub(crate) fn random_paragraph(rng: &mut Rng) -> Paragraph {
    let mut paragraph = Paragraph::new();
    for _ in 0..rng.below(4) {
        let props = random_props(rng);
        paragraph.push(Run::styled(random_text(rng), props));
    }
    if rng.chance(20) {
        paragraph.style = StyleId::heading(1);
    }
    paragraph
}

fn random_text(rng: &mut Rng) -> &'static str {
    ["a", "bc", "你好", "，", "word ", "\n", "é", "12"][rng.below(8)]
}

fn random_props(rng: &mut Rng) -> RunProps {
    RunProps {
        bold: [None, None, Some(true)][rng.below(3)],
        font_size: [None, None, Some(12.0), Some(20.0)][rng.below(4)],
        style: rng.chance(10).then_some(StyleId::INLINE_CODE),
        color: rng.chance(20).then(|| random_color(rng)),
        ..RunProps::default()
    }
}

fn random_color(rng: &mut Rng) -> Color {
    let slot = ThemeSlot::ALL[rng.below(12)];
    match rng.below(3) {
        0 => Color::rgb(1, 2, 3),
        1 => Color::theme(slot),
        _ => Color::theme(ThemeColor::darker(slot, 0.25)),
    }
}

/// Whether what follows the theme looks as the document's theme has it.
pub(crate) fn looks_right(doc: &Document) -> bool {
    let palette = doc.theme().palette();
    let right = |props: &RunProps| {
        let mut colors = props.colors();
        colors.all(|color| color.to_hex() == color.resolved(&palette).to_hex())
    };
    let mut runs = doc
        .all_paragraphs()
        .flat_map(|(_, paragraph)| &paragraph.runs);
    runs.all(|run| right(&run.props)) && doc.styles().iter().all(|style| right(&style.run))
}

fn random_position(doc: &Document, rng: &mut Rng) -> Position {
    let blocks = doc.all_blocks();
    let block = loop {
        let block = &blocks[rng.below(blocks.len())];
        if !block.is_boundary() {
            break block;
        }
    };
    let paragraph = block.as_paragraph().unwrap();
    let mut offset = rng.below(paragraph.len() + 1);
    while !paragraph.is_char_boundary(offset) {
        offset -= 1;
    }
    Position::new(block.id, offset)
}

pub(crate) fn random_range(doc: &Document, rng: &mut Rng) -> Range {
    let start = random_position(doc, rng);
    let end = match rng.chance(70) {
        true => {
            let paragraph = doc.paragraph(start.block).unwrap();
            let mut offset = rng.below(paragraph.len() + 1);
            while !paragraph.is_char_boundary(offset) {
                offset -= 1;
            }
            Position::new(start.block, offset)
        }
        false => random_position(doc, rng),
    };
    Range::new(start, end)
}

/// Makes some edit an editor can make, and returns it. An edit the document
/// refuses, as one that would break a table, comes out empty.
pub(crate) fn random_edit(doc: &mut Document, rng: &mut Rng) -> Transaction {
    let kind = rng.below(44);
    let by = rng.chance(30).then(|| random_stamp(rng));
    let edited = match by {
        Some(by) => doc.edit_tracked(Origin::User, by, |tx| random_change(tx, kind, rng)),
        None => doc.edit(Origin::User, |tx| random_change(tx, kind, rng)),
    };
    edited
        .map(|(_, transaction)| transaction)
        .unwrap_or_default()
}

pub(crate) fn random_stamp(rng: &mut Rng) -> Stamp {
    let name = ["Ada", "Ben"][rng.below(2)];
    Stamp::new(name, Moment::new(20 * rng.below(9) as i64, 0))
}

fn random_change(tx: &mut Tx<'_>, kind: usize, rng: &mut Rng) -> Result<(), EditError> {
    let at = random_position(tx.doc(), rng);
    let block = at.block;
    let tables: Vec<TableId> = tx.doc().tables().keys().copied().collect();
    let table = tables.get(rng.below(tables.len().max(1))).copied();
    let grid = table.and_then(|id| tx.doc().table(id).cloned());
    match (kind, table, grid) {
        (0..=4, ..) => tx.insert_text(at, random_text(rng)).map(drop),
        (5..=7, ..) => {
            let range = random_range(tx.doc(), rng);
            tx.delete(range).map(drop)
        }
        (8 | 9, ..) => tx.split_block(at).map(drop),
        (10..=12, ..) => {
            let range = random_range(tx.doc(), rng);
            let (bold, size) = (rng.chance(50), rng.below(4));
            let color = random_color(rng);
            tx.format_text(range, |props| match size {
                3 => props.color = Some(color),
                0 => props.bold = bold.then_some(true),
                1 => props.font_size = Some(if bold { 12.0 } else { 20.0 }),
                _ => *props = RunProps::default(),
            })
        }
        (13, ..) => {
            let style =
                [StyleId::NORMAL, StyleId::QUOTE, StyleId::heading(2)][rng.below(3)].clone();
            tx.set_paragraph_style(block, style)
        }
        (14, ..) => {
            let what = rng.below(3);
            tx.update_paragraph(block, |paragraph| match what {
                0 => paragraph.props.indent_left = Some(12.0),
                1 => paragraph.props.page_break_before = Some(true),
                _ => paragraph.props = ParagraphProps::default(),
            })
        }
        (15, ..) => {
            let new = random_paragraph(rng);
            tx.update_paragraph(block, |paragraph| paragraph.runs = new.runs)
        }
        (16, ..) => {
            let new = (0..rng.below(3) + 1)
                .map(|_| random_paragraph(rng))
                .collect();
            let after = rng.chance(80).then_some(block);
            tx.insert_paragraphs(after, new).map(drop)
        }
        (17, ..) => tx.remove_block(block),
        (18, ..) => {
            let new = (0..rng.below(3) + 1)
                .map(|_| random_paragraph(rng))
                .collect();
            tx.insert_fragment(at, new).map(drop)
        }
        (19, ..) => {
            let other = random_position(tx.doc(), rng).block;
            let after = rng.chance(80).then(|| random_position(tx.doc(), rng).block);
            tx.move_blocks(block, other, after)
        }
        (20, ..) => {
            let list = match tx.doc().lists().keys().next_back() {
                Some(list) if rng.chance(70) => *list,
                _ => tx.define_list(ListDef::ordered(1))?,
            };
            if rng.chance(20) {
                tx.update_list(list, ListDef::bullet())?;
            }
            tx.set_list(block, Some(ListRef { list, level: 0 }))
        }
        (21, ..) => {
            let mut style = Style::paragraph(StyleId::new("Mine"), "Mine");
            style.run.bold = rng.chance(50).then_some(true);
            style.run.font_size = [None, Some(30.0)][rng.below(2)];
            style.run.color = rng.chance(50).then(|| random_color(rng));
            tx.set_style(style.clone())?;
            match rng.chance(50) {
                true => tx.set_paragraph_style(block, style.id),
                false => Ok(()),
            }
        }
        (22, ..) => {
            let mut page = *tx.doc().page();
            page.margins.left = 10.0 * rng.below(5) as f32;
            tx.set_page(page)?;
            tx.set_meta(Metadata {
                title: rng.chance(50).then(|| random_text(rng).to_owned()),
                author: rng.chance(50).then(|| random_text(rng).to_owned()),
                ..Metadata::default()
            })
        }
        (23, ..) => {
            let (rows, columns) = (rng.below(3) + 1, rng.below(3) + 1);
            tx.insert_table(at, TableDef::new(rows, columns, 100.0))
                .map(drop)
        }
        (24, Some(id), Some(grid)) => match rng.chance(50) {
            true => tx.insert_rows(id, rng.below(grid.rows.len() + 1), rng.below(2) + 1),
            false => tx.insert_columns(id, rng.below(grid.columns.len() + 1), rng.below(2) + 1),
        }
        .map(drop),
        (25, Some(id), Some(grid)) => match rng.chance(50) {
            true => tx.remove_rows(id, &[grid.rows[rng.below(grid.rows.len())].id]),
            false => tx.remove_columns(id, &[grid.columns[rng.below(grid.columns.len())].id]),
        },
        (26, Some(id), Some(grid)) => {
            let (row, column) = (rng.below(grid.rows.len()), rng.below(grid.columns.len()));
            match rng.chance(70) {
                true => {
                    let rows = row..rng.below(grid.rows.len() - row) + row + 1;
                    let columns = column..rng.below(grid.columns.len() - column) + column + 1;
                    tx.merge_cells(id, rows, columns).map(drop)
                }
                false => tx.split_cell(id, row, column),
            }
        }
        (36, ..) => {
            let mut theme = Theme::default();
            theme.colors.accents[rng.below(6)] = Color::rgb(rng.below(256) as u8, 7, 9);
            theme.colors.dark1 = [Color::BLACK, Color::rgb(9, 9, 9)][rng.below(2)];
            tx.set_theme(theme)
        }
        (37 | 38, ..) => {
            let text = vec![random_paragraph(rng)];
            let comment = Comment::new(Stamp::new("Ada", Moment::new(60 * rng.below(9) as i64, 0)));
            let first = tx.doc().comments().keys().next_back().copied();
            match first.filter(|_| rng.chance(30)) {
                Some(first) => tx.reply_to_comment(first, comment, text).map(drop),
                None => {
                    let range = random_range(tx.doc(), rng);
                    tx.add_comment(range, comment, text).map(drop)
                }
            }
        }
        (40..=43, ..) => {
            let range = random_range(tx.doc(), rng);
            let changes = tx.doc().tracked_changes();
            let change = changes.get(rng.below(changes.len().max(1))).cloned();
            match (rng.below(4), change) {
                (0, Some(change)) => tx.accept(&change),
                (1, Some(change)) => tx.reject(&change),
                (2, _) => tx.accept_in(range),
                _ => tx.reject_in(range),
            }
        }
        (39, ..) => {
            let ids: Vec<StoryId> = tx.doc().comments().keys().copied().collect();
            match ids.get(rng.below(ids.len().max(1))) {
                Some(id) if rng.chance(50) => tx.remove_comment(*id),
                Some(id) => tx.update_comment(*id, |comment| comment.done = !comment.done),
                None => Ok(()),
            }
        }
        (28 | 29, ..) => {
            let new = (0..rng.below(3)).map(|_| random_paragraph(rng)).collect();
            let kind = [StoryKind::Footnote, StoryKind::TextBox][rng.below(2)];
            tx.add_story(kind, new).map(drop)
        }
        (31, ..) => {
            let start = [SectionStart::NextPage, SectionStart::Continuous][rng.below(2)];
            tx.insert_section_break(at, start).map(drop)
        }
        (32, ..) => {
            let spans = tx.doc().section_spans();
            tx.remove_section_break(spans[rng.below(spans.len())].id)
        }
        (33 | 34, ..) => {
            let spans = tx.doc().section_spans();
            let id = spans[rng.below(spans.len())].id;
            match rng.below(4) {
                0 => tx.update_section(id, |section| {
                    section.first_page_number = section.first_page_number.xor(Some(1));
                    section.page.margins.top += 1.0;
                }),
                1 => tx.update_section(id, |section| {
                    section.different_first_page = !section.different_first_page;
                    section.headers.usual = None;
                }),
                2 => tx.update_settings(|settings| {
                    settings.different_even_pages = !settings.different_even_pages;
                }),
                _ => {
                    let edge = [PageEdge::Header, PageEdge::Footer][rng.below(2)];
                    let kind = [PageKind::Usual, PageKind::First][rng.below(2)];
                    let new = (0..rng.below(2)).map(|_| random_paragraph(rng)).collect();
                    tx.add_page_story(id, edge, kind, new).map(drop)
                }
            }
        }
        (35, ..) => {
            let field = Run::field(FieldKind::PageNumber, random_props(rng));
            tx.insert_text_with(at, &field.text, field.props).map(drop)
        }
        (30, ..) => {
            let story = tx.doc().stories().next().map(|(story, _)| story);
            story.map_or(Ok(()), |story| tx.remove_story(story))
        }
        (27, Some(id), Some(grid)) => match rng.below(3) {
            0 => tx.remove_table(id).map(drop),
            1 => tx.update_table(id, |table| table.borders = !table.borders),
            _ => {
                let row = rng.below(grid.rows.len());
                tx.update_table(id, |table| {
                    table.rows[row].header = !table.rows[row].header;
                    table.columns[0].width += 5.0;
                })
            }
        },
        _ => {
            let data = ImageData::from_bytes(crate::image::tests::tiny_png()).unwrap();
            let image = tx.add_image(data)?;
            let shown = InlineImage {
                placement: None,
                image,
                width: 10.0,
                height: 10.0,
            };
            tx.insert_image(at, shown).map(drop)
        }
    }
}

/// The seeds a random test runs with: `count` of them, or as many as
/// `KERNOVA_SEEDS` says, from `KERNOVA_FIRST_SEED` on.
pub(crate) fn seeds(count: u64) -> std::ops::Range<u64> {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = number("KERNOVA_FIRST_SEED").unwrap_or(0);
    first..first + number("KERNOVA_SEEDS").unwrap_or(count)
}
