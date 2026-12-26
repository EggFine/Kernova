//! Edits: [`Document::edit`], and the [`Transaction`]s it records.

use crate::step::{Step, runs_len};
use crate::transform::holds;
use crate::{Block, BlockId, Document, EditError, Origin, Position, Range, Stamp, Tx};

/// The steps of one edit, applied together and undone together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transaction {
    pub origin: Origin,
    pub steps: Vec<Step>,
    /// The selection before the edit, so undoing it can restore the
    /// selection. Editors fill this in; [`Document::edit`] leaves it `None`.
    pub selection_before: Option<Range>,
    /// The selection after the edit, restored by redo.
    pub selection_after: Option<Range>,
}

impl Transaction {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The transaction that undoes this one.
    pub fn inverted(&self) -> Transaction {
        Transaction {
            origin: self.origin,
            steps: self.steps.iter().rev().map(Step::inverted).collect(),
            selection_before: self.selection_after,
            selection_after: self.selection_before,
        }
    }

    /// Ids of the blocks this transaction wrote, in the order it wrote them,
    /// without repeats. Some may have been removed again by a later step.
    pub fn written_blocks(&self) -> Vec<BlockId> {
        let mut ids = Vec::new();
        for id in self.steps.iter().flat_map(Step::written_blocks) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    /// Where `at`, a position from before this transaction, ends up in
    /// `doc`, the document this transaction left.
    ///
    /// The position stays with the text around it: text put in or taken out
    /// before it shifts it, and it goes along when its paragraph is split,
    /// joined or moved. Text put in right at it goes after it. A position
    /// inside text that was replaced moves to the end of the replacement,
    /// and one in a paragraph that was removed to the start of what stands
    /// in its place.
    pub fn map_position(&self, doc: &Document, at: Position) -> Position {
        match Place::follow(at, &self.steps) {
            Place::Text { at, .. } => clamp_to_paragraph(doc, at),
            Place::After(block) => doc.place_after(block),
        }
    }
}

/// Where a position is, while steps are followed.
#[derive(Clone, Copy)]
enum Place {
    /// In text. `replaced` when the text around it was deleted, so that text
    /// put in there takes its place, and the position goes after it.
    Text { at: Position, replaced: bool },
    /// Its paragraph was removed: right after a block, or first.
    After(Option<BlockId>),
}

impl Place {
    fn follow(at: Position, steps: &[Step]) -> Place {
        let start = Place::Text {
            at,
            replaced: false,
        };
        steps.iter().fold(start, Place::after)
    }

