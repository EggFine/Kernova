//! Finding and replacing text.

use super::{
    EditKind, Editor, Selection, input::past_deleted, navigation::next_grapheme,
    per_block::PerBlock,
};
use gpui_kit::{Context, Window};
use kernova_document::{
    Block, Changes, Document, EditError, Position, Range, Tx, View, find_in_text,
};
use std::{cmp::Ordering, rc::Rc};

/// Where the selection is among the matches of the search a find bar set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchStatus {
    /// How many matches the document has.
    pub count: usize,
    /// Which match, from 0, the selection is, if it is one.
    pub current: Option<usize>,
}

/// The text a find bar looks for and where it occurs.
pub(super) struct Search {
    pub(super) query: String,
    pub(super) case_sensitive: bool,
    /// Where the text is in each block.
    by_block: PerBlock<Vec<std::ops::Range<usize>>>,
    /// Those places one after another.
    pub(super) matches: Rc<Vec<Range>>,
}

impl Search {
    fn new(doc: &Document, query: &str, case_sensitive: bool, view: Option<View>) -> Self {
        let find = |block: &Block| find_in_block(block, query, case_sensitive, view);
        let mut search = Search {
            by_block: PerBlock::new(doc, find),
            query: query.to_owned(),
            case_sensitive,
            matches: Rc::default(),
        };
        search.line_up(doc);
        search
    }

    fn line_up(&mut self, doc: &Document) {
        let at = |block: &Block, found: &std::ops::Range<usize>| {
            Range::new(
                Position::new(block.id, found.start),
                Position::new(block.id, found.end),
            )
        };
        self.matches = Rc::new(
            (doc.blocks().iter().zip(self.by_block.iter()))
                .flat_map(|(block, places)| places.iter().map(move |found| at(block, found)))
                .collect(),
        );
    }
}

/// Where a block's text has something in it, as it shows.
fn find_in_block(
    block: &Block,
    query: &str,
    case_sensitive: bool,
    view: Option<View>,
) -> Vec<std::ops::Range<usize>> {
    let Some(paragraph) = block.as_paragraph() else {
        return Vec::new();
    };
    let Some(view) = view.filter(|_| paragraph.has_tracked()) else {
        return find_in_text(&paragraph.text(), query, case_sensitive);
    };
    let shown = paragraph.shown(view);
    let found = find_in_text(&shown.paragraph.text(), query, case_sensitive).into_iter();
    let whole = found.map(|found| {
        let pieces = shown.pieces_of(found);
        let ends = pieces.first().zip(pieces.last());
        ends.map_or(0..0, |(first, last)| first.start..last.end)
    });
    whole.collect()
}

/// Whether some of the text at a range was taken out, and is only there as a
/// tracked change.
fn has_deleted(doc: &Document, range: Range) -> bool {
    let Some(paragraph) = doc.paragraph(range.start.block) else {
        return false;
    };
    let mut start = 0;
    paragraph.runs.iter().any(|run| {
        let end = start + run.text.len();
        let is_in = start < range.end.offset && end > range.start.offset;
        start = end;
        is_in && run.props.deleted().is_some()
    })
}

impl Editor {
    /// Highlights where `query` occurs, as a find bar sets it; an empty
    /// query ends the search. Matches follow the document as it changes.
    pub fn set_search(&mut self, query: &str, case_sensitive: bool, cx: &mut Context<Self>) {
        let view = self.markup().view();
        self.search =
            (!query.is_empty()).then(|| Search::new(&self.doc, query, case_sensitive, view));
        cx.notify();
    }

    /// Looks for the search's text in a document that took the place of
    /// another.
    pub(super) fn find_matches(&mut self) {
        let view = self.markup().view();
        if let Some(search) = &mut self.search {
            *search = Search::new(&self.doc, &search.query, search.case_sensitive, view);
        }
    }

    /// Looks for the search's text again where the document changed.
    pub(super) fn follow_matches(&mut self, changes: &Changes) {
        let view = self.markup().view();
        if let Some(search) = &mut self.search {
            let (query, case_sensitive) = (&search.query, search.case_sensitive);
            search.by_block.update(&self.doc, changes, |block| {
                find_in_block(block, query, case_sensitive, view)
            });
            search.line_up(&self.doc);
        }
    }

    /// Where the selection is among the search's matches, or `None` without
    /// a search.
    pub fn search_status(&self) -> Option<SearchStatus> {
        let search = self.search.as_ref()?;
        Some(SearchStatus {
            count: search.matches.len(),
            current: self.current_match(&search.matches),
        })
    }

    /// The match the selection covers exactly.
    pub(super) fn current_match(&self, matches: &[Range]) -> Option<usize> {
        let (start, end) = self.ordered_selection();
        let selected = Range::new(start, end);
        matches.iter().position(|found| *found == selected)
    }

