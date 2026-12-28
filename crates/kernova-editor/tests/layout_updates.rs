//! Laying out only what an edit touched gives the same pages as laying out
//! everything, whatever the edits.

mod common;

use common::{Long, Numbers, long_document, prose, push_table, text_system};
use gpui_kit::{Pixels, Point, WindowTextSystem};
use kernova_document::{
    Alignment, BlockId, CellRef, Changes, Document, EditError, FieldKind, IMAGE_CHAR, ImageData,
    ImageFormat, InlineImage, LINE_BREAK, LineSpacing, ListDef, ListId, ListRef, Moment,
    NumberFormat, Origin, PAGE_BREAK, PageEdge, PageKind, PageSetup, Paragraph, ParagraphProps,
    Position, Range, Run, RunProps, SectionId, SectionStart, Stamp, StoryId, StyleId, TableDef,
    TableId, Transaction, Tx, View,
};
use kernova_editor::fonts::FontBook;
use kernova_editor::layout::{DocumentLayout, LineRef, Look, Markup, PlacedLine, TextPiece};
use std::collections::HashSet;

/// Small pages, so that a short document has many of them.
fn small_page(numbers: &mut Numbers) -> PageSetup {
    let mut page = PageSetup::a4();
    page.width = 220.0 + numbers.below(3) as f32 * 30.0;
    page.height = 260.0 + numbers.below(3) as f32 * 40.0;
    page.margins.left = 20.0;
    page.margins.right = 20.0;
    page.margins.top = 20.0;
    page.margins.bottom = 20.0;
    page
}

fn picture(numbers: &mut Numbers, builder: &mut kernova_document::DocumentBuilder) -> Paragraph {
    let id = builder.add_image(ImageData::new(ImageFormat::Png, vec![1; 64]));
    let props = RunProps {
        image: Some(Box::new(InlineImage {
            placement: None,
            image: id,
            width: 40.0 + numbers.below(200) as f32,
            height: 20.0 + numbers.below(280) as f32,
        })),
        ..RunProps::default()
    };
    Paragraph::new().with_run(Run::styled(IMAGE_CHAR.to_string(), props))
}

/// A document with some of everything the layout knows, and its lists.
fn mixed_document(numbers: &mut Numbers) -> (Document, Vec<ListId>) {
    let mut builder = Document::builder();
    builder.last_section.page = small_page(numbers);
    let lists = vec![
        builder.add_list(ListDef::ordered(3)),
        builder.add_list(ListDef::bullet()),
    ];
    for index in 0..36 {
        match index % 12 {
            0 => {
                let title = prose(numbers, 6);
                let style = StyleId::heading(1 + (index % 2) as u8);
                builder.push(Paragraph::with_text(title).with_style(style));
            }
            4..=6 => {
                let level = numbers.below(3) as u8;
                let list = lists[numbers.below(2)];
                let item = Paragraph::with_text(prose(numbers, 14));
                builder.push(item.with_list(ListRef { list, level }));
            }
            8 => push_table(&mut builder, numbers, 5, 3),
            10 => {
                let paragraph = picture(numbers, &mut builder);
                builder.push(paragraph);
            }
            _ => {
                let length = numbers.below(90);
                builder.push(Paragraph::with_text(prose(numbers, length)));
            }
        }
    }
    builder.push(Paragraph::new());
    (builder.build(), lists)
}

/// A position in the document, any character of any paragraph.
fn somewhere(doc: &Document, numbers: &mut Numbers) -> Position {
    let block = &doc.blocks()[numbers.below(doc.blocks().len())];
    let text = block
        .as_paragraph()
        .map(Paragraph::text)
        .unwrap_or_default();
    let mut offset = numbers.below(text.len() + 1);
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    Position::new(block.id, offset)
}

/// A position at or not far after `start`.
fn near(doc: &Document, start: Position, numbers: &mut Numbers) -> Position {
    let index = doc.index_of(start.block).unwrap();
    let last = (index + numbers.below(4)).min(doc.blocks().len() - 1);
    let block = &doc.blocks()[last];
    let text = block
        .as_paragraph()
        .map(Paragraph::text)
        .unwrap_or_default();
    let mut offset = numbers.below(text.len() + 1);
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    Position::new(block.id, offset)
}

fn some_table(doc: &Document, numbers: &mut Numbers) -> Option<TableId> {
    let cells: Vec<TableId> = doc
        .paragraphs()
        .filter_map(|(_, paragraph)| Some(paragraph.cell?.table))
        .collect();
    (!cells.is_empty()).then(|| cells[numbers.below(cells.len())])
}

fn some_section(doc: &Document, numbers: &mut Numbers) -> SectionId {
    let spans = doc.section_spans();
    spans[numbers.below(spans.len())].id
}

const FIELDS: [FieldKind; 4] = [
    FieldKind::PageNumber,
    FieldKind::PageCount,
    FieldKind::SectionPageCount,
    FieldKind::SectionNumber,
];

fn some_field(numbers: &mut Numbers) -> FieldKind {
    FIELDS[numbers.below(4)]
}

/// The text of a header or footer: a few lines, with a field in it.
fn page_text(numbers: &mut Numbers) -> Vec<Paragraph> {
    let paragraphs = (0..1 + numbers.below(3)).map(|_| {
        let length = numbers.below(40);
        let field = Run::field(some_field(numbers), RunProps::default());
        Paragraph::with_text(prose(numbers, length)).with_run(field)
    });
    paragraphs.collect()
}

/// A change to the sections, or to a header or footer.
fn change_sections(tx: &mut Tx<'_>, numbers: &mut Numbers) -> Result<(), EditError> {
    let section = some_section(tx.doc(), numbers);
    let starts = [
        SectionStart::NextPage,
        SectionStart::Continuous,
        SectionStart::EvenPage,
        SectionStart::OddPage,
    ];
    match numbers.below(8) {
        0 | 1 => {
            let at = somewhere(tx.doc(), numbers);
            tx.insert_section_break(at, starts[numbers.below(4)])?;
        }
        2 => tx.remove_section_break(section)?,
        3 => {
            let page = small_page(numbers);
            tx.update_section(section, |section| section.page = page)?;
        }
        4 => tx.update_section(section, |section| {
            section.start = starts[numbers.below(4)];
            section.first_page_number = numbers.one_in(2).then(|| numbers.below(12) as u32);
            section.page_number_format = NumberFormat::ALL[numbers.below(6)];
            section.different_first_page = numbers.one_in(2);
        })?,
        5 => tx.update_settings(|settings| {
            settings.different_even_pages = !settings.different_even_pages;
        })?,
        6 => {
            let edge = [PageEdge::Header, PageEdge::Footer][numbers.below(2)];
            let kind = [PageKind::Usual, PageKind::First, PageKind::Even][numbers.below(3)];
            if numbers.one_in(3) {
                tx.update_section(section, |section| {
                    *section.stories_mut(edge).get_mut(kind) = None;
                })?;
            } else {
                tx.add_page_story(section, edge, kind, page_text(numbers))?;
            }
        }
        _ => {
            let stories: Vec<StoryId> = tx.doc().stories().map(|(id, _)| id).collect();
            if stories.is_empty() {
                return Ok(());
            }
            let story = stories[numbers.below(stories.len())];
            let blocks = tx.doc().story(story).unwrap();
            let at = Position::new(blocks[numbers.below(blocks.len())].id, 0);
            if numbers.one_in(2) {
                tx.split_block(at)?;
            } else {
                tx.insert_text(at, &prose(numbers, 9))?;
            }
        }
    }
    Ok(())
}