    fn after(self, step: &Step) -> Place {
        match self {
            Place::Text { at, replaced } => {
                let to = |block: BlockId, offset: usize| Place::Text {
                    at: Position::new(block, offset),
                    replaced,
                };
                match step {
                    Step::InsertText { at: start, runs }
                        if start.block == at.block
                            && (start.offset < at.offset
                                || start.offset == at.offset && replaced) =>
                    {
                        to(at.block, at.offset + runs_len(runs))
                    }
                    Step::DeleteText { at: start, runs }
                        if start.block == at.block && start.offset < at.offset =>
                    {
                        match at.offset.checked_sub(start.offset + runs_len(runs)) {
                            Some(beyond) if beyond > 0 => to(at.block, start.offset + beyond),
                            _ => Place::Text {
                                at: *start,
                                replaced: true,
                            },
                        }
                    }
                    Step::Split { at: cut, tail, .. }
                        if cut.block == at.block && (cut.offset < at.offset || cut.offset == 0) =>
                    {
                        to(*tail, at.offset - cut.offset)
                    }
                    Step::Join { at: end, tail, .. } if *tail == at.block => {
                        to(end.block, end.offset + at.offset)
                    }
                    Step::DeleteBlocks { after, blocks } if holds(blocks, at.block) => {
                        Place::After(before_deleted(*after, blocks, at.block))
                    }
                    _ => self,
                }
            }
            Place::After(None) => self,
            Place::After(Some(id)) => match step {
                Step::Split { at, tail, .. } if at.block == id => Place::After(Some(*tail)),
                Step::Join { at, tail, .. } if *tail == id => Place::After(Some(at.block)),
                Step::DeleteBlocks { after, blocks } if holds(blocks, id) => {
                    Place::After(before_deleted(*after, blocks, id))
                }
                _ => self,
            },
        }
    }
}

/// The block that stands before one of those that go, once they are gone. If
/// its story goes too, the start of the body stands in for it.
fn before_deleted(after: Option<BlockId>, blocks: &[Block], id: BlockId) -> Option<BlockId> {
    let mut until = blocks.iter().take_while(|block| block.id != id);
    let story_goes = until.any(Block::is_boundary)
        || blocks
            .iter()
            .any(|block| block.id == id && block.is_boundary());
    after.filter(|_| !story_goes)
}

/// Where a selection is after steps. An end whose paragraph they removed
/// stays, for whoever restores the selection to find a place for.
pub(crate) fn map_range(range: Range, steps: &[Step]) -> Range {
    let map = |at: Position| match Place::follow(at, steps) {
        Place::Text { at, .. } => at,
        Place::After(_) => at,
    };
    Range::new(map(range.start), map(range.end))
}

/// The position itself if it is valid, or the nearest character boundary
/// before it in the same paragraph.
fn clamp_to_paragraph(doc: &Document, pos: Position) -> Position {
    let Some(paragraph) = doc.paragraph(pos.block) else {
        return doc.start();
    };
    let mut offset = pos.offset.min(paragraph.len());
    while !paragraph.is_char_boundary(offset) {
        offset -= 1;
    }
    Position::new(pos.block, offset)
}

impl Document {
    /// Makes an edit. The closure changes the document through [`Tx`]; if it
    /// returns an error, or leaves a table it changed broken, every change it
    /// made is rolled back. An edit that leaves a table at the end of the
    /// document adds an empty paragraph after it, as Word keeps one there,
    /// so there is somewhere to write after the table.
    ///
    /// Returns the closure's result and the transaction to record in
    /// [`History`](crate::History).
    pub fn edit<T>(
        &mut self,
        origin: Origin,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        self.edit_with(origin, None, f)
    }

    /// Makes an [edit](Self::edit) by someone, which is tracked if the
    /// document [says so](crate::Settings::track_changes). What they and an
    /// assistant working for them write goes through this; accepting and
    /// rejecting changes does not.
    pub fn edit_by<T>(
        &mut self,
        origin: Origin,
        by: Stamp,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        let by = self.settings().track_changes.then_some(by);
        self.edit_with(origin, by, f)
    }

    /// Makes an [edit](Self::edit) that is tracked as made by someone,
    /// whatever the document says.
    pub fn edit_tracked<T>(
        &mut self,
        origin: Origin,
        by: Stamp,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        self.edit_with(origin, Some(by), f)
    }

