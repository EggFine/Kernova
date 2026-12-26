use super::*;
use crate::testing::{Rng, random_document, random_paragraph, random_range, random_stamp, seeds};
use crate::{ListRef, Moment, ParagraphProps, Run, TableDef};

/// The blocks of a document as they are once the changes in it are accepted,
/// each with those that are one with it then.
fn finals(doc: &Document) -> Vec<Vec<BlockId>> {
    let mut all: Vec<Vec<BlockId>> = Vec::new();
    let mut goes_on = false;
    for block in doc.all_blocks() {
        if !doc.shows(block.id, View::Final) {
            continue;
        }
        match all.last_mut().filter(|_| goes_on) {
            Some(last) => last.push(block.id),
            None => all.push(vec![block.id]),
        }
        goes_on = doc.runs_on(block.id, View::Final);
    }
    let paragraph = |id: &BlockId| doc.paragraph(*id);
    all.retain(|ids| {
        let mut marks = ids
            .iter()
            .filter_map(paragraph)
            .map(Paragraph::mark_deleted);
        marks.any(|mark| mark.is_none())
            || paragraph(&ids[0]).is_none()
            || ids
                .iter()
                .filter_map(paragraph)
                .any(|paragraph| !paragraph.shows_nothing(View::Final))
    });
    all
}

/// Where an offset in one of the blocks as they are in the end is.
fn place(doc: &Document, ids: &[BlockId], mut offset: usize) -> Position {
    let shows = |id: &&BlockId| !doc.paragraph(**id).unwrap().shows_nothing(View::Final);
    if offset == 0 {
        return Position::new(*ids.iter().find(shows).unwrap_or(&ids[0]), 0);
    }
    for id in ids {
        let shown = doc.paragraph(*id).unwrap().shown(View::Final);
        let len = shown.paragraph.len();
        if offset <= len {
            return Position::new(*id, shown.offset_of(offset));
        }
        offset -= len;
    }
    panic!("no such offset")
}

impl Document {
    /// Whether what is taken out is right before or after a block as it is
    /// in the end, in the body.
    fn is_by_hidden(&self, block: usize) -> bool {
        let ids = &finals(self)[block];
        let places = [ids[0], ids[ids.len() - 1]].map(|id| self.place_of(id).unwrap());
        let near = [places[0].checked_sub(1), Some(places[1] + 1)];
        let mut near = near.into_iter().flatten();
        near.any(|place| {
            let block = self.all_blocks().get(place);
            block.is_some_and(|block| !self.shows(block.id, View::Final))
        })
    }

    /// Whether the first row of a merged cell is taken out and not all of
    /// its rows are, so that one of the others gets a cell there once that
    /// is accepted.
    fn hides_start_of_cell(&self) -> bool {
        let tables = self.tables().iter();
        let mut tables = tables.filter(|(id, _)| self.table_places(**id).is_some());
        tables.any(|(_, table)| {
            let shows = |row: usize| table.rows[row].is_shown(View::Final);
            let mut areas = table.areas().into_iter();
            areas.any(|(mut rows, _)| !shows(rows.start) && rows.any(shows))
        })
    }

    /// Whether a table is right before or after what ends a range.
    fn is_by_table(&self, range: Range) -> bool {
        let end = self.ordered(range).map_or(range.end, |(_, end)| end);
        let place = self.place_of(end.block).unwrap();
        let near = self.all_blocks()[place.saturating_sub(1)..].iter().take(3);
        near.filter_map(cell_of).next().is_some()
    }
}

fn has_moves(doc: &Document) -> bool {
    let mut changes = doc.tracked_changes().into_iter();
    changes.any(|change| change.moved.is_some())
}

/// What the blocks of a document say, whatever their ids.
fn content(doc: &Document) -> Vec<Block> {
    let mut blocks = doc.all_blocks().to_vec();
    for block in &mut blocks {
        block.id = BlockId(0);
    }
    blocks
}

fn texts(doc: &Document) -> Vec<Vec<Run>> {
    let paragraphs = doc.all_blocks().iter().map(Block::as_paragraph);
    paragraphs
        .map(|paragraph| paragraph.map(|p| p.runs.clone()).unwrap_or_default())
        .collect()
}