/// One change of any kind a person or a program makes. `fields` are those it
/// can put in the text.
fn change(
    tx: &mut Tx<'_>,
    lists: &[ListId],
    fields: &[FieldKind],
    numbers: &mut Numbers,
) -> Result<(), EditError> {
    let at = somewhere(tx.doc(), numbers);
    let block: BlockId = at.block;
    match numbers.below(29) {
        24..=27 => change_sections(tx, numbers)?,
        28 => {
            tx.insert_field(at, fields[numbers.below(fields.len())].into())?;
        }
        0..=4 => {
            let length = 1 + numbers.below(12);
            tx.insert_text(at, &prose(numbers, length))?;
        }
        5 => {
            let breaks = [LINE_BREAK, PAGE_BREAK, '\t'];
            tx.insert_text(at, &breaks[numbers.below(3)].to_string())?;
        }
        6..=8 => {
            let to = near(tx.doc(), at, numbers);
            tx.delete(Range::new(at, to))?;
        }
        9 | 10 => {
            tx.split_block(at)?;
        }
        11 => tx.remove_block(block)?,
        12 => {
            let paragraphs = (0..1 + numbers.below(5))
                .map(|_| {
                    let length = numbers.below(60);
                    Paragraph::with_text(prose(numbers, length))
                })
                .collect();
            tx.insert_fragment(at, paragraphs)?;
        }
        13 => {
            let list = lists[numbers.below(lists.len())];
            let level = numbers.below(3) as u8;
            let item = (!numbers.one_in(3)).then_some(ListRef { list, level });
            tx.set_list(block, item)?;
        }
        14 => {
            let styles = [StyleId::heading(1), StyleId::heading(2), StyleId::NORMAL];
            tx.set_paragraph_style(block, styles[numbers.below(3)].clone())?;
        }
        15 => {
            let alignment = [Alignment::Justify, Alignment::Center, Alignment::Left];
            let props = ParagraphProps {
                alignment: Some(alignment[numbers.below(3)]),
                space_before: numbers.one_in(3).then_some(30.0),
                line_spacing: numbers.one_in(3).then_some(LineSpacing::Exact(30.0)),
                keep_with_next: numbers.one_in(3).then_some(true),
                keep_lines: numbers.one_in(5).then_some(true),
                widow_control: numbers.one_in(2).then_some(true),
                page_break_before: numbers.one_in(4).then_some(true),
                ..ParagraphProps::default()
            };
            tx.update_paragraph(block, |paragraph| paragraph.props = props)?;
        }
        16 => {
            let to = near(tx.doc(), at, numbers);
            let size = 6.0 + numbers.below(30) as f32;
            tx.format_text(Range::new(at, to), |props| props.font_size = Some(size))?;
        }
        17 => {
            let rows = 1 + numbers.below(6);
            let columns = 1 + numbers.below(3);
            let mut table = TableDef::new(rows, columns, 150.0 + numbers.below(80) as f32);
            table.rows[0].header = numbers.one_in(2);
            tx.insert_table(at, table)?;
        }
        18..=20 => {
            let Some(id) = some_table(tx.doc(), numbers) else {
                return Ok(());
            };
            let table = tx.doc().table(id).unwrap();
            let (rows, columns) = (table.rows.len(), table.columns.len());
            let (row, column) = (numbers.below(rows), numbers.below(columns));
            let (row_id, column_id) = (table.rows[row].id, table.columns[column].id);
            match numbers.below(9) {
                0 => tx.insert_rows(id, row, 1 + numbers.below(3)).map(drop)?,
                1 if columns < 5 => tx.insert_columns(id, column, 1).map(drop)?,
                2 if rows > 1 => tx.remove_rows(id, &[row_id])?,
                3 if columns > 1 => tx.remove_columns(id, &[column_id])?,
                4 => {
                    let to = (row + 1 + numbers.below(3)).min(rows);
                    tx.merge_cells(id, row..to, column..columns).map(drop)?
                }
                5 => tx.split_cell(id, row, column)?,
                6 => tx.update_table(id, |grid| {
                    grid.columns[column].width = 20.0 + numbers.below(90) as f32;
                })?,
                7 => tx.update_table(id, |grid| {
                    let header = grid.rows[0].header;
                    grid.rows[0].header = !header;
                })?,
                _ => tx.remove_table(id).map(drop)?,
            }
        }
        21 => {
            let mut style = tx.doc().styles().get(&StyleId::heading(1)).unwrap().clone();
            style.run.font_size = Some(12.0 + numbers.below(12) as f32);
            style.paragraph.keep_with_next = Some(numbers.one_in(2));
            style.paragraph.widow_control = Some(numbers.one_in(2));
            tx.set_style(style)?;
        }
        22 => {
            let list = lists[numbers.below(lists.len())];
            let definitions = [
                ListDef::ordered(1 + numbers.below(9) as u32),
                ListDef::bullet(),
            ];
            tx.update_list(list, definitions[numbers.below(2)].clone())?;
        }
        _ => {
            if numbers.one_in(3) {
                tx.set_page(small_page(numbers))?;
            }
        }
    }
    Ok(())
}

type Glyph = (u32, usize, Point<Pixels>);

fn glyphs(piece: &TextPiece) -> Vec<Glyph> {
    let runs = piece.glyphs.runs.iter();
    runs.flat_map(|run| run.glyphs.iter())
        .map(|glyph| (glyph.id.0, glyph.index, glyph.position))
        .collect()
}

fn assert_same_pieces(a: &TextPiece, b: &TextPiece) {
    assert_eq!(
        (a.x, &a.range, a.baseline_shift, &a.shown),
        (b.x, &b.range, b.baseline_shift, &b.shown)
    );
    assert_eq!(a.width_scale, b.width_scale);
    assert_eq!(a.runs, b.runs);
    assert_eq!(glyphs(a), glyphs(b));
}