    fn edit_with<T>(
        &mut self,
        origin: Origin,
        by: Option<Stamp>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<(T, Transaction), EditError> {
        let mut tx = Tx::new(self);
        if let Some(by) = by {
            tx = tx.tracked_by(by.to_the_minute());
        }
        let result = f(&mut tx).and_then(|value| {
            tx.finish()?;
            Ok(value)
        });
        let steps = tx.into_steps();
        match result {
            Ok(value) => Ok((
                value,
                Transaction {
                    origin,
                    steps,
                    selection_before: None,
                    selection_after: None,
                },
            )),
            Err(error) => {
                self.rollback(&steps);
                Err(error)
            }
        }
    }

    /// Applies a recorded transaction, such as an undo. If a step does not
    /// match the document, nothing is changed.
    pub fn apply(&mut self, transaction: &Transaction) -> Result<(), EditError> {
        self.apply_steps(&transaction.steps)?;
        if self.blocks().is_empty() {
            self.rollback(&transaction.steps);
            return Err(EditError::LastBlock);
        }
        Ok(())
    }

    /// Applies steps, which may leave something to
    /// [settle](Document::settle), or none of them.
    pub(crate) fn apply_steps(&mut self, steps: &[Step]) -> Result<(), EditError> {
        for (applied, step) in steps.iter().enumerate() {
            if let Err(error) = self.apply_step(step) {
                self.rollback(&steps[..applied]);
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn rollback(&mut self, applied: &[Step]) {
        for step in applied.iter().rev() {
            self.apply_step(&step.inverted())
                .expect("the inverse of an applied step applies");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        History, IMAGE_CHAR, ImageData, ImageId, InlineImage, LineId, ListDef, ListId, ListKind,
        ListRef, Metadata, PageSetup, Paragraph, Run, RunProps, Style, StyleId, TableDef, TableId,
    };

    fn doc_with(lines: &[&str]) -> Document {
        let mut builder = Document::builder();
        for line in lines {
            builder.push(Paragraph::with_text(*line));
        }
        builder.build()
    }

    fn ids(doc: &Document) -> Vec<BlockId> {
        doc.blocks().iter().map(|block| block.id).collect()
    }

    fn bold() -> RunProps {
        RunProps {
            bold: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn typing_records_undoable_steps() {
        let mut doc = Document::new();
        let mut history = History::default();
        let start = doc.start();
        let (end, tx) = doc
            .edit(Origin::User, |tx| tx.insert_text(start, "你好"))
            .unwrap();
        assert_eq!(end.offset, 6);
        assert_eq!(doc.plain_text(), "你好");
        history.record(tx);

        history.undo(&mut doc).unwrap();
        assert_eq!(doc.plain_text(), "");
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.plain_text(), "你好");
    }

    #[test]
    fn delete_across_blocks_joins_them_and_undo_restores_them() {
        let mut doc = doc_with(&["first", "second", "third"]);
        let before = doc.clone();
        let [a, _, c] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(c, 2), Position::new(a, 3));
        let (at, tx) = doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        assert_eq!(at, Position::new(a, 3));
        assert_eq!(doc.plain_text(), "firird");
        assert_eq!(ids(&doc), vec![a]);

        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn split_at_end_of_heading_starts_body_text() {
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("Title").with_style(StyleId::heading(1)));
        let mut doc = builder.build();
        let end = doc.end();
        let (next, _) = doc.edit(Origin::User, |tx| tx.split_block(end)).unwrap();
        let new = doc.paragraph(next.block).unwrap();
        assert_eq!(new.style, StyleId::NORMAL);
        assert!(new.is_empty());

        let first = doc.start().block;
        let middle = Position::new(first, 2);
        let (next, _) = doc.edit(Origin::User, |tx| tx.split_block(middle)).unwrap();
        assert_eq!(doc.paragraph(first).unwrap().text(), "Ti");
        let tail = doc.paragraph(next.block).unwrap();
        assert_eq!(tail.text(), "tle");
        assert_eq!(tail.style, StyleId::heading(1));
    }

    #[test]
    fn format_across_blocks() {
        let mut doc = doc_with(&["abc", "def"]);
        let [a, b] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(a, 1), Position::new(b, 2));
        doc.edit(Origin::User, |tx| {
            tx.format_text(range, |props| props.bold = Some(true))
        })
        .unwrap();
        assert_eq!(
            doc.paragraph(a).unwrap().runs,
            vec![Run::new("a"), Run::styled("bc", bold())]
        );
        assert_eq!(
            doc.paragraph(b).unwrap().runs,
            vec![Run::styled("de", bold()), Run::new("f")]
        );

        let (_, noop) = doc
            .edit(Origin::User, |tx| {
                tx.format_text(range, |props| props.bold = Some(true))
            })
            .unwrap();
        assert!(noop.is_empty());
    }

    #[test]
    fn failed_edit_rolls_back() {
        let mut doc = doc_with(&["keep"]);
        let before = doc.clone();
        let start = doc.start();
        let result = doc.edit(Origin::Ai, |tx| {
            tx.insert_text(start, "changed ")?;
            tx.split_block(start)?;
            tx.set_paragraph_style(start.block, StyleId::new("Missing"))
        });
        assert_eq!(
            result.unwrap_err(),
            EditError::UnknownStyle(StyleId::new("Missing"))
        );
        assert_eq!(doc, before);
    }

    #[test]
    fn rejects_positions_inside_a_character() {
        let mut doc = doc_with(&["中"]);
        let block = doc.start().block;
        let error = doc
            .edit(Origin::User, |tx| {
                tx.insert_text(Position::new(block, 1), "x")
            })
            .unwrap_err();
        assert_eq!(error, EditError::InvalidPosition { block, offset: 1 });
        let missing = BlockId(999);
        let error = doc
            .edit(Origin::User, |tx| {
                tx.insert_text(Position::new(missing, 0), "x")
            })
            .unwrap_err();
        assert_eq!(error, EditError::BlockNotFound(missing));
    }

    #[test]
    fn paste_fragment_into_the_middle_of_a_paragraph() {
        let mut doc = doc_with(&["HeadTail"]);
        let block = doc.start().block;
        let fragment = vec![
            Paragraph::with_text("1"),
            Paragraph::with_text("2").with_style(StyleId::QUOTE),
            Paragraph::with_text("3"),
        ];
        let (end, _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_fragment(Position::new(block, 4), fragment)
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "Head1\n2\n3Tail");
        assert_eq!(end.offset, 1);
        assert_eq!(doc.paragraph(end.block).unwrap().text(), "3Tail");
        assert_eq!(doc.blocks()[0].id, block);
        assert_eq!(
            doc.blocks()[1].as_paragraph().unwrap().style,
            StyleId::QUOTE
        );

        let (end, _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_fragment(Position::new(block, 0), vec![Paragraph::with_text(">")])
            })
            .unwrap();
        assert_eq!(end, Position::new(block, 1));
        assert_eq!(doc.paragraph(block).unwrap().text(), ">Head1");
    }

    #[test]
    fn copy_fragment_round_trips_through_paste() {
        let mut doc = doc_with(&["one", "two", "three"]);
        let [a, _, c] = ids(&doc)[..] else { panic!() };
        let range = Range::new(Position::new(a, 1), Position::new(c, 2));
        let fragment = doc.copy_fragment(range).unwrap();
        let texts: Vec<String> = fragment.iter().map(Paragraph::text).collect();
        assert_eq!(texts, ["ne", "two", "th"]);

        let end = doc.end();
        doc.edit(Origin::User, |tx| tx.insert_fragment(end, fragment))
            .unwrap();
        assert_eq!(doc.plain_text(), "one\ntwo\nthreene\ntwo\nth");
    }

    #[test]
    fn insert_and_remove_blocks() {
        let mut doc = doc_with(&["only"]);
        let first = doc.start().block;
        let (new_ids, _) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_paragraphs(
                    Some(first),
                    vec![Paragraph::with_text("a"), Paragraph::with_text("b")],
                )
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "only\na\nb");
        doc.edit(Origin::Mcp, |tx| {
            tx.remove_block(first)?;
            tx.remove_block(new_ids[0])
        })
        .unwrap();
        assert_eq!(doc.plain_text(), "b");
        let error = doc
            .edit(Origin::Mcp, |tx| tx.remove_block(new_ids[1]))
            .unwrap_err();
        assert_eq!(error, EditError::LastBlock);
    }

    #[test]
    fn lists_must_be_defined_before_use() {
        let mut doc = doc_with(&["item"]);
        let block = doc.start().block;
        let missing = ListRef {
            list: ListId(5),
            level: 0,
        };
        assert_eq!(
            doc.edit(Origin::User, |tx| tx.set_list(block, Some(missing)))
                .unwrap_err(),
            EditError::UnknownList(ListId(5))
        );
        let (list, _) = doc
            .edit(Origin::User, |tx| {
                let list = tx.define_list(ListDef::ordered(1))?;
                tx.set_list(block, Some(ListRef { list, level: 1 }))?;
                Ok(list)
            })
            .unwrap();
        assert_eq!(doc.list(list).unwrap().kind, ListKind::Ordered);
        assert_eq!(doc.paragraph(block).unwrap().list.unwrap().level, 1);
    }

    #[test]
    fn stale_transactions_are_rejected_whole() {
        let mut doc = doc_with(&["abc"]);
        let start = doc.start();
        let (_, first) = doc
            .edit(Origin::User, |tx| tx.insert_text(start, "x"))
            .unwrap();
        doc.edit(Origin::User, |tx| tx.insert_text(start, "y"))
            .unwrap();
        let snapshot = doc.clone();
        assert_eq!(doc.apply(&first.inverted()), Err(EditError::Mismatch));
        assert_eq!(doc, snapshot);
    }

    #[test]
    fn document_settings_are_undoable() {
        let mut doc = Document::new();
        let before = doc.clone();
        let (_, tx) = doc
            .edit(Origin::User, |tx| {
                tx.set_page(PageSetup::letter())?;
                tx.set_meta(Metadata {
                    title: Some("Report".into()),
                    ..Default::default()
                })?;
                let mut style = Style::paragraph(StyleId::new("Note"), "Note");
                style.run.italic = Some(true);
                tx.set_style(style)
            })
            .unwrap();
        assert_eq!(*doc.page(), PageSetup::letter());
        assert!(doc.styles().contains(&StyleId::new("Note")));
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn style_kind_cannot_change() {
        let mut doc = Document::new();
        let error = doc
            .edit(Origin::User, |tx| {
                tx.set_style(Style::character(StyleId::NORMAL, "Normal"))
            })
            .unwrap_err();
        assert!(matches!(error, EditError::WrongStyleKind { .. }));
    }

    #[test]
    fn written_blocks_lists_each_block_once() {
        let mut doc = doc_with(&["a"]);
        let start = doc.start();
        let (next, tx) = doc
            .edit(Origin::Ai, |tx| {
                let at = tx.insert_text(start, "b")?;
                let next = tx.split_block(at)?;
                tx.insert_text(next, "c")?;
                Ok(next)
            })
            .unwrap();
        assert_eq!(tx.origin, Origin::Ai);
        assert_eq!(tx.written_blocks(), vec![start.block, next.block]);
    }

    #[test]
    fn mapped_position_follows_its_text() {
        let mut doc = doc_with(&["你好世界", "second"]);
        let first = doc.blocks()[0].id;
        let cursor = Position::new(first, "你好".len());

        // Text inserted before the cursor shifts it; text after leaves it.
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_text(Position::new(first, 0), "说：")?;
                tx.insert_text(Position::new(first, "说：你好世界".len()), "！")
            })
            .unwrap();
        assert_eq!(
            tx.map_position(&doc, cursor),
            Position::new(first, "说：你好".len())
        );

        // Paragraphs inserted above leave the cursor in its paragraph.
        let cursor = Position::new(first, 3);
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| {
                tx.insert_paragraphs(None, vec![Paragraph::with_text("above")])
            })
            .unwrap();
        assert_eq!(tx.map_position(&doc, cursor), cursor);
    }

