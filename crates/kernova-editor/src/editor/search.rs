//! Finding and replacing text.

use super::{EditKind, Editor, Selection, navigation::next_grapheme};
use gpui_kit::{Context, Window};
use kernova_document::{EditError, Position, Range, Tx};
use std::rc::Rc;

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
    pub(super) matches: Rc<Vec<Range>>,
}

impl Editor {
    /// Highlights where `query` occurs, as a find bar sets it; an empty
    /// query ends the search. Matches follow the document as it changes.
    pub fn set_search(&mut self, query: &str, case_sensitive: bool, cx: &mut Context<Self>) {
        self.search = (!query.is_empty()).then(|| Search {
            query: query.to_owned(),
            case_sensitive,
            matches: Rc::default(),
        });
        self.find_matches();
        cx.notify();
    }

    /// Looks for the search's text again.
    pub(super) fn find_matches(&mut self) {
        if let Some(search) = &mut self.search {
            search.matches = Rc::new(self.doc.find(&search.query, search.case_sensitive));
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
            matches
                .iter()
                .find(|found| match order(found) {
                    Some(std::cmp::Ordering::Greater) => true,
                    Some(std::cmp::Ordering::Equal) => collapsed,
                    _ => false,
                })
                .unwrap_or(&matches[0])
        } else {
            matches
                .iter()
                .rev()
                .find(|found| order(found) == Some(std::cmp::Ordering::Less))
                .unwrap_or(&matches[matches.len() - 1])
        };
        self.goal_x = None;
        self.select(Selection::from_range(*target), window, cx);
        true
    }

    /// Replaces the selected match and selects the next one, or, if the
    /// selection is no match, selects the next match. Returns whether text
    /// was replaced. The replacement takes the formatting of the first
    /// character it replaces.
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
        self.edit(EditKind::Other, window, cx, |tx, _| {
            let end = replace_range(tx, found, &replacement)?;
            Ok(Selection::collapsed(end))
        });
        self.step_match(true, window, cx);
        true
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
    tx.insert_text_with(at, replacement, props)
}