fn assert_same_lines(updated: &[PlacedLine], fresh: &[PlacedLine], new: &HashSet<BlockId>) {
    let places = |lines: &[PlacedLine]| -> Vec<_> {
        lines
            .iter()
            .map(|line| (line.line, line.at, line.cell))
            .collect()
    };
    assert_eq!(places(updated), places(fresh));
    for (a, b) in updated.iter().zip(fresh) {
        assert!(a.block == b.block || new.contains(&b.block));
        if a.line == 0 {
            assert_eq!(a.paragraph.text, b.paragraph.text);
            assert_eq!(a.paragraph.lines.len(), b.paragraph.lines.len());
            match (&a.paragraph.marker, &b.paragraph.marker) {
                (Some(a), Some(b)) => {
                    assert_eq!(a.text, b.text);
                    assert_same_pieces(&a.piece, &b.piece);
                }
                (a, b) => assert_eq!(a.is_some(), b.is_some()),
            }
        }
        let (a, b) = (a.layout(), b.layout());
        assert_eq!(
            (&a.range, a.left, a.ends_with),
            (&b.range, b.left, b.ends_with)
        );
        assert_eq!((a.height, a.baseline), (b.height, b.baseline));
        assert_eq!((a.ascent, a.descent), (b.ascent, b.descent));
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.images, b.images);
        assert_eq!(a.pieces.len(), b.pieces.len());
        for (a, b) in a.pieces.iter().zip(&b.pieces) {
            assert_same_pieces(a, b);
        }
    }
}

/// Checks that two layouts of `doc` show the same and find the same places.
fn assert_same(
    doc: &Document,
    updated: &DocumentLayout,
    fresh: &DocumentLayout,
    system: &(WindowTextSystem, FontBook),
) {
    assert_same_pages([(doc, updated), (doc, fresh)], system);
    for (index, (id, paragraph)) in doc.paragraphs().enumerate() {
        assert_eq!(updated.block_index(id), Some(index));
        for offset in [0, paragraph.len()] {
            let at = Position::new(id, offset);
            let place = updated.placed_line(at, false);
            assert_eq!(place, fresh.placed_line(at, false));
            assert_eq!(updated.line(place.unwrap()).block, id);
        }
    }
}

/// Checks that two layouts, each of a document, show the same.
fn assert_same_pages(
    [(doc, updated), (other, fresh)]: [(&Document, &DocumentLayout); 2],
    (text_system, fonts): &(WindowTextSystem, FontBook),
) {
    // A cell that is there only because those above it that it was merged
    // with are not has another id in a document without those.
    let ids = other.paragraphs().map(|(id, _)| id);
    let new: HashSet<BlockId> = ids.filter(|id| doc.paragraph(*id).is_none()).collect();
    assert_eq!(updated.page_count(), fresh.page_count());
    assert_eq!(
        (updated.width(), updated.height()),
        (fresh.width(), fresh.height())
    );
    for (page, (a, b)) in updated.pages.iter().zip(&fresh.pages).enumerate() {
        assert_eq!(a.geometry, b.geometry);
        assert_eq!(a.regions, b.regions);
        assert_eq!(updated.page_top(page), fresh.page_top(page));
        let sheet = |layout: &DocumentLayout| {
            (
                layout.section_of_page(page),
                layout.page_kind(page),
                layout.page_number(page),
                layout.body(page),
                layout.blank_before(page),
            )
        };
        assert_eq!(sheet(updated), sheet(fresh), "page {page}");
        let stories = updated.page_stories(page, doc, fonts, text_system);
        let fresh_stories = fresh.page_stories(page, other, fonts, text_system);
        assert_eq!(stories.len(), fresh_stories.len());
        for (a, b) in stories.iter().zip(&fresh_stories) {
            assert_eq!((a.story, a.edge, a.at), (b.story, b.edge, b.at));
            assert_eq!(a.layout.page_count(), 1);
            assert_same_lines(&a.layout.pages[0].lines, &b.layout.pages[0].lines, &new);
        }
        assert_eq!(a.cells, b.cells, "cells of page {page}");
        assert_same_lines(&a.lines, &b.lines, &new);
        assert_eq!(a.repeated.len(), b.repeated.len(), "page {page}");
        for (a, b) in a.repeated.iter().zip(&b.repeated) {
            assert_eq!(a.cells, b.cells, "repeated cells of page {page}");
            assert_same_lines(&a.lines, &b.lines, &new);
        }
    }
}

fn edits_agree(seed: u64, steps: usize) {
    let system = text_system();
    let (text_system, fonts) = &system;
    let mut numbers = Numbers::new(seed);
    let (mut doc, lists) = mixed_document(&mut numbers);
    let mut layout = DocumentLayout::new(&doc, fonts, text_system);
    let mut done: Vec<Transaction> = Vec::new();
    let mut kept = 0;
    for step in 0..steps {
        // Several changes can come before the next frame.
        let mut changes = Changes::default();
        for _ in 0..1 + numbers.below(3) {
            if numbers.one_in(5)
                && let Some(last) = done.pop()
            {
                let undone = last.inverted();
                doc.apply(&undone).expect("the last edit can be undone");
                changes.append(undone.changes(&doc));
                continue;
            }
            // Some changes do not fit where they fall, and change nothing.
            let edit = doc.edit(Origin::User, |tx| change(tx, &lists, &FIELDS, &mut numbers));
            if let Ok((_, transaction)) = edit {
                changes.append(transaction.changes(&doc));
                done.push(transaction);
            }
        }
        let relaid = layout.update(&doc, fonts, text_system, &changes);
        kept += layout.page_count() - relaid.pages.min(layout.page_count());
        let fresh = DocumentLayout::new(&doc, fonts, text_system);
        let compared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_same(&doc, &layout, &fresh, &system);
        }));
        assert!(compared.is_ok(), "seed {seed}, step {step}: {changes:?}");
        // Keep it from growing or shrinking away.
        if doc.blocks().len() > 260 || doc.blocks().len() < 12 {
            doc = mixed_document(&mut numbers).0;
            layout = DocumentLayout::new(&doc, fonts, text_system);
            done.clear();
        }
    }
    assert!(
        kept > steps,
        "most pages are kept, not filled again: {kept}"
    );
}

#[test]
fn random_edits_agree_with_a_whole_layout_1() {
    edits_agree(1, 1000);
}

#[test]
fn random_edits_agree_with_a_whole_layout_2() {
    edits_agree(2, 1000);
}