    #[test]
    fn mapped_position_inside_replaced_text_moves_to_its_end() {
        let mut doc = doc_with(&["one two three"]);
        let id = doc.blocks()[0].id;
        let (_, tx) = doc
            .edit(Origin::Ai, |tx| {
                tx.update_paragraph(id, |paragraph| {
                    paragraph.delete(4..7);
                    paragraph.insert(4, "2", RunProps::default());
                })
            })
            .unwrap();
        assert_eq!(doc.plain_text(), "one 2 three");
        assert_eq!(
            tx.map_position(&doc, Position::new(id, 5)),
            Position::new(id, 5)
        );
        assert_eq!(
            tx.map_position(&doc, Position::new(id, 9)),
            Position::new(id, 7)
        );
    }

    #[test]
    fn mapped_position_in_a_removed_paragraph_moves_to_the_next() {
        let mut doc = doc_with(&["a", "b", "c"]);
        let ids = ids(&doc);
        let (_, tx) = doc.edit(Origin::Mcp, |tx| tx.remove_block(ids[1])).unwrap();
        assert_eq!(
            tx.map_position(&doc, Position::new(ids[1], 1)),
            Position::new(ids[2], 0)
        );

        let (_, tx) = doc.edit(Origin::Mcp, |tx| tx.remove_block(ids[2])).unwrap();
        assert_eq!(tx.map_position(&doc, Position::new(ids[2], 0)), doc.end());
    }