/// A document in a few words, to see what went wrong.
fn sketch(doc: &Document) -> String {
    let edit = |sign: &str, edit: Option<&TrackedEdit>| {
        edit.map_or(String::new(), |edit| format!("{sign}{}", edit.by.author))
    };
    let lines = doc.all_blocks().iter().map(|block| {
        let Some(p) = block.as_paragraph() else {
            return format!("{:?} --", block.id.0);
        };
        let format = |format: &ParagraphFormat| {
            let set = &format.props;
            let props = (set.indent_left, set.page_break_before);
            format!("{} {props:?} {:?}", format.style, format.list.is_some())
        };
        let runs = p.runs.iter().map(|run| {
            let props = &run.props;
            format!(
                "{:?}[{}{}{}{}]",
                run.text,
                props.bold.map_or("", |_| "b"),
                edit("+", props.inserted()),
                edit("-", props.deleted()),
                props
                    .formatted()
                    .map_or(String::new(), |was| format!("~{}", was.by.author)),
            )
        });
        format!(
            "{} {}{}{}{} {}",
            block.id.0,
            runs.collect::<Vec<_>>().join(" "),
            edit(" +", p.mark_inserted()),
            edit(" -", p.mark_deleted()),
            p.cell.map_or(String::new(), |cell| {
                let rows = &doc.table(cell.table).unwrap().rows;
                let row = rows.iter().find(|row| row.id == cell.row).unwrap();
                let (put, out) = (edit("+", row.inserted()), edit("-", row.deleted()));
                format!(" {}.{}.{}{put}{out}", cell.table, cell.row, cell.column)
            }),
            format(&ParagraphFormat::of(p))
                + &p.formatted().map_or(String::new(), |was| {
                    format!(" was({}) {}", was.by.author, format(&was.format))
                }),
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn ada() -> Stamp {
    Stamp::new("Ada", Moment::new(95, 0))
}

fn doc_with(lines: &[&str]) -> Document {
    let mut builder = Document::builder();
    for line in lines {
        builder.push(Paragraph::with_text(*line));
    }
    builder.build()
}

/// What each tracked change is, whose, and the text it is on.
fn said(doc: &Document) -> Vec<(TrackedKind, String, String)> {
    let changes = doc.tracked_changes().into_iter().map(|change| {
        let text = doc.copy_fragment(change.range).unwrap();
        let text: Vec<String> = text.iter().map(Paragraph::text).collect();
        (change.kind, change.by.author.to_string(), text.join("¶"))
    });
    changes.collect()
}

fn change(kind: TrackedKind, by: &str, text: &str) -> (TrackedKind, String, String) {
    (kind, by.to_owned(), text.to_owned())
}

#[test]
fn what_is_taken_out_stays_and_what_was_just_put_in_goes() {
    let mut doc = doc_with(&["one two three"]);
    let block = doc.start().block;
    let at = |offset| Position::new(block, offset);
    doc.edit(Origin::User, |tx| {
        tx.update_settings(|settings| settings.track_changes = true)
    })
    .unwrap();
    // "two" is replaced, and what is new goes after what it replaces.
    doc.edit_by(Origin::User, ada(), |tx| {
        let start = tx.delete(Range::new(at(4), at(7)))?;
        assert_eq!(start, at(4));
        let after = tx.doc().after_deleted(start);
        assert_eq!(after, at(7));
        tx.insert_text(after, "2x").map(drop)
    })
    .unwrap();
    use TrackedKind::{Deleted, Inserted};
    assert_eq!(doc.plain_text(), "one two2x three");
    let all = [change(Deleted, "Ada", "two"), change(Inserted, "Ada", "2x")];
    assert_eq!(said(&doc), all);
    assert_eq!(doc.tracked_changes()[0].by.at, Some(Moment::new(60, 0)));

    // One letter of it goes for good, unlike that of someone else's.
    let last = Range::new(at(8), at(9));
    doc.edit_by(Origin::User, ada(), |tx| tx.delete(last))
        .unwrap();
    assert_eq!(doc.plain_text(), "one two2 three");
    let ben = Stamp::new("Ben", Moment::new(300, 0));
    doc.edit_by(Origin::User, ben, |tx| tx.delete(Range::new(at(7), at(9))))
        .unwrap();
    let all = [
        change(Deleted, "Ada", "two"),
        change(Deleted, "Ben", "2 "),
        change(Inserted, "Ada", "2"),
    ];
    assert_eq!(said(&doc), all);
    assert_eq!(doc.shown(View::Final).plain_text(), "one three");
    assert_eq!(doc.shown(View::Original).plain_text(), "one two three");

    // Where things are in a view, and back.
    let shown = doc.paragraph(block).unwrap().shown(View::Final);
    assert_eq!(shown.paragraph.text(), "one three");
    assert_eq!((shown.shown_offset(6), shown.shown_offset(10)), (4, 5));
    assert_eq!((shown.offset_of(4), shown.offset_of(5)), (4, 10));
    assert_eq!(shown.pieces_of(2..6), [2..4, 9..11]);
}

#[test]
fn formatting_is_kept_as_it_was_at_first() {
    let mut doc = doc_with(&["one two"]);
    let block = doc.start().block;
    let word = Range::new(Position::new(block, 0), Position::new(block, 3));
    let mut format = |f: fn(&mut RunProps)| {
        doc.edit_tracked(Origin::User, ada(), |tx| tx.format_text(word, f))
            .unwrap();
        doc.paragraph(block).unwrap().runs[0].props.clone()
    };
    format(|props| props.bold = Some(true));
    let props = format(|props| props.italic = Some(true));
    assert_eq!(props.formatted().unwrap().props, RunProps::default());
    format(|props| props.italic = None);
    // As it was, it is no change.
    let props = format(|props| props.bold = None);
    assert_eq!(props, RunProps::default());
    // Comments are no formatting.
    format(|props| props.bold = Some(true));
    assert_eq!(said(&doc), [change(TrackedKind::Formatted, "Ada", "one")]);
    doc.edit(Origin::User, |tx| tx.reject_all()).unwrap();
    assert_eq!(doc, doc_with(&["one two"]));
}

#[test]
fn paragraphs_are_cut_and_joined() {
    let mut original = doc_with(&["Title", "one", "two"]);
    let ids: Vec<BlockId> = original.blocks().iter().map(|block| block.id).collect();
    original
        .edit(Origin::User, |tx| {
            tx.set_paragraph_style(ids[0], StyleId::heading(1))
        })
        .unwrap();
    let mut doc = original.clone();
    // Enter after the title, and what is written there.
    let (new, _) = doc
        .edit_tracked(Origin::User, ada(), |tx| {
            let new = tx.split_block(Position::new(ids[0], 5))?;
            tx.insert_text(new, "New")?;
            Ok(new.block)
        })
        .unwrap();
    // Text and its paragraph are one change, and that it is no heading is
    // part of it.
    use TrackedKind::{Deleted, Inserted};
    assert_eq!(said(&doc), [change(Inserted, "Ada", "¶New")]);
    assert_eq!(doc.paragraph(new).unwrap().style, StyleId::NORMAL);
    assert!(doc.runs_on(ids[0], View::Original) && !doc.runs_on(ids[0], View::Final));
    assert_eq!(content(&doc.shown(View::Original)), content(&original));

    // The next two become one.
    let gap = Range::new(Position::new(ids[1], 3), Position::new(ids[2], 0));
    doc.edit_tracked(Origin::User, ada(), |tx| tx.delete(gap))
        .unwrap();
    assert_eq!(said(&doc)[1], change(Deleted, "Ada", "¶"));
    assert!(doc.runs_on(ids[1], View::Final));
    assert_eq!(doc.shown(View::Final).plain_text(), "Title\nNew\nonetwo");
    // An assistant is given them as one, too.
    doc.edit_tracked(Origin::Ai, ada(), |tx| {
        tx.update_paragraph(ids[1], |paragraph| {
            assert_eq!(paragraph.text(), "onetwo");
            paragraph.runs = vec![Run::new("one and two")];
        })
    })
    .unwrap();
    assert_eq!(
        doc.shown(View::Final).plain_text(),
        "Title\nNew\none and two"
    );
    doc.edit(Origin::User, |tx| tx.reject_all()).unwrap();
    assert_eq!(content(&doc), content(&original));
}

#[test]
fn what_is_moved_has_two_ends_that_go_together() {
    use TrackedKind::{Deleted, Inserted, MovedAway, MovedHere};
    let original = doc_with(&["one", "two", "three", "four"]);
    let ids: Vec<BlockId> = original.blocks().iter().map(|block| block.id).collect();
    let mut doc = original.clone();
    doc.edit_tracked(Origin::User, ada(), |tx| {
        tx.move_blocks(ids[1], ids[2], Some(ids[3]))
    })
    .unwrap();
    // The mark that ended the last is that of what is last now.
    let moved = [
        change(MovedAway, "Ada", "two¶three¶"),
        change(MovedHere, "Ada", "¶two¶three"),
    ];
    assert_eq!(said(&doc), moved);
    let ends = doc.tracked_changes();
    assert_eq!(ends[0].moved, ends[1].moved);
    let last = "one\nfour\ntwo\nthree";
    assert_eq!(doc.shown(View::Final).plain_text(), last);
    assert_eq!(content(&doc.shown(View::Original)), content(&original));

    // Either end stands for both, as does a part of one.
    let in_two = Position::new(ids[1], 1);
    let part = Range::new(in_two, Position::new(ids[1], 2));
    for end in &ends {
        let mut doc = doc.clone();
        doc.edit(Origin::User, |tx| tx.accept(end)).unwrap();
        assert!(!doc.has_tracked_changes());
        assert_eq!(doc.plain_text(), last);
    }
    let mut back = doc.clone();
    back.edit(Origin::User, |tx| tx.reject_in(part)).unwrap();
    assert!(!back.has_tracked_changes());
    assert_eq!(content(&back), content(&original));

    // A copy is only put in.
    let copy = doc.copy_fragment(ends[1].range).unwrap();
    let mut copied = doc.clone();
    copied
        .edit(Origin::User, |tx| {
            tx.insert_fragment(tx.doc().start(), copy)
        })
        .unwrap();
    assert_eq!(copied.tracked_changes()[0].kind, Inserted);

    // Once whoever moved it takes it out again, it is as if it was taken out
    // where it was.
    let there = ends[1].range;
    doc.edit_tracked(Origin::User, ada(), |tx| tx.delete(there))
        .unwrap();
    assert_eq!(said(&doc), [change(Deleted, "Ada", "two¶three¶")]);
}

#[test]
fn rows_and_tables_are_put_in_and_taken_out() {
    use TrackedKind::{Deleted, Inserted};
    let mut original = doc_with(&["before", "after"]);
    let after = original.blocks()[1].id;
    let ((table, _), _) = original
        .edit(Origin::User, |tx| {
            let (table, _) =
                tx.insert_table(Position::new(after, 0), TableDef::new(2, 2, 100.0))?;
            let cells: Vec<_> = tx.doc().table(table).unwrap().cells(table).collect();
            for (cell, text) in cells.into_iter().zip(["a", "b", "c", "d"]) {
                let block = tx.doc().cell_blocks(cell)[0];
                tx.insert_text(Position::new(block, 0), text)?;
            }
            Ok((table, after))
        })
        .unwrap();
    let mut doc = original.clone();
    let ben = || Stamp::new("Ben", Moment::new(300, 0));
    let rows = |doc: &Document| -> Vec<_> {
        let rows = doc.table(table).unwrap().rows.iter();
        rows.map(|row| row.id).collect()
    };
    let old = rows(&doc);
    // Two rows are put in, and one of them is taken out by another.
    let (new, _) = doc
        .edit_tracked(Origin::User, ada(), |tx| tx.insert_rows(table, 1, 2))
        .unwrap();
    doc.edit_tracked(Origin::User, ben(), |tx| {
        tx.remove_rows(table, &[new[1], old[1]])
    })
    .unwrap();
    let all = [
        change(Inserted, "Ada", "¶¶¶"),
        change(Deleted, "Ben", "¶¶c¶d"),
    ];
    assert_eq!(said(&doc), all);
    assert_eq!(rows(&doc.shown(View::Final)), [old[0], new[0]]);
    assert_eq!(content(&doc.shown(View::Original)), content(&original));

    // The first may still take the other row out for good.
    doc.edit_tracked(Origin::User, ada(), |tx| tx.remove_rows(table, &new[..1]))
        .unwrap();
    assert_eq!(rows(&doc), [old[0], new[1], old[1]]);
    let taken_out = doc.tracked_changes().swap_remove(0);
    doc.edit(Origin::User, |tx| tx.accept(&taken_out)).unwrap();
    assert_eq!(rows(&doc), old[..1]);
    assert!(!doc.has_tracked_changes());

    // Once all rows are out, so is the table, and the paragraphs around it
    // meet if the mark between them goes.
    let ends = Range::new(doc.start(), Position::new(after, 0));
    let mut whole = doc.clone();
    whole
        .edit_tracked(Origin::User, ben(), |tx| tx.delete(ends))
        .unwrap();
    assert_eq!(said(&whole).len(), 1);
    assert_eq!(whole.shown(View::Final).plain_text(), "after");
    doc.edit_tracked(Origin::User, ben(), |tx| tx.remove_table(table))
        .unwrap();
    assert_eq!(said(&doc), [change(Deleted, "Ben", "a¶b")]);
    assert_eq!(doc.shown(View::Final).plain_text(), "before\nafter");
}

#[derive(Clone, Debug)]
enum Change {
    Type(usize, usize, String),
    Delete((usize, usize), (usize, usize)),
    Enter(usize, usize),
    Format((usize, usize), (usize, usize), usize),
    Style(usize, StyleId),
    Indent(usize, usize),
    Rewrite(usize, Vec<Run>),
    Add(usize, Vec<Paragraph>),
    Remove(usize),
    Paste(usize, usize, Vec<Paragraph>),
    List(usize),
    AddTable(usize, usize, usize, usize),
    /// From one to another, to after a third or to the start.
    Move(usize, usize, Option<usize>),
    DropTable(TableId),
    /// Before a row, counting those that are left.
    AddRows(TableId, usize, usize),
    DropRows(TableId, Vec<LineId>),
}

impl Change {
    fn random(doc: &Document, rng: &mut Rng) -> Change {
        let blocks = doc.all_blocks();
        let spot = |rng: &mut Rng, near: Option<usize>| loop {
            let place = match near {
                Some(near) => (near + rng.below(3)).min(blocks.len() - 1),
                None => rng.below(blocks.len()),
            };
            let Some(paragraph) = blocks[place].as_paragraph() else {
                if let Some(near) = near {
                    return (near, 0);
                }
                continue;
            };
            let mut offset = rng.below(paragraph.len() + 1);
            while !paragraph.is_char_boundary(offset) {
                offset -= 1;
            }
            return (place, offset);
        };
        let at = spot(rng, None);
        let some = |rng: &mut Rng| {
            (0..rng.below(3) + 1)
                .map(|_| random_paragraph(rng))
                .collect()
        };
        let table = blocks[at.0].as_paragraph().and_then(|p| p.cell);
        let table = table.and_then(|cell| Some((cell.table, doc.table(cell.table)?)));
        match rng.below(29) {
            0..=3 => Change::Type(at.0, at.1, ["x", "yz ", "字"][rng.below(3)].to_owned()),
            4..=7 => {
                let to = spot(rng, Some(at.0));
                let (first, last) = (at.0.min(to.0), at.0.max(to.0));
                let cells = blocks[first..=last].iter().map(cell_of);
                let mut tables: Vec<_> = cells.map(|cell| cell.map(|cell| cell.table)).collect();
                tables.dedup();
                // An empty paragraph comes in the place of several tables.
                match tables.len() > 1 && !tables.contains(&None) {
                    true => Change::Remove(at.0),
                    false => Change::Delete(at, to),
                }
            }
            8 | 9 => Change::Enter(at.0, at.1),
            10 | 11 => Change::Format(at, spot(rng, Some(at.0)), rng.below(5)),
            12 => {
                let style = [StyleId::NORMAL, StyleId::QUOTE, StyleId::heading(2)];
                Change::Style(at.0, style[rng.below(3)].clone())
            }
            13 => Change::Indent(at.0, rng.below(3)),
            14 => Change::Rewrite(at.0, random_paragraph(rng).runs),
            15 => Change::Add(at.0, some(rng)),
            16 | 17 => Change::Remove(at.0),
            18 => Change::Paste(at.0, at.1, some(rng)),
            19 => Change::List(at.0),
            20..=22 => {
                let body = blocks
                    .iter()
                    .take_while(|block| !block.is_boundary())
                    .count();
                let first = rng.below(body);
                let last = (first + rng.below(3)).min(body - 1);
                let whole = |at: usize| match cell_of(&blocks[at]) {
                    Some(cell) => {
                        let places = doc.table_places(cell.table).unwrap();
                        places.start..places.end
                    }
                    None => at..at + 1,
                };
                let (first, last) = (whole(first).start, whole(last).end - 1);
                let after = whole(rng.below(body)).end - 1;
                let after = rng.chance(80).then_some(after);
                match after.is_some_and(|after| (first..=last).contains(&after)) {
                    true => Change::Remove(at.0),
                    false => Change::Move(first, last, after),
                }
            }
            _ => match table {
                Some((id, _)) if rng.chance(10) => Change::DropTable(id),
                Some((id, table)) if rng.chance(50) => {
                    Change::AddRows(id, rng.below(table.rows.len() + 1), rng.below(2) + 1)
                }
                Some((id, table)) => {
                    let row = table.rows[rng.below(table.rows.len())].id;
                    let other = table.rows[rng.below(table.rows.len())].id;
                    Change::DropRows(id, vec![row, other])
                }
                None if rng.chance(40) => {
                    Change::AddTable(at.0, at.1, rng.below(3) + 1, rng.below(2) + 1)
                }
                None => Change::Indent(at.0, 0),
            },
        }
    }

    /// Makes the change, with places in what is left once the changes in the
    /// document are accepted.
    fn make(&self, tx: &mut Tx<'_>) -> Result<(), EditError> {
        let blocks = finals(tx.doc());
        let at =
            |tx: &Tx<'_>, (block, offset): (usize, usize)| place(tx.doc(), &blocks[block], offset);
        match self.clone() {
            Change::Type(block, offset, text) => {
                let at = at(tx, (block, offset));
                tx.insert_text(at, &text).map(drop)
            }
            Change::Delete(from, to) => {
                let range = Range::new(at(tx, from), at(tx, to));
                tx.delete(range).map(drop)
            }
            Change::Enter(block, offset) => {
                let at = at(tx, (block, offset));
                tx.split_block(at).map(drop)
            }
            Change::Format(from, to, what) => {
                let range = Range::new(at(tx, from), at(tx, to));
                tx.format_text(range, |props| match what {
                    0 => props.bold = Some(true),
                    1 => props.bold = None,
                    2 => props.font_size = Some(9.0),
                    3 => props.italic = Some(true),
                    _ => {
                        // What it shows is no formatting.
                        *props = RunProps {
                            image: props.image.clone(),
                            field: props.field,
                            ..RunProps::default()
                        }
                    }
                })
            }
            Change::Style(block, style) => tx.set_paragraph_style(blocks[block][0], style),
            Change::Indent(block, what) => {
                tx.update_paragraph(blocks[block][0], |paragraph| match what {
                    0 => paragraph.props.indent_left = Some(12.0),
                    1 => paragraph.props.page_break_before = Some(true),
                    _ => paragraph.props = ParagraphProps::default(),
                })
            }
            Change::Rewrite(block, runs) => {
                tx.update_paragraph(blocks[block][0], |paragraph| paragraph.runs = runs)
            }
            Change::Add(block, new) => tx.insert_paragraphs(Some(blocks[block][0]), new).map(drop),
            Change::Remove(block) => tx.remove_block(blocks[block][0]),
            Change::Paste(block, offset, new) => {
                let at = at(tx, (block, offset));
                tx.insert_fragment(at, new).map(drop)
            }
            Change::AddTable(block, offset, rows, columns) => {
                let at = at(tx, (block, offset));
                tx.insert_table(at, TableDef::new(rows, columns, 100.0))
                    .map(drop)
            }
            Change::Move(first, last, after) => {
                let after = after.map(|after| blocks[after][0]);
                tx.move_blocks(blocks[first][0], blocks[last][0], after)
            }
            Change::DropTable(id) => tx.remove_table(id).map(drop),
            Change::AddRows(id, before, count) => {
                let rows = &tx.doc().table(id).unwrap().rows;
                let mut left = rows.iter().enumerate();
                let mut left = left.by_ref().filter(|(_, row)| row.deleted().is_none());
                let at = left.nth(before).map_or(rows.len(), |(at, _)| at);
                tx.insert_rows(id, at, count).map(drop)
            }
            Change::DropRows(id, rows) => tx.remove_rows(id, &rows),
            Change::List(block) => {
                let list = tx.doc().lists().keys().next_back().copied();
                let list = list.map(|list| ListRef { list, level: 0 });
                tx.set_list(blocks[block][0], list)
            }
        }
    }
}

#[test]
fn a_table_in_a_comment_is_not_tracked() {
    let mut doc = Document::new();
    let at = doc.start();
    let by = Stamp::new("张三", Moment::new(90, 0));
    let tracked = |doc: &mut Document, f: &mut dyn FnMut(&mut Tx<'_>) -> Result<(), EditError>| {
        doc.edit_tracked(Origin::User, by.clone(), |tx| f(tx))
            .unwrap();
    };
    let mut comment = None;
    doc.edit(Origin::User, |tx| {
        let said = vec![Paragraph::with_text("意见")];
        comment =
            Some(tx.add_comment(Range::new(at, at), crate::Comment::new(by.clone()), said)?);
        Ok(())
    })
    .unwrap();
    let inside = doc.story(comment.unwrap()).unwrap()[0].id;
    let mut table = None;
    tracked(&mut doc, &mut |tx| {
        let grid = TableDef::new(2, 2, 100.0);
        table = Some(tx.insert_table(Position::new(inside, 0), grid)?.0);
        tx.insert_rows(table.unwrap(), 1, 1).map(drop)
    });
    assert!(!doc.has_tracked_changes());
    assert_eq!(doc.table(table.unwrap()).unwrap().rows.len(), 3);
}

/// A document without tracked changes, or comments, which are not tracked.
fn plain_document(rng: &mut Rng) -> Document {
    let mut documents = std::iter::repeat_with(|| random_document(rng).shown(View::Final));
    documents.find(|doc| doc.comments().is_empty()).unwrap()
}

/// The same edits, tracked and not: accepted, they come to the same, and
/// rejected, to nothing.
#[test]
fn accepting_makes_and_rejecting_unmakes_what_was_edited() {
    let mut formats = 0;
    let mut emptied = 0;
    let mut edits = 0;
    for seed in seeds(600) {
        let mut rng = Rng::new(seed);
        let original = plain_document(&mut rng);
        let (mut plain, mut tracked) = (original.clone(), original.clone());
        for _ in 0..rng.below(12) + 1 {
            if tracked.hides_start_of_cell() {
                break;
            }
            let change = Change::random(&plain, &mut rng);
            let by = random_stamp(&mut rng);
            if matches!(change, Change::AddTable(block, ..) if tracked.is_by_hidden(block)) {
                // An empty paragraph keeps it apart from the table that is
                // taken out but still there.
                continue;
            }
            let before = tracked.clone();
            assert_eq!(
                finals(&tracked).len(),
                plain.all_blocks().len(),
                "{seed} {change:?}\n{}\n{}",
                sketch(&tracked),
                sketch(&plain)
            );
            let done = plain.edit(Origin::User, |tx| change.make(tx));
            let marked = tracked.edit_tracked(Origin::User, by, |tx| change.make(tx));
            if done.is_ok() && matches!(marked, Err(EditError::BrokenTable(_))) {
                // The table of one cell went with its paragraph.
                plain = tracked.shown(View::Final);
                continue;
            }
            assert_eq!(
                done.is_ok(),
                marked.is_ok(),
                "{seed} {change:?} {:?} {marked:?}\n{}\n{}",
                done.err(),
                sketch(&before),
                sketch(&plain),
            );
            let Ok((_, marked)) = marked else { continue };
            edits += 1;

            let accepted = tracked.shown(View::Final);
            let rejected = tracked.shown(View::Original);
            let story = || {
                let docs = [
                    ("before", &before),
                    ("after", &tracked),
                    ("accepted", &accepted),
                    ("plain", &plain),
                    ("rejected", &rejected),
                    ("original", &original),
                ];
                let docs = docs.map(|(name, doc)| format!("{name}:\n{}\n", sketch(doc)));
                format!("{seed} {change:?}\n{}", docs.concat())
            };
            let is_same = texts(&accepted) == texts(&plain);
            assert!(is_same, "accept {}", story());
            assert!(
                content(&rejected) == content(&original),
                "reject {}",
                story()
            );
            if content(&accepted) != content(&plain) {
                // An empty paragraph by a table goes if the mark that ends
                // it was out before its text was.
                emptied += usize::from(!is_same);
                formats += usize::from(is_same);
                if std::env::var_os("SHOW").is_some() {
                    println!("format {}\n", story());
                }
                plain = accepted;
            }
            let mut undone = tracked.clone();
            undone.apply(&marked.inverted()).unwrap();
            assert_eq!(undone, before, "{seed}");
        }
    }
    println!("{formats} of {edits} differ in a paragraph's format, {emptied} in an empty one");
}

/// Whichever way the changes are gone through, one by one or by stretches of
/// text, all of them accepted or rejected is the same.
#[test]
fn changes_can_be_gone_through_in_any_order() {
    for seed in seeds(600) {
        let mut rng = Rng::new(seed);
        let mut doc = plain_document(&mut rng);
        for _ in 0..rng.below(8) + 1 {
            let by = random_stamp(&mut rng);
            if doc.hides_start_of_cell() {
                break;
            }
            let shown = doc.shown(View::Final);
            let change = Change::random(&shown, &mut rng);
            assert_eq!(
                finals(&doc).len(),
                shown.all_blocks().len(),
                "{seed}\n{}\n{}",
                sketch(&doc),
                sketch(&shown)
            );
            let _ = doc.edit_tracked(Origin::User, by, |tx| change.make(tx));
        }
        let accept = rng.chance(50);
        let view = [View::Original, View::Final][usize::from(accept)];
        let all = doc.shown(view);
        let before = doc.clone();
        let mut left = 200;
        let mut by_table = false;
        while doc.has_tracked_changes() {
            left -= 1;
            assert!(left > 0, "{seed}\n{}\n{}", sketch(&before), sketch(&doc));
            let changes = doc.tracked_changes();
            assert!(
                !changes.is_empty(),
                "{seed}\n{}\n\n{}",
                sketch(&before),
                sketch(&doc)
            );
            let change = changes[rng.below(changes.len())].clone();
            let range = match rng.chance(50) {
                true => None,
                false => Some(random_range(&doc, &mut rng)),
            };
            let was = doc.clone();
            if std::env::var_os("SHOW").is_some() {
                println!("{change:?} {range:?}\n{}\n", sketch(&was));
            }
            by_table |= match range {
                Some(range) => {
                    was.is_by_table(range) || !was.tables().is_empty() && has_moves(&was)
                }
                None => {
                    let ends = changes.iter().filter(|end| {
                        **end == change || change.moved.is_some() && end.moved == change.moved
                    });
                    ends.map(|end| end.range).any(|end| was.is_by_table(end))
                }
            };
            let (_, made) = doc
                .edit(Origin::User, |tx| match (range, accept) {
                    (None, true) => tx.accept(&change),
                    (None, false) => tx.reject(&change),
                    (Some(range), true) => tx.accept_in(range),
                    (Some(range), false) => tx.reject_in(range),
                })
                .unwrap_or_else(|error| {
                    assert_eq!(error, EditError::AcrossStories);
                    Default::default()
                });
            assert!(
                range.is_some() || !made.is_empty(),
                "{seed} {change:?}\n{}",
                sketch(&was)
            );
        }
        // Paragraphs are not joined over a table that goes later, so an empty
        // one may be left there, too.
        let kept = |doc: &Document| -> Vec<Vec<Run>> {
            let texts = texts(doc).into_iter();
            match by_table {
                true => {
                    let mut all = Paragraph::new();
                    texts.for_each(|runs| all.append(runs));
                    vec![all.runs]
                }
                false => texts.collect(),
            }
        };
        assert!(
            kept(&doc) == kept(&all),
            "{seed}\n{}\n\n{}\n\n{}",
            sketch(&before),
            sketch(&doc),
            sketch(&all)
        );
    }
}