#[test]
fn random_edits_agree_with_a_whole_layout_3() {
    edits_agree(3, 1000);
}

#[test]
fn random_edits_agree_with_a_whole_layout_4() {
    edits_agree(4, 1000);
}

/// Checks that what a layout shows is where it says it is in the document.
fn assert_places(doc: &Document, layout: &DocumentLayout, view: View) {
    for (id, paragraph) in doc.paragraphs() {
        let in_shown_row = doc.shows(id, view);
        let mut start = 0;
        for run in &paragraph.runs {
            let is_shown = in_shown_row
                && match view {
                    View::Final => run.props.deleted().is_none(),
                    View::Original => run.props.inserted().is_none(),
                };
            for (at, c) in run.text.char_indices() {
                let pos = Position::new(id, start + at);
                let after = Position::new(id, start + at + c.len_utf8());
                let place = layout.shown_at(pos);
                let shown = layout.shown_paragraph(place.block).unwrap().text();
                let end = layout.shown_at(after);
                assert_eq!(place.block, end.block);
                let part = &shown[place.offset..end.offset];
                match is_shown {
                    true => {
                        assert_eq!(part, c.to_string());
                        assert_eq!(layout.position_of(end.block, end.offset), after);
                    }
                    false => assert_eq!(part, ""),
                }
            }
            start += run.text.len();
        }
        let line = layout.placed_line(Position::new(id, paragraph.len()), false);
        assert!(line.is_some());
    }
    for line in layout.pages.iter().flat_map(|page| &page.lines) {
        for offset in [line.layout().range.start, line.layout().range.end] {
            let pos = layout.position_of(line.block, offset);
            assert!(
                doc.paragraph(pos.block)
                    .unwrap()
                    .is_char_boundary(pos.offset)
            );
            assert_eq!(layout.shown_at(pos), Position::new(line.block, offset));
        }
    }
}

/// What a paragraph looks like, and says.
fn formatting(paragraph: &Paragraph) -> Paragraph {
    let mut paragraph = paragraph.clone();
    paragraph.comments = Default::default();
    paragraph
}

/// Changes by several people, tracked, show as if all were accepted or all
/// rejected, and what an edit lays out again is enough for that.
fn views_agree(seed: u64, steps: usize) {
    let system = text_system();
    let (text_system, fonts) = &system;
    let mut numbers = Numbers::new(seed);
    let (mut doc, lists) = mixed_document(&mut numbers);
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    // Whether text fits on a page can hang on the number there, so that it is
    // as right on that one as on the next. The two ways to get there compared
    // here need not find the same one.
    let fields = [FieldKind::SectionNumber];
    let look = |doc: &Document, markup| Look::of(doc, markup);
    let views = [Markup::Simple, Markup::Original];
    let mut layouts =
        views.map(|markup| DocumentLayout::with_look(&doc, look(&doc, markup), fonts, text_system));
    let mut turned = DocumentLayout::new(&doc, fonts, text_system);
    let (mut joined, mut stood_in, mut moved, mut left_out) = (0, 0, 0, 0);
    for step in 0..steps {
        let mut changes = Changes::default();
        for _ in 0..1 + numbers.below(3) {
            let by = Stamp::new(["甲", "乙", "丙"][numbers.below(3)], Moment::new(0, 0));
            let pick = numbers.below(16);
            let edit = match pick {
                0 | 1 => doc.edit(Origin::User, |tx| {
                    let at = somewhere(tx.doc(), &mut numbers);
                    let to = near(tx.doc(), at, &mut numbers);
                    let range = Range::new(at, to);
                    if pick == 0 {
                        tx.accept_in(range)
                    } else {
                        tx.reject_in(range)
                    }
                }),
                2 | 3 => doc.edit_by(Origin::User, by, |tx| {
                    let blocks = tx.doc().blocks();
                    let first = numbers.below(blocks.len());
                    let last = (first + numbers.below(3)).min(blocks.len() - 1);
                    let after = numbers.below(blocks.len());
                    let (first, last) = (blocks[first].id, blocks[last].id);
                    let after = (after > 0).then(|| blocks[after].id);
                    tx.move_blocks(first, last, after)
                }),
                // The top of cells that are one goes, and the rest stays.
                4 => doc.edit_by(Origin::User, by, |tx| {
                    let Some(id) = some_table(tx.doc(), &mut numbers) else {
                        return Ok(());
                    };
                    let table = tx.doc().table(id).unwrap();
                    let (rows, columns) = (table.rows.len(), table.columns.len());
                    if rows < 3 {
                        return Ok(());
                    }
                    let (row, column) = (numbers.below(rows - 1), numbers.below(columns));
                    tx.merge_cells(id, row..row + 2, column..column + 1)?;
                    let top = tx.doc().table(id).unwrap().rows[row].id;
                    tx.remove_rows(id, &[top])
                }),
                _ => doc.edit_by(Origin::User, by, |tx| {
                    change(tx, &lists, &fields, &mut numbers)
                }),
            };
            if let Ok((_, transaction)) = edit {
                changes.append(transaction.changes(&doc));
            }
        }
        let ids: Vec<BlockId> = doc.blocks().iter().map(|block| block.id).collect();
        joined += (ids.iter())
            .filter(|id| doc.runs_on(**id, View::Final))
            .count();
        left_out += (ids.iter())
            .filter(|id| !doc.shows(**id, View::Final))
            .count();
        moved += (doc.tracked_changes().iter())
            .filter(|change| change.moved.is_some())
            .count();
        let compared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for (layout, markup) in layouts.iter_mut().zip(views) {
                let view = if markup == Markup::Original {
                    View::Original
                } else {
                    View::Final
                };
                layout.meet(&look(&doc, markup).authors);
                layout.update(&doc, fonts, text_system, &changes);
                let shown = doc.shown(view);
                for (id, paragraph) in shown.paragraphs() {
                    let made = layout.shown_paragraph(id).map(formatting);
                    // A cell can be there only because those above it that
                    // it was merged with are not.
                    let is_new = doc.paragraph(id).is_none();
                    assert!(!is_new || paragraph.is_empty() && paragraph.cell.is_some());
                    assert!(is_new || made == Some(formatting(paragraph)));
                    stood_in += usize::from(is_new);
                }
                let whole = DocumentLayout::new(&shown, fonts, text_system);
                assert_same_pages([(&doc, layout), (&shown, &whole)], &system);
                assert_places(&doc, layout, view);
                let fresh = DocumentLayout::with_look(&doc, look(&doc, markup), fonts, text_system);
                assert_same_pages([(&doc, layout), (&doc, &fresh)], &system);
            }
            // Another way to show it is as good as if it always was that one.
            turned.update(&doc, fonts, text_system, &changes);
            let markup = Markup::ALL[numbers.below(4)];
            turned.set_look(&doc, look(&doc, markup), fonts, text_system);
            let fresh = DocumentLayout::with_look(&doc, look(&doc, markup), fonts, text_system);
            assert_same_pages([(&doc, &turned), (&doc, &fresh)], &system);
        }));
        assert!(compared.is_ok(), "seed {seed}, step {step}: {changes:?}");
        if doc.blocks().len() > 160 || doc.blocks().len() < 12 {
            doc = mixed_document(&mut numbers).0;
            doc.edit(Origin::User, |tx| {
                tx.update_settings(|settings| settings.track_changes = true)
            })
            .unwrap();
            layouts = views.map(|markup| {
                DocumentLayout::with_look(&doc, look(&doc, markup), fonts, text_system)
            });
            turned = DocumentLayout::new(&doc, fonts, text_system);
        }
    }
    assert!(joined > steps, "paragraphs go on in each other: {joined}");
    assert!(moved > steps, "text is moved: {moved}");
    assert!(left_out > steps, "rows are left out: {left_out}");
    assert!(stood_in > 0, "merged cells lose their tops");
}