    fn table_doc() -> (Document, TableId) {
        let mut doc = doc_with(&["before", "after"]);
        let at = Position::new(ids(&doc)[0], 6);
        let ((table, _), _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_table(at, TableDef::new(2, 2, 200.0))
            })
            .unwrap();
        (doc, table)
    }

    /// The text of each paragraph with its cell as (row, column), if any.
    fn cells(doc: &Document) -> Vec<(String, Option<(LineId, LineId)>)> {
        doc.paragraphs()
            .map(|(_, p)| (p.text(), p.cell.map(|cell| (cell.row, cell.column))))
            .collect()
    }

    #[test]
    fn tables_are_inserted_between_paragraphs_and_undone() {
        let mut doc = doc_with(&["onetwo"]);
        let original = doc.clone();
        let at = Position::new(ids(&doc)[0], 3);
        let ((table, first), tx) = doc
            .edit(Origin::User, |tx| {
                tx.insert_table(at, TableDef::new(1, 2, 200.0))
            })
            .unwrap();
        assert_eq!(
            cells(&doc),
            [
                ("one".into(), None),
                (String::new(), Some((0, 0))),
                (String::new(), Some((0, 1))),
                ("two".into(), None),
            ]
        );
        assert_eq!(
            doc.paragraph(first.block).unwrap().cell.unwrap().table,
            table
        );
        let cell = doc.paragraph(first.block).unwrap();
        assert_eq!(cell.props.space_after, Some(0.0));
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, original);

