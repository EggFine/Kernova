//! Edits of tables.

use super::{Tx, block_before, cell_of};
use crate::step::{Lines, Part, Setting, Step};
use crate::{
    Attribute, Block, BlockContent, BlockId, CellRef, ColumnAttribute, Document, EditError, LineId,
    LineSpacing, MAX_TABLE_SIZE, Paragraph, ParagraphAttribute, ParagraphProps, Position, Rare,
    RowAttribute, Stamp, TableAttribute, TableDef, TableId, TrackedRow, View,
};
use std::collections::{BTreeSet, HashMap, HashSet};

/// What is tracked of a row that someone puts in.
fn row_put_in(by: Option<&Stamp>) -> Rare<TrackedRow> {
    Rare::new(TrackedRow {
        inserted: by.cloned().map(Into::into),
        deleted: None,
    })
}

impl Tx<'_> {
    /// Adds a table's grid, for paragraphs to fill, and returns its id. The
    /// edit fails unless it gives every cell a paragraph.
    pub fn add_table(&mut self, table: TableDef) -> Result<TableId, EditError> {
        self.put_table(table, self.author.clone())
    }

    /// Adds a table's grid whose rows are marked as put in by someone.
    fn put_table(&mut self, mut table: TableDef, by: Option<Stamp>) -> Result<TableId, EditError> {
        let id = self.doc.alloc_table_id();
        if !table.is_valid() {
            return Err(EditError::BrokenTable(id));
        }
        table.sort_merges();
        for row in &mut table.rows {
            row.tracked = row_put_in(by.as_ref());
        }
        self.push(Step::Add(Box::new(Part::Table(id, table))))?;
        Ok(id)
    }

    /// Changes a table's grid as a whole, such as its column widths or
    /// heading rows. Its rows and columns must stay those its paragraphs
    /// name.
    pub fn update_table(
        &mut self,
        id: TableId,
        f: impl FnOnce(&mut TableDef),
    ) -> Result<(), EditError> {
        let mut table = self.grid(id)?;
        f(&mut table);
        self.change_grid(id, table)
    }

    /// Inserts a table with `table`'s grid and an empty paragraph in each
    /// cell at `at`, and returns its id and the start of its first cell.
    ///
    /// At the start of a paragraph the table goes before it, at the end after
    /// it, and in the middle the paragraph is split around it. A table at the
    /// end of the document is followed by an empty paragraph, so there is
    /// somewhere to write after it.
    pub fn insert_table(
        &mut self,
        at: Position,
        table: TableDef,
    ) -> Result<(TableId, Position), EditError> {
        let (index, paragraph) = self.doc.checked(at)?;
        if paragraph.cell.is_some() {
            return Err(EditError::TableInTable);
        }
        let len = paragraph.len();
        // What was taken out does not count, so this may be one with the
        // paragraphs next to it.
        let mut first = at.block;
        while let Some(before) = self.doc.before_shown(first, View::Final)
            && self.doc.runs_on(before, View::Final)
        {
            first = before;
        }
        let ids = self.one_with(first);
        let here = ids.iter().position(|id| *id == at.block).unwrap_or(0);
        let is_nothing = |ids: &[BlockId], range: std::ops::Range<usize>| {
            let mut others = ids.iter().filter_map(|id| self.doc.paragraph(*id));
            others.all(|paragraph| paragraph.shows_nothing(View::Final))
                && paragraph.shows_nothing_in(range, View::Final)
        };
        let is_start = is_nothing(&ids[..here], 0..at.offset);
        let is_end = is_nothing(&ids[here + 1..], at.offset..len);
        let index = self.doc.place_of(first).unwrap_or(index);
        let before = block_before(self.doc.all_blocks(), index);
        let last = ids[ids.len() - 1];
        let id = self.put_table(table, self.tracks(Some(at.block)))?;
        let after = match (is_start, is_end) {
            (true, _) => before,
            (_, true) => Some(last),
            _ => {
                self.split_block(at)?;
                Some(at.block)
            }
        };
        let cells: Vec<CellRef> = self.grid(id)?.cells(id).collect();
        let blocks: Vec<Block> = cells
            .into_iter()
            .map(|cell| self.new_block(BlockContent::Paragraph(cell_paragraph(cell, None))))
            .collect();
        let first = Position::new(blocks[0].id, 0);
        let index = after
            .and_then(|id| self.doc.place_of(id))
            .map_or(0, |index| index + 1);
        let next = self.doc.all_blocks().get(index);
        let ends = next.is_none_or(|block| block.is_boundary() || cell_of(block).is_some());
        let last = blocks[blocks.len() - 1].id;
        self.insert_blocks(after, blocks)?;
        if ends {
            self.end_after_table(last)?;
        }
        Ok((id, first))
    }

    /// Inserts `count` empty rows into a table before the row at `index`, or
    /// after the last row when `index` is the number of rows, and returns
    /// their ids. Their cells take the paragraph formatting of the row
    /// above, or of the first row. A merged cell they go through grows.
    pub fn insert_rows(
        &mut self,
        id: TableId,
        index: usize,
        count: usize,
    ) -> Result<Vec<LineId>, EditError> {
        let old = self.grid(id)?;
        if index > old.rows.len() || old.rows.len() + count > MAX_TABLE_SIZE {
            return Err(EditError::BrokenTable(id));
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let template = old.rows[index.saturating_sub(1).min(old.rows.len() - 1)].id;
        let ids = self.doc.alloc_row_ids(id, count);
        let mut grid = old.with_rows_inserted(index, &ids);
        let place = self.table_range(id)?.start;
        let by = self.tracks(Some(self.doc.all_blocks()[place].id));
        for row in &mut grid.rows[index..index + count] {
            row.tracked = row_put_in(by.as_ref());
        }
        self.rebuild_table(id, grid, |doc, cell| {
            let like = CellRef {
                row: template,
                ..cell
            };
            cell_paragraph(cell, like_paragraph(doc, &old, like).as_ref())
        })?;
        Ok(ids)
    }

    /// Removes rows of a table with their text. Removing every row removes
    /// the table.
    pub fn remove_rows(&mut self, id: TableId, rows: &[LineId]) -> Result<(), EditError> {
        let old = self.grid(id)?;
        if rows.iter().any(|row| old.row_index(*row).is_none()) {
            return Err(EditError::BrokenTable(id));
        }
        let place = self.table_range(id)?.start;
        if let Some(by) = self.tracks(Some(self.doc.all_blocks()[place].id)) {
            return self.track_rows_out(id, rows, &by);
        }
        if old.rows.iter().all(|row| rows.contains(&row.id)) {
            return self.remove_table(id).map(|_| ());
        }
        let grid = old.with_rows_removed(rows);
        self.rebuild_table(id, grid, |_, cell| cell_paragraph(cell, None))
    }

    /// Inserts `count` empty columns into a table before the column at
    /// `index`, or after the last when `index` is the number of columns, and
    /// returns their ids. The table keeps its width: the columns share it.
    pub fn insert_columns(
        &mut self,
        id: TableId,
        index: usize,
        count: usize,
    ) -> Result<Vec<LineId>, EditError> {
        let old = self.grid(id)?;
        if index > old.columns.len() || old.columns.len() + count > MAX_TABLE_SIZE {
            return Err(EditError::BrokenTable(id));
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let template = old.columns[index.saturating_sub(1).min(old.columns.len() - 1)].id;
        let ids = self.doc.alloc_column_ids(id, count);
        let width = old.width();
        let added = width / old.columns.len() as f32;
        let mut grid = old.with_columns_inserted(index, &ids, added);
        let shrink = width / grid.width();
        for column in &mut grid.columns {
            column.width *= shrink;
        }
        self.rebuild_table(id, grid, |doc, cell| {
            let like = CellRef {
                column: template,
                ..cell
            };
            cell_paragraph(cell, like_paragraph(doc, &old, like).as_ref())
        })?;
        Ok(ids)
    }

    /// Removes columns of a table with their text. The other columns keep
    /// their widths. Removing every column removes the table.
    pub fn remove_columns(&mut self, id: TableId, columns: &[LineId]) -> Result<(), EditError> {
        let old = self.grid(id)?;
        if columns
            .iter()
            .any(|column| old.column_index(*column).is_none())
        {
            return Err(EditError::BrokenTable(id));
        }
        if old
            .columns
            .iter()
            .all(|column| columns.contains(&column.id))
        {
            return self.remove_table(id).map(|_| ());
        }
        let grid = old.with_columns_removed(columns);
        self.rebuild_table(id, grid, |_, cell| cell_paragraph(cell, None))
    }

    /// Merges the cells of an area of a table, given as ranges of row and
    /// column indices, into one, and returns it. The area grows to take in
    /// whole the merged cells it touches. The text of the cells goes into
    /// the merged cell, one after the other.
    pub fn merge_cells(
        &mut self,
        id: TableId,
        rows: std::ops::Range<usize>,
        columns: std::ops::Range<usize>,
    ) -> Result<CellRef, EditError> {
        let old = self.grid(id)?;
        let fits = rows.start < rows.end
            && columns.start < columns.end
            && rows.end <= old.rows.len()
            && columns.end <= old.columns.len();
        if !fits || rows.len() * columns.len() < 2 {
            return Err(EditError::BrokenTable(id));
        }
        let grid = old.with_merged(rows.clone(), columns.clone());
        let (rows, columns) = old.whole_area(rows, columns);
        let anchor = grid
            .cell_at(id, rows.start, columns.start)
            .ok_or(EditError::BrokenTable(id))?;
        self.rebuild_table(id, grid, |_, cell| cell_paragraph(cell, None))?;
        Ok(anchor)
    }

    /// Splits the merged cell at a row and column index back into its cells,
    /// which start empty, with the merged cell's paragraph formatting.
    pub fn split_cell(&mut self, id: TableId, row: usize, column: usize) -> Result<(), EditError> {
        let old = self.grid(id)?;
        let (rows, columns) = old.area_at(row, column);
        if rows.len() * columns.len() < 2 {
            return Ok(());
        }
        let anchor = old
            .cell_at(id, rows.start, columns.start)
            .ok_or(EditError::BrokenTable(id))?;
        let grid = old.with_split(row, column);
        self.rebuild_table(id, grid, |doc, cell| {
            cell_paragraph(cell, like_paragraph(doc, &old, anchor).as_ref())
        })
    }

    /// A table's grid.
    fn grid(&self, id: TableId) -> Result<TableDef, EditError> {
        self.doc
            .table(id)
            .cloned()
            .ok_or(EditError::UnknownTable(id))
    }

    /// Changes a table's grid into another, recording what differs: rows and
    /// columns that went or came, settings, and merged cells.
    fn change_grid(&mut self, id: TableId, mut new: TableDef) -> Result<(), EditError> {
        let old = self.grid(id)?;
        if new == old {
            return Ok(());
        }
        if !new.is_valid() {
            return Err(EditError::BrokenTable(id));
        }
        new.sort_merges();
        let ids = |table: &TableDef| -> (Vec<LineId>, Vec<LineId>) {
            (
                table.rows.iter().map(|row| row.id).collect(),
                table.columns.iter().map(|column| column.id).collect(),
            )
        };
        let ((old_rows, old_columns), (new_rows, new_columns)) = (ids(&old), ids(&new));
        if !in_same_order(&old_rows, &new_rows) || !in_same_order(&old_columns, &new_columns) {
            return self.replace_grid(id, new);
        }

        // Merged cells that change let go of their rows and columns before
        // those go, and take new ones once they are there.
        let (reaches, new_reaches) = (old.reaches(), new.reaches());
        let was: HashMap<_, _> = reaches.iter().copied().collect();
        let becomes: HashMap<_, _> = new_reaches.iter().copied().collect();
        let mut later = Vec::new();
        for (cell, reach) in reaches {
            let next = becomes.get(&cell).copied();
            if next == Some(reach) {
                continue;
            }
            let fits = |(row, column): &(LineId, LineId)| {
                old_rows.contains(row) && old_columns.contains(column)
            };
            let now = next.filter(fits);
            let change = crate::Change::new(Some(reach), now);
            self.push(Step::Set(Setting::Merge(id, cell, change)))?;
            if now != next {
                later.push((cell, next));
            }
        }
        for lines in [
            removed_rows(&old, &new_rows),
            removed_columns(&old, &new_columns),
        ] {
            for (after, lines) in lines {
                self.push(Step::DeleteLines {
                    table: id,
                    after,
                    lines,
                })?;
            }
        }
        for lines in [
            removed_rows(&new, &old_rows),
            removed_columns(&new, &old_columns),
        ] {
            for (after, lines) in lines {
                self.push(Step::InsertLines {
                    table: id,
                    after,
                    lines,
                })?;
            }
        }
        let added = new_reaches
            .into_iter()
            .filter(|(cell, _)| !was.contains_key(cell));
        later.extend(added.map(|(cell, reach)| (cell, Some(reach))));
        for (cell, reach) in later {
            let change = crate::Change::new(None, reach);
            self.push(Step::Set(Setting::Merge(id, cell, change)))?;
        }

        self.set_all(TableAttribute::changes(&old, &new), |change| {
            Setting::Table(id, change)
        })?;
        for row in &old.rows {
            if let Some(new) = new.rows.iter().find(|new| new.id == row.id) {
                self.set_all(RowAttribute::changes(row, new), |change| {
                    Setting::Row(id, row.id, change)
                })?;
            }
        }
        for column in &old.columns {
            if let Some(new) = new.columns.iter().find(|new| new.id == column.id) {
                self.set_all(ColumnAttribute::changes(column, new), |change| {
                    Setting::Column(id, column.id, change)
                })?;
            }
        }
        match self.doc.table(id) == Some(&new) {
            true => Ok(()),
            false => self.replace_grid(id, new),
        }
    }

    /// Puts a grid in place of a table's, whatever differs.
    fn replace_grid(&mut self, id: TableId, new: TableDef) -> Result<(), EditError> {
        let old = self.grid(id)?;
        self.push(Step::Remove(Box::new(Part::Table(id, old))))?;
        self.push(Step::Add(Box::new(Part::Table(id, new))))
    }

    /// Gives a table a new grid and lays its paragraphs out on it: each cell
    /// keeps its paragraphs, a cell the grid covers gives its text to the
    /// merged cell over it, the paragraphs of rows and columns no longer
    /// there go, and a cell left without paragraphs gets the one `fill`
    /// makes.
    fn rebuild_table(
        &mut self,
        id: TableId,
        grid: TableDef,
        fill: impl Fn(&Document, CellRef) -> Paragraph,
    ) -> Result<(), EditError> {
        if !grid.is_valid() {
            return Err(EditError::BrokenTable(id));
        }
        let range = self.table_range(id)?;
        let mut order: Vec<CellRef> = Vec::new();
        let mut by_cell: HashMap<CellRef, Vec<Block>> = HashMap::new();
        for block in &self.doc.all_blocks()[range.clone()] {
            let Some(cell) = cell_of(block) else { continue };
            by_cell
                .entry(cell)
                .or_insert_with(|| {
                    order.push(cell);
                    Vec::new()
                })
                .push(block.clone());
        }
        // Text of covered cells goes to their merged cell, in reading order.
        let mut moved: HashMap<CellRef, Vec<Block>> = HashMap::new();
        for cell in &order {
            let Some(anchor) = grid.anchor(*cell).filter(|anchor| anchor != cell) else {
                continue;
            };
            let blocks = by_cell.remove(cell).unwrap_or_default();
            let kept = blocks
                .into_iter()
                .filter(|block| block.as_paragraph().is_some_and(|p| !p.is_empty()));
            moved
                .entry(anchor)
                .or_default()
                .extend(kept.map(|mut block| {
                    if let Some(paragraph) = block.as_paragraph_mut() {
                        paragraph.cell = Some(anchor);
                    }
                    block
                }));
        }
        let mut arranged = Vec::with_capacity(range.len());
        for cell in grid.cells(id).collect::<Vec<_>>() {
            let mut blocks = by_cell.remove(&cell).unwrap_or_default();
            let extra = moved.remove(&cell).unwrap_or_default();
            if !extra.is_empty() {
                blocks.retain(|block| block.as_paragraph().is_some_and(|p| !p.is_empty()));
                blocks.extend(extra);
            }
            if blocks.is_empty() {
                let paragraph = fill(&*self.doc, cell);
                blocks.push(self.new_block(BlockContent::Paragraph(paragraph)));
            }
            arranged.extend(blocks);
        }
        self.arrange(range, arranged)?;
        self.change_grid(id, grid)
    }

    /// Turns the blocks of a range of indices into others: those not among
    /// them go, those whose cell differs get theirs, new ones come in, and
    /// those in another order move. The text of a block that stays is the
    /// same in both.
    pub(crate) fn arrange(
        &mut self,
        range: std::ops::Range<usize>,
        blocks: Vec<Block>,
    ) -> Result<(), EditError> {
        let before = block_before(self.doc.all_blocks(), range.start);
        let old: Vec<Block> = self.doc.all_blocks()[range.clone()].to_vec();
        let kept: HashSet<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut end = range.end;
        while end > range.start {
            let mut start = end;
            while start > range.start && !kept.contains(&old[start - 1 - range.start].id) {
                start -= 1;
            }
            self.delete_blocks(start..end)?;
            end = start.saturating_sub(1).max(range.start);
        }

        let was: HashMap<BlockId, (usize, &Block)> = old
            .iter()
            .enumerate()
            .map(|(index, block)| (block.id, (index, block)))
            .collect();
        for block in &blocks {
            if let Some((_, old)) = was.get(&block.id)
                && let (Some(old), Some(new)) = (old.as_paragraph(), block.as_paragraph())
            {
                let changes = ParagraphAttribute::changes(old, new);
                self.set_all(changes, |change| Setting::Paragraph(block.id, change))?;
            }
        }

        // The most blocks that can stay where they are, in order.
        let places: Vec<usize> = blocks
            .iter()
            .filter_map(|block| Some(was.get(&block.id)?.0))
            .collect();
        let staying: HashSet<usize> = longest_rising(&places).into_iter().collect();
        let mut after = before;
        let mut added: Vec<Block> = Vec::new();
        for block in blocks {
            let id = block.id;
            let Some((place, _)) = was.get(&id) else {
                added.push(block);
                continue;
            };
            let last = added.last().map(|block| block.id);
            self.insert_blocks(after, std::mem::take(&mut added))?;
            after = last.or(after);
            if !staying.contains(place) {
                let index = self.doc.place_of(id).ok_or(EditError::BlockNotFound(id))?;
                let from = block_before(self.doc.all_blocks(), index);
                if from != after {
                    self.push(Step::MoveBlocks {
                        blocks: vec![id],
                        from,
                        to: after,
                    })?;
                }
            }
            after = Some(id);
        }
        self.insert_blocks(after, added)
    }

    /// Removes a table with its text, and returns the position where it
    /// was: the start of what followed it.
    pub fn remove_table(&mut self, id: TableId) -> Result<Position, EditError> {
        let old = self.grid(id)?;
        let range = self.table_range(id)?;
        if let Some(by) = self.tracks(Some(self.doc.all_blocks()[range.start].id)) {
            let after = self.doc.all_blocks().get(range.end).map(|block| block.id);
            let rows: Vec<LineId> = old.rows.iter().map(|row| row.id).collect();
            self.track_rows_out(id, &rows, &by)?;
            let after = after.filter(|after| self.doc.paragraph(*after).is_some());
            return Ok(after.map_or(self.doc.end(), |after| Position::new(after, 0)));
        }
        let before = block_before(self.doc.all_blocks(), range.start);
        let is_story = before.is_none_or(|id| self.doc.block(id).is_some_and(Block::is_boundary))
            && self.doc.story_end(range.start) == range.end;
        if is_story {
            let last = self
                .doc
                .all_blocks()
                .get(range.end - 1)
                .map(|block| block.id);
            let block = self.new_block(BlockContent::Paragraph(Paragraph::new()));
            self.insert_blocks(last, vec![block])?;
        }
        self.delete_blocks(range)?;
        self.push(Step::Remove(Box::new(Part::Table(id, old))))?;
        Ok(self.doc.place_after(before))
    }

    /// Deletes a range whose paragraphs are in different cells, or some in a
    /// table and some not: see [`Tx::delete`].
    pub(super) fn delete_across_cells(
        &mut self,
        start: Position,
        end: Position,
        start_index: usize,
        end_index: usize,
    ) -> Result<Position, EditError> {
        let before = block_before(self.doc.all_blocks(), start_index);
        let blocks = self.doc.all_blocks()[start_index..=end_index].to_vec();
        let last = blocks.len() - 1;
        let end_len = blocks[last].as_paragraph().map_or(0, Paragraph::len);
        // Tables covered whole by a range that reaches beyond them go.
        let mut gone = BTreeSet::new();
        let tables: BTreeSet<TableId> = blocks
            .iter()
            .filter_map(|block| Some(cell_of(block)?.table))
            .collect();
        for id in tables {
            let range = self.table_range(id)?;
            let (first, final_) = (range.start, range.end - 1);
            let from_before = first > start_index || (first == start_index && start.offset == 0);
            let to_after = final_ < end_index || (final_ == end_index && end.offset == end_len);
            let beyond = first > start_index || final_ < end_index;
            if from_before && to_after && beyond {
                gone.insert(id);
            }
        }
        // What is left falls into stretches of paragraphs in one cell, or in
        // none. Each becomes one paragraph: the text of its first paragraph
        // before the range joined with that of its last after it.
        let mut groups: Vec<(Option<CellRef>, usize, usize)> = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            let cell = cell_of(block);
            if cell.is_some_and(|cell| gone.contains(&cell.table)) {
                continue;
            }
            match groups.last_mut() {
                Some((group, _, to)) if *group == cell => *to = index,
                _ => groups.push((cell, index, index)),
            }
        }
        // Blocks of tables that go, unless they are between two paragraphs
        // of a stretch, which goes with what is between them.
        let between = |index: usize| {
            groups
                .iter()
                .any(|&(_, from, to)| from < index && index < to)
        };
        let mut index = 0;
        let mut left = Vec::new();
        while index < blocks.len() {
            let start = index;
            while index < blocks.len()
                && cell_of(&blocks[index]).is_some_and(|cell| gone.contains(&cell.table))
                && !between(index)
            {
                index += 1;
            }
            if index > start {
                left.push((blocks[start].id, index - start));
            }
            index += 1;
        }
        if groups.is_empty() {
            let last = blocks.last().map(|block| block.id);
            let block = self.new_block(BlockContent::Paragraph(Paragraph::new()));
            self.insert_blocks(last, vec![block])?;
        }
        for (id, count) in left {
            let index = self.doc.place_of(id).ok_or(EditError::BlockNotFound(id))?;
            self.delete_blocks(index..index + count)?;
        }
        let at = match groups.first() {
            Some(&(_, first, _)) => {
                Position::new(blocks[first].id, if first == 0 { start.offset } else { 0 })
            }
            None => self.doc.place_after(before),
        };
        for (_, first, final_) in groups {
            let len = blocks[final_].as_paragraph().map_or(0, Paragraph::len);
            let from = if first == 0 { start.offset } else { 0 };
            let to = if final_ == last { end.offset } else { len };
            self.delete_and_join(
                Position::new(blocks[first].id, from),
                Position::new(blocks[final_].id, to),
            )?;
        }
        for id in gone {
            let old = self.grid(id)?;
            self.push(Step::Remove(Box::new(Part::Table(id, old))))?;
        }
        Ok(at)
    }

    /// The blocks of a table's paragraphs.
    fn table_range(&self, id: TableId) -> Result<std::ops::Range<usize>, EditError> {
        self.doc.table_places(id).ok_or(EditError::BrokenTable(id))
    }
}