#[test]
fn tracked_changes_show_as_if_accepted_or_rejected_1() {
    views_agree(11, 250);
}

#[test]
fn tracked_changes_show_as_if_accepted_or_rejected_2() {
    views_agree(12, 250);
}

#[test]
fn tracked_changes_show_as_if_accepted_or_rejected_3() {
    views_agree(13, 250);
}

#[test]
fn tracked_changes_show_as_if_accepted_or_rejected_4() {
    views_agree(14, 250);
}

fn update(
    doc: &mut Document,
    layout: &mut DocumentLayout,
    (text_system, fonts): &(WindowTextSystem, FontBook),
    edit: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
) -> kernova_editor::layout::Relaid {
    let (_, transaction) = doc.edit(Origin::User, edit).unwrap();
    layout.update(doc, fonts, text_system, &transaction.changes(doc))
}

#[test]
fn typing_in_a_long_document_fills_only_the_pages_around() {
    let system = text_system();
    let mut doc = long_document(Long {
        characters: 30_000,
        pictures: 20,
        tables: 6,
        ..Long::REPORT
    });
    let mut layout = DocumentLayout::new(&doc, &system.1, &system.0);
    let pages = layout.page_count();
    assert!(pages > 50, "{pages} pages");
    let half = doc.blocks().len() / 2;
    let (id, _) = doc
        .paragraphs()
        .skip(half)
        .find(|(_, p)| p.cell.is_none() && p.list.is_none() && p.len() > 120)
        .unwrap();
    let lines = |layout: &DocumentLayout| {
        let lines = layout.pages.iter().flat_map(|page| &page.lines);
        lines.filter(|line| line.block == id).count()
    };
    let mut without_more_lines = 0;
    for _ in 0..40 {
        let before = lines(&layout);
        let relaid = update(&mut doc, &mut layout, &system, |tx| {
            tx.insert_text(Position::new(id, 0), "字").map(drop)
        });
        assert_eq!(relaid.paragraphs, 1);
        // A line more can move all the text after it, but one more
        // character in a line moves nothing.
        if lines(&layout) == before {
            without_more_lines += 1;
            assert!(relaid.pages <= 3, "{relaid:?} of {pages}");
        }
    }
    assert!(without_more_lines > 30);
    let fresh = DocumentLayout::new(&doc, &system.1, &system.0);
    assert_same(&doc, &layout, &fresh, &system);

    // The header's text is in no page's lines, and nothing changes nothing.
    let relaid = layout.update(&doc, &system.1, &system.0, &Changes::default());
    assert_eq!((relaid.paragraphs, relaid.pages), (0, 0));
}

#[test]
fn a_heading_follows_the_text_it_keeps_to() {
    let system = text_system();
    let mut moved = 0;
    for filling in 1..30 {
        let mut builder = Document::builder();
        builder.last_section.page = small_page(&mut Numbers::new(1));
        for _ in 0..filling {
            builder.push(Paragraph::with_text("字"));
        }
        builder.push(Paragraph::with_text("标题").with_style(StyleId::heading(1)));
        let large = RunProps {
            font_size: Some(60.0),
            ..RunProps::default()
        };
        builder.push(Paragraph::new().with_run(Run::styled("大字", large)));
        let mut doc = builder.build();
        let mut layout = DocumentLayout::new(&doc, &system.1, &system.0);
        let heading = Position::new(doc.blocks()[filling].id, 0);
        let text = doc.blocks()[filling + 1].id;
        let before = layout.page_of(heading);
        update(&mut doc, &mut layout, &system, |tx| {
            tx.update_paragraph(text, |paragraph| {
                paragraph.runs[0].props.font_size = Some(6.0);
            })
        });
        moved += usize::from(layout.page_of(heading) != before);
        assert_same(
            &doc,
            &layout,
            &DocumentLayout::new(&doc, &system.1, &system.0),
            &system,
        );
    }
    assert!(
        moved > 0,
        "the text got small enough for the heading's page"
    );
}

#[test]
fn lines_are_ordered_as_they_are_read() {
    let on = |page, line| LineRef { page, line };
    assert!(on(0, 9) < on(1, 0) && on(1, 0) < on(1, 1));
}

#[test]
fn the_rows_of_a_table_kept_with_the_next_stay_with_it() {
    let system = text_system();
    for filling in 1..40 {
        let mut builder = Document::builder();
        builder.last_section.page = small_page(&mut Numbers::new(1));
        for _ in 0..filling {
            builder.push(Paragraph::with_text("字"));
        }
        let mut kept = Paragraph::with_text("同页");
        kept.props.keep_with_next = Some(true);
        // A caption over a table, whose rows are kept with the paragraph
        // after it.
        builder.push(kept.clone());
        let grid = TableDef::new(3, 2, 100.0);
        let cells: Vec<_> = (grid.rows.iter())
            .flat_map(|row| grid.columns.iter().map(|column| (row.id, column.id)))
            .collect();
        let table = builder.add_table(grid);
        for (row, column) in cells {
            let cell = CellRef { table, row, column };
            builder.push(kept.clone().with_cell(cell));
        }
        builder.push(Paragraph::with_text("表后"));
        let doc = builder.build();
        let layout = DocumentLayout::new(&doc, &system.1, &system.0);
        let page = |block: usize| layout.page_of(Position::new(doc.blocks()[block].id, 0));
        let together = filling..doc.blocks().len();
        assert!(together.len() == 8 && together.clone().all(|block| page(block) == page(filling)));
    }
}