        // At the end of the document, an empty paragraph follows the table.
        let mut doc = doc_with(&["end"]);
        let at = Position::new(ids(&doc)[0], 3);
        doc.edit(Origin::User, |tx| {
            tx.insert_table(at, TableDef::new(1, 1, 100.0))
        })
        .unwrap();
        assert_eq!(
            cells(&doc),
            [
                ("end".into(), None),
                (String::new(), Some((0, 0))),
                (String::new(), None)
            ]
        );
        // Not inside another table.
        let inner = Position::new(ids(&doc)[1], 0);
        assert_eq!(
            doc.edit(Origin::User, |tx| tx
                .insert_table(inner, TableDef::new(1, 1, 50.0))),
            Err(EditError::TableInTable)
        );
    }

    #[test]
    fn edits_that_would_break_a_table_are_refused() {
        let (mut doc, _) = table_doc();
        let original = doc.clone();
        let cell_ids = ids(&doc)[1..5].to_vec();
        // A cell keeps a paragraph.
        assert!(matches!(
            doc.edit(Origin::User, |tx| tx.remove_block(cell_ids[1])),
            Err(EditError::BrokenTable(_))
        ));
        // Body text cannot go between the cells.
        assert!(matches!(
            doc.edit(Origin::User, |tx| tx.insert_paragraphs(
                Some(cell_ids[0]),
                vec![Paragraph::with_text("x")]
            )),
            Err(EditError::BrokenTable(_))
        ));
        assert_eq!(doc, original);
        // Enter in a cell keeps the new paragraph in it.
        let at = Position::new(cell_ids[0], 0);
        doc.edit(Origin::User, |tx| {
            let at = tx.insert_text(at, "ab")?;
            tx.split_block(Position::new(at.block, 1))
        })
        .unwrap();
        assert_eq!(
            cells(&doc)[1..4],
            [
                ("a".into(), Some((0, 0))),
                ("b".into(), Some((0, 0))),
                (String::new(), Some((0, 1)))
            ]
        );
    }

    #[test]
    fn deleting_across_cells_empties_them_and_whole_tables_go() {
        let (mut doc, table) = table_doc();
        let blocks = ids(&doc);
        doc.edit(Origin::User, |tx| {
            for (block, text) in blocks[1..5].iter().zip(["a1", "b1", "a2", "b2"]) {
                tx.insert_text(Position::new(*block, 0), text)?;
            }
            Ok(())
        })
        .unwrap();
        let filled = doc.clone();

        // From the middle of one cell to the middle of a later one.
        let range = Range::new(Position::new(blocks[1], 1), Position::new(blocks[3], 1));
        let (at, _) = doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        assert_eq!(at, Position::new(blocks[1], 1));
        let texts: Vec<String> = cells(&doc).into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, ["before", "a", "", "2", "b2", "after"]);

        // Backspace at the start of a cell changes nothing.
        let mut doc = filled.clone();
        let range = Range::new(Position::new(blocks[1], 2), Position::new(blocks[2], 0));
        let (_, tx) = doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        assert!(tx.is_empty());

        // From text before the table into a cell: the cells before the end
        // are emptied, the table stays.
        let mut doc = filled.clone();
        let range = Range::new(Position::new(blocks[0], 3), Position::new(blocks[2], 1));
        doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        let texts: Vec<String> = cells(&doc).into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, ["bef", "", "1", "a2", "b2", "after"]);

        // Over the whole table and beyond it: the table goes, and the text
        // around it joins.
        let mut doc = filled.clone();
        let range = Range::new(Position::new(blocks[0], 3), Position::new(blocks[5], 2));
        let (_, tx) = doc.edit(Origin::User, |tx| tx.delete(range)).unwrap();
        assert_eq!(cells(&doc), [("befter".into(), None)]);
        assert!(doc.table(table).is_none());
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, filled);
    }

    #[test]
    fn rows_and_columns_are_added_and_removed() {
        let (mut doc, table) = table_doc();
        let original = doc.clone();
        let (rows, tx) = doc
            .edit(Origin::User, |tx| tx.insert_rows(table, 1, 1))
            .unwrap();
        assert_eq!(rows, [2]);
        let grid: Vec<Option<(LineId, LineId)>> = cells(&doc).into_iter().map(|(_, c)| c).collect();
        assert_eq!(
            grid,
            [
                None,
                Some((0, 0)),
                Some((0, 1)),
                Some((2, 0)),
                Some((2, 1)),
                Some((1, 0)),
                Some((1, 1)),
                None
            ]
        );
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, original);

        doc.edit(Origin::User, |tx| tx.insert_columns(table, 2, 1))
            .unwrap();
        let def = doc.table(table).unwrap();
        assert_eq!(def.columns.len(), 3);
        assert!((def.width() - 200.0).abs() < 0.01);
        let grid: Vec<Option<(LineId, LineId)>> = cells(&doc).into_iter().map(|(_, c)| c).collect();
        assert_eq!(
            grid[1..7],
            [
                Some((0, 0)),
                Some((0, 1)),
                Some((0, 2)),
                Some((1, 0)),
                Some((1, 1)),
                Some((1, 2))
            ]
        );

        doc.edit(Origin::User, |tx| {
            tx.remove_columns(table, &[0])?;
            tx.remove_rows(table, &[1])
        })
        .unwrap();
        let grid: Vec<Option<(LineId, LineId)>> = cells(&doc).into_iter().map(|(_, c)| c).collect();
        assert_eq!(grid, [None, Some((0, 1)), Some((0, 2)), None]);

        // Removing the last row removes the table.
        doc.edit(Origin::User, |tx| tx.remove_rows(table, &[0]))
            .unwrap();
        assert!(doc.table(table).is_none());
        assert_eq!(
            cells(&doc),
            [("before".into(), None), ("after".into(), None)]
        );
    }

    #[test]
    fn cells_are_merged_with_their_text_and_split_again() {
        let mut doc = doc_with(&["before", "after"]);
        let at = Position::new(ids(&doc)[0], 6);
        let ((table, _), _) = doc
            .edit(Origin::User, |tx| {
                tx.insert_table(at, TableDef::new(2, 3, 300.0))
            })
            .unwrap();
        let blocks = ids(&doc);
        doc.edit(Origin::User, |tx| {
            for (block, text) in blocks[1..7].iter().zip(["a", "b", "", "d", "e", "f"]) {
                tx.insert_text(Position::new(*block, 0), text)?;
            }
            Ok(())
        })
        .unwrap();
        let filled = doc.clone();

        // Merging the top left two by two: their text joins the first cell.
        let (anchor, tx) = doc
            .edit(Origin::User, |tx| tx.merge_cells(table, 0..2, 0..2))
            .unwrap();
        assert_eq!((anchor.row, anchor.column), (0, 0));
        assert_eq!(
            cells(&doc),
            [
                ("before".into(), None),
                ("a".into(), Some((0, 0))),
                ("b".into(), Some((0, 0))),
                ("d".into(), Some((0, 0))),
                ("e".into(), Some((0, 0))),
                (String::new(), Some((0, 2))),
                ("f".into(), Some((1, 2))),
                ("after".into(), None),
            ]
        );
        // The merged paragraphs keep their ids.
        assert_eq!(
            ids(&doc)[1..5],
            [blocks[1], blocks[2], blocks[4], blocks[5]]
        );
        doc.apply(&tx.inverted()).unwrap();
        assert_eq!(doc, filled);
        doc.apply(&tx).unwrap();

        // A row inserted through the merged cell makes it taller; deleting
        // a column narrows it.
        doc.edit(Origin::User, |tx| tx.insert_rows(table, 1, 1))
            .unwrap();
        assert_eq!(doc.table(table).unwrap().areas(), [(0..3, 0..2)]);
        doc.edit(Origin::User, |tx| tx.remove_columns(table, &[1]))
            .unwrap();
        assert_eq!(doc.table(table).unwrap().areas(), [(0..3, 0..1)]);

        // Splitting gives the covered cells empty paragraphs.
        doc.edit(Origin::User, |tx| tx.split_cell(table, 1, 0))
            .unwrap();
        let grid: Vec<Option<(LineId, LineId)>> = cells(&doc).into_iter().map(|(_, c)| c).collect();
        assert_eq!(
            grid,
            [
                None,
                Some((0, 0)),
                Some((0, 0)),
                Some((0, 0)),
                Some((0, 0)),
                Some((0, 2)),
                Some((2, 0)),
                Some((2, 2)),
                Some((1, 0)),
                Some((1, 2)),
                None
            ]
        );
        assert!(doc.table(table).unwrap().merges.is_empty());
    }

    #[test]
    fn pasted_paragraphs_go_into_the_cell() {
        let (mut doc, _) = table_doc();
        let cell = ids(&doc)[1];
        let fragment = vec![Paragraph::with_text("x"), Paragraph::with_text("y")];
        doc.edit(Origin::User, |tx| {
            tx.insert_fragment(Position::new(cell, 0), fragment)
        })
        .unwrap();
        assert_eq!(
            cells(&doc)[1..3],
            [("x".into(), Some((0, 0))), ("y".into(), Some((0, 0)))]
        );
    }

    #[test]
    fn images_are_inserted_typed_around_and_undone() {
        let mut doc = doc_with(&["前后"]);
        let id = doc.blocks()[0].id;
        let data = ImageData::from_bytes(crate::image::tests::tiny_png()).unwrap();
        let before = doc.clone();
        let mut history = History::default();
        let (image, tx) = doc
            .edit(Origin::Mcp, |tx| {
                let image = tx.add_image(data.clone())?;
                let shown = InlineImage {
                    placement: None,
                    image,
                    width: 30.0,
                    height: 20.0,
                };
                tx.insert_image(Position::new(id, "前".len()), shown)?;
                Ok(image)
            })
            .unwrap();
        history.record(tx);
        let paragraph = doc.paragraph(id).unwrap();
        assert_eq!(paragraph.text(), format!("前{IMAGE_CHAR}后"));
        assert_eq!(
            paragraph.images().collect::<Vec<_>>(),
            vec![(
                "前".len(),
                InlineImage {
                    placement: None,
                    image,
                    width: 30.0,
                    height: 20.0
                }
            )]
        );
        assert_eq!(
            doc.referenced_images().into_iter().collect::<Vec<_>>(),
            [image]
        );

        // Text typed after an image does not become one.
        let after = Position::new(id, "前".len() + IMAGE_CHAR.len_utf8());
        doc.edit(Origin::User, |tx| tx.insert_text(after, "中"))
            .unwrap();
        let paragraph = doc.paragraph(id).unwrap();
        assert_eq!(paragraph.images().count(), 1);
        assert_eq!(paragraph.text(), format!("前{IMAGE_CHAR}中后"));

        // A paragraph showing a picture the document lacks is refused.
        let missing = Paragraph::new().with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(InlineImage {
                    placement: None,
                    image: ImageId(99),
                    width: 1.0,
                    height: 1.0,
                })),
                ..Default::default()
            },
        ));
        let error = doc
            .edit(Origin::Mcp, |tx| tx.insert_paragraphs(None, vec![missing]))
            .unwrap_err();
        assert_eq!(error, EditError::UnknownImage(ImageId(99)));

        let mut doc = before.clone();
        let (_, tx) = doc
            .edit(Origin::Mcp, |tx| tx.add_image(data.clone()))
            .unwrap();
        let mut history = History::default();
        history.record(tx);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn text_given_an_image_keeps_it_only_on_image_characters() {
        let image = InlineImage {
            placement: None,
            image: ImageId(1),
            width: 1.0,
            height: 1.0,
        };
        let mut paragraph = Paragraph::new();
        paragraph.push(Run::styled(
            format!("a{IMAGE_CHAR}b"),
            RunProps {
                image: Some(Box::new(image)),
                bold: Some(true),
                ..Default::default()
            },
        ));
        let shown: Vec<(String, bool)> = paragraph
            .runs
            .iter()
            .map(|run| (run.text.clone(), run.props.image.is_some()))
            .collect();
        assert_eq!(
            shown,
            [
                ("a".to_owned(), false),
                (IMAGE_CHAR.to_string(), true),
                ("b".to_owned(), false)
            ]
        );
        assert!(
            paragraph
                .runs
                .iter()
                .all(|run| run.props.bold == Some(true))
        );
    }
}