/// Whether the ids in both lists come in the same order in both.
fn in_same_order(a: &[LineId], b: &[LineId]) -> bool {
    let (in_a, in_b): (HashSet<_>, HashSet<_>) = (a.iter().collect(), b.iter().collect());
    a.iter()
        .filter(|id| in_b.contains(id))
        .eq(b.iter().filter(|id| in_a.contains(id)))
}

/// The rows of a table that are not among `others`, those that stand
/// together at once, with the row each stands after once those before it
/// are gone, or have come.
fn removed_rows(table: &TableDef, others: &[LineId]) -> Vec<(Option<LineId>, Lines)> {
    let lone = lone_lines(&table.rows, |row| row.id, others);
    lone.into_iter()
        .map(|(after, rows)| (after, Lines::Rows(rows)))
        .collect()
}

/// Like [`removed_rows`], for columns.
fn removed_columns(table: &TableDef, others: &[LineId]) -> Vec<(Option<LineId>, Lines)> {
    let lone = lone_lines(&table.columns, |column| column.id, others);
    lone.into_iter()
        .map(|(after, columns)| (after, Lines::Columns(columns)))
        .collect()
}

fn lone_lines<T: Clone>(
    lines: &[T],
    id: impl Fn(&T) -> LineId,
    others: &[LineId],
) -> Vec<(Option<LineId>, Vec<T>)> {
    let others: HashSet<LineId> = others.iter().copied().collect();
    let mut lone: Vec<(Option<LineId>, Vec<T>)> = Vec::new();
    let mut after = None;
    let mut goes_on = false;
    for line in lines {
        if others.contains(&id(line)) {
            after = Some(id(line));
            goes_on = false;
            continue;
        }
        match lone.last_mut() {
            Some((_, run)) if goes_on => run.push(line.clone()),
            _ => lone.push((after, vec![line.clone()])),
        }
        goes_on = true;
    }
    lone
}