#[test]
fn equal_columns_flow_around_margin_text_and_respect_explicit_breaks() {
    use kernova_document::{MarginTable, TextColumns};
    use kernova_editor::layout::pt;
    let mut builder = Document::builder();
    builder.last_section.columns = Some(TextColumns {
        count: 2,
        gap: 21.25,
    });
    let page = builder.last_section.page;
    let mut grid = TableDef::new(1, 1, 24.);
    grid.borders = false;
    grid.margin = Some(MarginTable { x: -44., y: 0. });
    let id = builder.add_table(grid.clone());
    builder.push(Paragraph::with_text("封面"));
    builder.push(Paragraph::with_text("装订线").with_cell(grid.cell_at(id, 0, 0).unwrap()));
    builder.push(Paragraph::with_text("第一栏\u{e}第二栏\u{c}次页"));
    let doc = builder.build();
    let (system, fonts) = common::text_system();
    let layout = DocumentLayout::new(&doc, &fonts, &system);
    assert_eq!(layout.page_count(), 2);
    let first = &layout.pages[0];
    assert_eq!(first.regions.len(), 2);
    let gap = first.regions[1].bounds.left() - first.regions[0].bounds.right();
    assert!((gap - pt(21.25)).abs() < gpui_kit::px(0.01));
    assert!(first.cells[0].bounds.right() <= pt(page.margins.left));
    assert_eq!(first.cells[0].lines.len(), 3);
    let right = first.lines.last().unwrap();
    assert_eq!(right.at.x, first.regions[1].bounds.left());
    assert_eq!(layout.hit(0, right.at).unwrap().0.block, doc.blocks()[2].id);
    assert_eq!(layout.pages[1].lines[0].at.x, pt(page.margins.left));
}

#[test]
fn floating_pictures_reflow_both_sides_and_restore_the_line_when_removed() {
    use kernova_document::{PicturePlacement, PictureWrap};
    use kernova_editor::layout::pt;
    let system = text_system();
    let mut builder = Document::builder();
    let page = PageSetup::a4();
    builder.last_section.page = page;
    let x = page.margins.left + (page.content_width() - 94.) / 2.;
    let y = page.margins.top;
    let id = builder.add_image(ImageData::new(ImageFormat::Png, vec![1; 64]));
    let props = RunProps {
        image: Some(Box::new(InlineImage {
            placement: Some(PicturePlacement::on_page(x, y, PictureWrap::Square)),
            image: id,
            width: 94.,
            height: 80.,
        })),
        ..Default::default()
    };
    builder.push(
        Paragraph::new()
            .with_run(Run::styled(IMAGE_CHAR.to_string(), props))
            .with_run(Run::styled(
                "文字绕着图片排列".repeat(80),
                RunProps::default(),
            )),
    );
    let mut doc = builder.build();
    let mut layout = DocumentLayout::new(&doc, &system.1, &system.0);
    let first = &layout.pages[0];
    assert_eq!(first.floating.len(), 1);
    let rect = first.floating[0].bounds;
    assert_eq!((rect.left(), rect.top()), (pt(x), pt(y)));
    let mut adjacent = 0;
    for placed in &first.lines {
        let row = placed.layout();
        assert!(row.images.is_empty());
        if placed.at.y >= rect.bottom() {
            break;
        }
        adjacent += 1;
        assert!(row.pieces.len() >= 2);
        for piece in &row.pieces {
            let left = placed.at.x + row.left + piece.x;
            assert!(left >= rect.right() || left + piece.glyphs.width <= rect.left());
        }
    }
    assert!(adjacent > 1);
    let at = doc.start();
    let picture = Range::new(at, Position::new(at.block, IMAGE_CHAR.len_utf8()));
    for wrap in [
        Some(PictureWrap::TopBottom),
        Some(PictureWrap::Front),
        Some(PictureWrap::Behind),
        None,
    ] {
        update(&mut doc, &mut layout, &system, |tx| {
            tx.format_text(picture, |props| {
                props.image.as_mut().unwrap().placement =
                    wrap.map(|mode| PicturePlacement::on_page(x, y, mode));
            })
        });
        let first = &layout.pages[0];
        let line = &first.lines[0];
        assert_eq!(first.floating.first().map(|pic| pic.wrap), wrap);
        assert_eq!(line.layout().images.len(), usize::from(wrap.is_none()));
        if wrap == Some(PictureWrap::TopBottom) {
            assert!(line.at.y >= rect.bottom());
        } else {
            assert!(line.at.y < rect.bottom());
        }
        assert_same(
            &doc,
            &layout,
            &DocumentLayout::new(&doc, &system.1, &system.0),
            &system,
        );
    }
}

#[test]
fn hand_drawn_picture_bounds_and_single_sided_wrap_control_each_line() {
    use kernova_document::{PicturePlacement, PictureWrap, WrapPolygon, WrapSide};
    use kernova_editor::layout::pt;
    let mut builder = Document::builder();
    let page = builder.last_section.page;
    let image = builder.add_image(ImageData::new(ImageFormat::Jpeg, vec![1; 64]));
    let x = page.margins.left + 80.;
    let mut pos = PicturePlacement::on_page(x, page.margins.top, PictureWrap::Tight);
    pos.distances = [0.; 4];
    // Only the inner half of a solid picture was outlined in Word.
    let outline =
        WrapPolygon::try_from(vec![(5400, 0), (16200, 0), (16200, 21600), (5400, 21600)]).unwrap();
    let props = RunProps {
        image: Some(Box::new(InlineImage {
            image,
            placement: Some(pos),
            width: 160.,
            height: 100.,
        })),
        wrap_polygon: Some(outline.into()),
        ..Default::default()
    };
    builder.push(
        Paragraph::new()
            .with_run(Run::styled(IMAGE_CHAR.to_string(), props))
            .with_run(Run::new("环绕文字".repeat(90))),
    );
    let mut doc = builder.build();
    let system = text_system();
    let mut layout = DocumentLayout::new(&doc, &system.1, &system.0);
    let first = doc.start();
    let range = Range::new(first, Position::new(first.block, IMAGE_CHAR.len_utf8()));
    for side in [
        WrapSide::Both,
        WrapSide::Right,
        WrapSide::Left,
        WrapSide::Largest,
    ] {
        if side != WrapSide::Both {
            update(&mut doc, &mut layout, &system, |tx| {
                tx.format_text(range, |p| {
                    p.image.as_mut().unwrap().placement.as_mut().unwrap().side = side
                })
            });
        }
        let placed = &layout.pages[0].lines[0];
        let line = placed.layout();
        assert_eq!(
            line.pieces.len(),
            if side == WrapSide::Both { 2 } else { 1 },
            "{side:?}"
        );
        let last = line.pieces.last().unwrap();
        let left = placed.at.x + line.left + last.x;
        if side == WrapSide::Left {
            assert!(left + last.glyphs.width <= pt(x + 40.));
        } else {
            assert!((left - pt(x + 120.)).abs() < pt(0.01), "{side:?} {left:?}");
        }
    }
}