    /// Selects the first match after the selection, going back to the first
    /// one after the last. Returns false if nothing matches.
    pub fn select_next_match(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.step_match(true, window, cx)
    }

    /// Selects the last match before the selection, going round to the last
    /// one before the first. Returns false if nothing matches.
    pub fn select_previous_match(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.step_match(false, window, cx)
    }

    fn step_match(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return false;
        };
        if matches.is_empty() {
            return false;
        }
        let (start, _) = self.ordered_selection();
        let collapsed = self.selection.is_collapsed();
        let order = |found: &Range| self.doc.compare(found.start, start);
        let target = if forward {
            let next = matches.partition_point(|found| match order(found) {
                Some(Ordering::Less) => true,
                Some(Ordering::Equal) => !collapsed,
                _ => false,
            });
            matches.get(next).unwrap_or(&matches[0])
        } else {
            let from = matches.partition_point(|found| order(found) == Some(Ordering::Less));
            matches[..from]
                .last()
                .unwrap_or(&matches[matches.len() - 1])
        };
        self.goal_x = None;
        self.select(Selection::from_range(*target), window, cx);
        true
    }

    /// Replaces the selected match and selects the next one, or, if the
    /// selection is no match, selects the next match. Returns whether text
    /// was replaced. The replacement takes the formatting of the first
    /// character it replaces. Text that was taken out already, and is only
    /// there as a tracked change, stays as it is.
    pub fn replace_match(
        &mut self,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return false;
        };
        let Some(current) = self.current_match(&matches) else {
            self.step_match(true, window, cx);
            return false;
        };
        let found = matches[current];
        let replacement = replacement.to_owned();
        let replaced = !has_deleted(&self.doc, found)
            && self.edit(EditKind::Other, window, cx, |tx, _| {
                let end = replace_range(tx, found, &replacement)?;
                Ok(Selection::collapsed(end))
            });
        self.step_match(true, window, cx);
        replaced
    }

    /// Replaces every match, as one step to undo, and returns how many were
    /// replaced.
    pub fn replace_all_matches(
        &mut self,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let Some(matches) = self.search.as_ref().map(|search| search.matches.clone()) else {
            return 0;
        };
        let is_there = |found: &&Range| !has_deleted(&self.doc, **found);
        let matches: Vec<Range> = matches.iter().filter(is_there).copied().collect();
        if matches.is_empty() {
            return 0;
        }
        let replacement = replacement.to_owned();
        let replaced = self.edit(EditKind::Other, window, cx, |tx, _| {
            // From the end, so the offsets of earlier matches stay valid.
            let mut last_end = None;
            for found in matches.iter().rev() {
                let end = replace_range(tx, *found, &replacement)?;
                last_end.get_or_insert(end);
            }
            Ok(Selection::collapsed(last_end.unwrap_or(tx.doc().start())))
        });
        if replaced { matches.len() } else { 0 }
    }
}

/// Replaces the text of `range`, within one paragraph, keeping the
/// formatting of its first character. Returns the end of the replacement.
fn replace_range(tx: &mut Tx<'_>, range: Range, replacement: &str) -> Result<Position, EditError> {
    let paragraph = tx
        .doc()
        .paragraph(range.start.block)
        .ok_or(EditError::BlockNotFound(range.start.block))?;
    let first = next_grapheme(&paragraph.text(), range.start.offset);
    let props = paragraph.props_at(first);
    let at = tx.delete(range)?;
    tx.insert_text_with(past_deleted(tx, at), replacement, props)
}

impl Editor {
    pub fn search_results(&self) -> Rc<Vec<Range>> {
        self.search
            .as_ref()
            .map(|s| s.matches.clone())
            .unwrap_or_default()
    }
    pub fn visit_range(&mut self, range: Range, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .doc
            .paragraph(range.start.block)
            .is_none_or(|p| !p.is_char_boundary(range.start.offset))
            || self
                .doc
                .paragraph(range.end.block)
                .is_none_or(|p| !p.is_char_boundary(range.end.offset))
        {
            return;
        }
        if self.page_text.is_some() {
            self.end_page_text_edit(window, cx);
        }
        self.goal_x = None;
        self.select(Selection::from_range(range), window, cx);
    }
    pub fn merge_comparison(
        &mut self,
        plan: &kernova_document::compare::Comparison,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        let stamp = self.writer(cx);
        self.make_edit(
            kernova_document::Origin::User,
            None,
            Some(super::EditBy {
                stamp,
                always: true,
            }),
            window,
            cx,
            |tx| plan.apply(tx),
        )
    }
}