/// The longest run of rising numbers that can be picked from a list in
/// order.
fn longest_rising(numbers: &[usize]) -> Vec<usize> {
    // The index of the lowest number each length of run can end with, and
    // the index of the number before each in its run.
    let mut ends: Vec<usize> = Vec::new();
    let mut previous = vec![None; numbers.len()];
    for (index, number) in numbers.iter().enumerate() {
        let len = ends.partition_point(|end| numbers[*end] < *number);
        previous[index] = len.checked_sub(1).map(|len| ends[len]);
        match ends.get_mut(len) {
            Some(end) => *end = index,
            None => ends.push(index),
        }
    }
    let mut run = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(index) = at {
        run.push(numbers[index]);
        at = previous[index];
    }
    run.reverse();
    run
}

/// The first paragraph of the cell over `cell` in `grid`, the table's grid
/// as `doc` has it, to format new cells like it.
fn like_paragraph(doc: &Document, grid: &TableDef, cell: CellRef) -> Option<Paragraph> {
    let anchor = grid.anchor(cell)?;
    let block = *doc.cell_blocks(anchor).first()?;
    doc.paragraph(block).cloned()
}

/// An empty paragraph for a new cell, formatted as `like` or, without one,
/// as table text: single-spaced with no space after.
pub(crate) fn cell_paragraph(cell: CellRef, like: Option<&Paragraph>) -> Paragraph {
    match like {
        Some(like) => Paragraph {
            style: like.style.clone(),
            props: ParagraphProps {
                page_break_before: None,
                ..like.props.clone()
            },
            list: None,
            cell: Some(cell),
            section: None,
            tracked: Default::default(),
            comments: Default::default(),
            runs: Vec::new(),
        },
        None => Paragraph {
            props: ParagraphProps {
                space_after: Some(0.0),
                line_spacing: Some(LineSpacing::Multiple(1.0)),
                ..ParagraphProps::default()
            },
            cell: Some(cell),
            ..Paragraph::new()
        },
    }
}