#[test]
fn repeated_header_and_footer_pictures_use_the_real_sheet() {
    use kernova_document::{PicturePlacement, PictureWrap, StoryKind};
    use kernova_editor::layout::pt;
    let mut builder = Document::builder();
    let image = builder.add_image(ImageData::new(ImageFormat::Png, vec![1; 64]));
    let picture = |y| {
        Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(InlineImage {
                    image,
                    placement: Some(PicturePlacement::on_page(38., y, PictureWrap::Behind)),
                    width: 118.,
                    height: 85.,
                })),
                ..Default::default()
            },
        ))
    };
    builder.last_section.headers.usual =
        Some(builder.add_story(StoryKind::Header, vec![picture(130.)]));
    builder.last_section.footers.usual =
        Some(builder.add_story(StoryKind::Footer, vec![picture(610.)]));
    builder.push(Paragraph::with_text("第一页\u{c}第二页"));
    let doc = builder.build();
    let (system, fonts) = text_system();
    let layout = DocumentLayout::new(&doc, &fonts, &system);
    assert_eq!(layout.page_count(), 2);
    for index in 0..2 {
        let stories = layout.page_stories(index, &doc, &fonts, &system);
        assert_eq!(stories.len(), 2);
        for story in stories {
            let p = &story.layout.pages[0];
            assert_eq!(p.floating.len(), 1);
            let bounds = p.floating[0].bounds;
            assert!((story.at.x + bounds.left() - pt(38.)).abs() < pt(0.01));
            let y = if story.edge == PageEdge::Header {
                130.
            } else {
                610.
            };
            assert!((story.at.y + bounds.top() - pt(y)).abs() < pt(0.01));
            assert_eq!(bounds.size.height, pt(85.));
            assert!(p.geometry.height < pt(85.));
        }
    }
}

#[test]
fn a_floating_picture_in_a_cell_grows_only_its_row_and_wraps_only_its_text() {
    use kernova_document::{PicturePlacement, PictureReference, PictureWrap};
    use kernova_editor::layout::pt;
    for wrap in [PictureWrap::Square, PictureWrap::TopBottom] {
        let mut builder = Document::builder();
        let grid = TableDef::new(2, 2, 340.);
        let table = builder.add_table(grid.clone());
        let image = builder.add_image(ImageData::new(ImageFormat::Png, vec![1; 64]));
        let mut pos = PicturePlacement::on_page(0., 0., wrap);
        pos.horizontal.0 = PictureReference::Column;
        pos.vertical.0 = PictureReference::Paragraph;
        let props = RunProps {
            image: Some(Box::new(InlineImage {
                image,
                placement: Some(pos),
                width: 60.,
                height: 86.,
            })),
            ..Default::default()
        };
        builder.push(Paragraph::with_text("左边").with_cell(grid.cell_at(table, 0, 0).unwrap()));
        builder.push(
            Paragraph::new()
                .with_run(Run::styled(IMAGE_CHAR.to_string(), props))
                .with_run(Run::new("图旁文字"))
                .with_cell(grid.cell_at(table, 0, 1).unwrap()),
        );
        for i in 0..2 {
            builder
                .push(Paragraph::with_text("下一行").with_cell(grid.cell_at(table, 1, i).unwrap()));
        }
        let doc = builder.build();
        let (system, fonts) = text_system();
        let layout = DocumentLayout::new(&doc, &fonts, &system);
        assert_eq!(layout.page_count(), 1);
        let page = &layout.pages[0];
        let img = page.floating[0].bounds;
        let line = &page.lines[page.cells[1].lines.start];
        assert!(img.left() >= page.cells[1].bounds.left());
        assert!(page.cells[2].bounds.top() >= img.bottom());
        assert!(page.cells[2].bounds.size.height < pt(86.));
        assert!(page.lines[0].at.y < img.bottom());
        if wrap == PictureWrap::Square {
            assert!(line.at.x + line.layout().left + line.layout().pieces[0].x >= img.right());
        } else {
            assert!(line.at.y >= img.bottom());
        }
    }
}

#[test]
fn transparent_picture_wrap_respects_holes_and_asymmetric_clearances() {
    use kernova_document::{PicturePlacement, PictureWrap};
    use kernova_editor::layout::pt;
    let mut png = std::io::Cursor::new(Vec::new());
    // Two opaque bars, with transparent margins and a wide central gap.
    let mask = image::RgbaImage::from_fn(16, 16, |x, _| {
        image::Rgba([
            4,
            85,
            118,
            if matches!(x,2..=3 | 12..=13) { 255 } else { 0 },
        ])
    });
    mask.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let mut builder = Document::builder();
    let page = builder.last_section.page;
    let image = builder.add_image(ImageData::from_bytes(png.into_inner()).unwrap());
    let x = page.margins.left + (page.content_width() - 240.) / 2.;
    let mut position = PicturePlacement::on_page(x, page.margins.top, PictureWrap::Square);
    position.distances = [6., 0., 12., 0.];
    let props = RunProps {
        image: Some(Box::new(InlineImage {
            image,
            placement: Some(position),
            width: 240.,
            height: 120.,
        })),
        ..Default::default()
    };
    builder.push(
        Paragraph::new()
            .with_run(Run::styled(IMAGE_CHAR.to_string(), props))
            .with_run(Run::new("每一行都要避开有颜色的区域".repeat(60))),
    );
    let mut doc = builder.build();
    let system = text_system();
    let mut layout = DocumentLayout::new(&doc, &system.1, &system.0);
    let starts = |layout: &DocumentLayout| {
        let line = &layout.pages[0].lines[0];
        let row = line.layout();
        row.pieces
            .iter()
            .map(|piece| line.at.x + row.left + piece.x)
            .collect::<Vec<_>>()
    };
    let square = starts(&layout);
    assert_eq!(square.len(), 2);
    assert!((square[1] - pt(x + 252.)).abs() < pt(0.01));
    let at = doc.start();
    let range = Range::new(at, Position::new(at.block, IMAGE_CHAR.len_utf8()));
    for mode in [PictureWrap::Tight, PictureWrap::Through] {
        update(&mut doc, &mut layout, &system, |tx| {
            tx.format_text(range, |props| {
                props
                    .image
                    .as_mut()
                    .unwrap()
                    .placement
                    .as_mut()
                    .unwrap()
                    .wrap = mode;
            })
        });
        let spans = starts(&layout);
        assert_eq!(spans.len(), if mode == PictureWrap::Tight { 2 } else { 3 });
        assert!((*spans.last().unwrap() - pt(x + 222.)).abs() < pt(0.01));
        if mode == PictureWrap::Through {
            assert!((spans[1] - pt(x + 72.)).abs() < pt(0.01));
            let row = layout.pages[0].lines[0].layout();
            assert!(spans[1] + row.pieces[1].glyphs.width <= pt(x + 174.));
        }
        assert_same(
            &doc,
            &layout,
            &DocumentLayout::new(&doc, &system.1, &system.0),
            &system,
        );
    }
}

#[test]
fn a_narrow_space_next_to_a_picture_can_create_many_more_rows() {
    use kernova_document::{PicturePlacement, PictureWrap};
    use kernova_editor::layout::pt;
    let (system, fonts) = text_system();
    let mut builder = Document::builder();
    let page = PageSetup::a4();
    builder.last_section.page = page;
    let image = builder.add_image(ImageData::new(ImageFormat::Png, vec![1; 64]));
    let props = RunProps {
        image: Some(Box::new(InlineImage {
            image,
            placement: Some(PicturePlacement::on_page(
                page.margins.left,
                page.margins.top,
                PictureWrap::Square,
            )),
            width: page.content_width() - 35.,
            height: 350.,
        })),
        ..Default::default()
    };
    builder.push(
        Paragraph::new()
            .with_run(Run::styled(IMAGE_CHAR.to_string(), props))
            .with_run(Run::styled(
                "图文".repeat(24),
                RunProps {
                    font_size: Some(12.),
                    ..Default::default()
                },
            )),
    );
    let layout = DocumentLayout::new(&builder.build(), &fonts, &system);
    let first = &layout.pages[0];
    let pic = first.floating[0].bounds;
    let mut beside = 0;
    for line in &first.lines {
        if line.at.y >= pic.bottom() {
            break;
        }
        beside += 1;
        assert!(line.at.x + line.layout().left >= pic.right() + pt(8.99));
    }
    assert!(beside > 12, "only {beside} rows beside the picture");
}

#[test]
fn large_inline_pictures_do_not_get_an_extra_half_picture_of_leading() {
    use kernova_document::TextColumns;
    let mut builder = Document::builder();
    builder.last_section.columns = Some(TextColumns { count: 2, gap: 24. });
    let image = builder.add_image(ImageData::new(ImageFormat::Png, vec![0; 64]));
    let height = builder.last_section.page.content_height() * 0.41;
    for _ in 0..4 {
        let mut p = Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(InlineImage {
                    placement: None,
                    image,
                    width: 120.,
                    height,
                })),
                ..RunProps::default()
            },
        ));
        p.props.line_spacing = Some(LineSpacing::Multiple(1.5));
        builder.push(p);
    }
    let doc = builder.build();
    let (system, fonts) = common::text_system();
    let layout = DocumentLayout::new(&doc, &fonts, &system);
    assert_eq!(layout.page_count(), 1);
    assert_eq!(layout.pages[0].regions[0].lines, 0..2);
    assert_eq!(layout.pages[0].regions[1].lines, 2..4);
}

#[test]
fn mixed_character_widths_track_the_ink_without_stretching_extra_spacing() {
    use gpui_kit::px;
    use kernova_editor::layout::pt;
    let (system, fonts) = text_system();
    let mut builder = Document::builder();
    let mut p = Paragraph::new();
    for (width, spacing) in [(100, 0), (50, 0), (200, 0), (50, 40), (100, 0)] {
        let mut props = RunProps::default();
        if (width, spacing) != (100, 0) {
            let extra = props.typography_mut();
            extra.width = Some(width);
            extra.spacing_twips = spacing;
        }
        p = p.with_run(Run::styled("HH", props));
    }
    builder.push(p);
    let doc = builder.build();
    let layout = DocumentLayout::new(&doc, &fonts, &system);
    let line = layout.pages[0].lines[0].layout();
    assert_eq!(line.pieces.len(), 5);
    let normal = line.pieces[0].glyphs.width;
    assert!(normal > px(1.));
    let near = |a: Pixels, b: Pixels| assert!((a - b).abs() < px(0.02), "{a:?} != {b:?}");
    for (i, scale) in [1., 0.5, 2., 0.5, 1.].into_iter().enumerate() {
        let piece = &line.pieces[i];
        assert_eq!(piece.width_scale, scale);
        let spacing = if i == 3 { pt(4.) } else { px(0.) };
        near(piece.glyphs.width, normal * scale + spacing);
        near(piece.x, line.x_of(i * 2));
        near(piece.x + piece.glyphs.width, line.x_of(i * 2 + 2));
        let glyphs = &piece.glyphs.runs[0].glyphs;
        for glyph in glyphs.iter() {
            near(piece.x + glyph.position.x, line.x_of(i * 2 + glyph.index));
        }
    }
}

#[test]
fn adjacent_matrix_equations_have_distinct_columns_rows_and_carets() {
    use kernova_document::scholar::Equation;
    let (system, fonts) = text_system();
    let item = Equation::parse(r"\begin{bmatrix}a&b\\c&d\end{bmatrix}")
        .unwrap()
        .content();
    let mut props = RunProps::default();
    let source = item.label(0);
    props.typography_mut().content = Some(item);
    let run = Run::styled(source.clone(), props);
    let mut builder = Document::builder();
    builder.push(Paragraph::new().with_run(run.clone()).with_run(run));
    let doc = builder.build();
    let layout = DocumentLayout::new(&doc, &fonts, &system);
    let line = layout.pages[0].lines[0].layout();
    let cells = |s: &str| {
        line.pieces
            .iter()
            .filter(|p| p.shown.as_deref() == Some(s))
            .map(|p| (p.x, p.baseline_shift))
            .collect::<Vec<_>>()
    };
    let (a, b, c, d) = (cells("a"), cells("b"), cells("c"), cells("d"));
    assert_eq!(a.len(), 2);
    assert!(a[0].0 < b[0].0 && a[0].1 == b[0].1);
    assert!(a[0].1 > c[0].1 && c[0].1 == d[0].1);
    let middle = line.x_of(source.len());
    assert!(middle > d[0].0 && a[1].0 > middle && line.x_of(2 * source.len()) > d[1].0);
    assert!(line.pieces.iter().all(|p| p.shown.is_some()));
}
