//! The document's text for screen readers.
//!
//! While assistive technology is connected, the editor describes its text
//! as a tree of AccessKit nodes under its own node: paragraphs, headings and
//! tables with their rows and cells, and in them each line as a text run
//! with the place of every character. From those a screen reader reads by
//! character, word, line and paragraph, follows the cursor and moves it.
//!
//! The whole tree goes to the system on every frame, so it holds only the
//! pages in view, the page the cursor is on, and the pages next to those.
//! Reading on moves the cursor, which brings the next pages into it.

use super::{Editor, Selection};
use crate::layout::{DocumentLayout, LineRef, Look, Markup, PlacedLine};
use gpui_kit::accesskit::{self, Action, ActionData, Node, NodeId, Role, TextDirection};
use gpui_kit::prelude::*;
use gpui_kit::{A11ySubtreeBuilder, Bounds, Context, Div, Pixels, Point, Stateful, Window};
use kernova_document::{
    BlockId, Document, IMAGE_CHAR, LINE_BREAK, PAGE_BREAK, PageEdge, Paragraph, Position, TableId,
    TableRow, TrackedEdit, TrackedKind,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation as _;

/// The most characters a text run can hold: AccessKit numbers those that
/// start words with a `u8`.
const RUN_CHARACTERS: usize = u8::MAX as usize;

/// What stands for a picture in the text that is read out.
const PICTURE: &str = "图片";

/// The text a frame describes, which its element hands over once it has a
/// node, and which says what a screen reader's answer means.
pub(super) type SharedText = Rc<RefCell<AccessibleText>>;

/// What a node stands for. It names the node, so it stays the same as long
/// as that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Table(TableId),
    Row(TableId, usize),
    Cell(TableId, usize, usize),
    Paragraph(BlockId),
    /// Part of a line of a paragraph. Lines of more characters than a run
    /// can hold have several parts.
    Line(BlockId, usize, usize),
    /// A list item's number or bullet, before its first line.
    Marker(BlockId),
    /// What says that a tracked change starts on a line, or that it has
    /// ended, by how many there are before it.
    Change(BlockId, usize, usize),
}

/// A node before it has an id.
struct Described {
    key: Key,
    node: Node,
    children: Vec<usize>,
}

/// A text run, by the index of its node, and where its characters are.
#[derive(Debug)]
struct TextRun {
    node: usize,
    /// The offset in what shows of the paragraph that each character starts
    /// at, and where the last one ends.
    offsets: Vec<usize>,
    /// The same in the document.
    positions: Vec<Position>,
}

impl TextRun {
    fn characters(&self) -> usize {
        self.offsets.len() - 1
    }
}

/// A place in the text: the run, and how many of its characters are before.
type Place = (usize, usize);

/// The text of some pages, as a tree for screen readers.
#[derive(Default)]
pub(super) struct AccessibleText {
    nodes: Vec<Described>,
    /// The nodes that are in no other.
    top: Vec<usize>,
    /// The node of each key, while the tree is made.
    by_key: HashMap<Key, usize>,
    /// In reading order.
    runs: Vec<TextRun>,
    /// The runs of each line, but for its marker.
    lines: BTreeMap<LineRef, Range<usize>>,
    /// Runs that follow each other on a line.
    on_line: Vec<(usize, usize)>,
    /// Where the selection starts and where the cursor is.
    selection: Option<(Place, Place)>,
    /// The ids the nodes were given.
    ids: Vec<NodeId>,
}

/// How places on a page become places in the window that AccessKit counts in
/// physical pixels.
struct View {
    corner: Point<Pixels>,
    scale: f32,
}

impl View {
    fn x(&self, x: Pixels) -> f64 {
        f64::from(f32::from(self.corner.x) + f32::from(x) * self.scale)
    }

    fn y(&self, y: Pixels) -> f64 {
        f64::from(f32::from(self.corner.y) + f32::from(y) * self.scale)
    }

    fn rect(&self, bounds: Bounds<Pixels>) -> accesskit::Rect {
        accesskit::Rect {
            x0: self.x(bounds.left()),
            y0: self.y(bounds.top()),
            x1: self.x(bounds.right()),
            y1: self.y(bounds.bottom()),
        }
    }
}

impl AccessibleText {
    /// Adds a node to `parent`, or finds the one it already has.
    fn node(&mut self, key: Key, role: Role, parent: Option<usize>) -> usize {
        if let Some(&index) = self.by_key.get(&key) {
            return index;
        }
        let index = self.nodes.len();
        self.nodes.push(Described {
            key,
            node: Node::new(role),
            children: Vec::new(),
        });
        self.by_key.insert(key, index);
        match parent {
            Some(parent) => self.nodes[parent].children.push(index),
            None => self.top.push(index),
        }
        index
    }

    /// Makes a node's bounds take in `rect` too.
    fn cover(&mut self, index: usize, rect: accesskit::Rect) {
        let node = &mut self.nodes[index].node;
        let whole = node.bounds().map_or(rect, |bounds| bounds.union(rect));
        node.set_bounds(whole);
    }

    /// Adds the text of a page. Pages are added in order.
    fn add_page(&mut self, doc: &Document, layout: &DocumentLayout, page: usize, view: &View) {
        let content = &layout.pages[page];
        // Where the changes are marked they are read out; elsewhere the text
        // is as it shows.
        let marks_changes = layout.look().markup == Markup::All;
        for (index, line) in content.lines.iter().enumerate() {
            let shown = layout.shown_paragraph(line.block);
            let shown = shown.or_else(|| doc.paragraph(line.block));
            let in_row = shown.filter(|_| marks_changes);
            let row_kind = in_row.and_then(|paragraph| row_kind(doc, paragraph));
            let cell = line.cell.map(|cell| {
                let place = &content.cells[cell];
                let bounds = view.rect(place.bounds);
                let table = self.node(Key::Table(place.table), Role::Table, None);
                let row_key = Key::Row(place.table, place.row);
                let row = self.node(row_key, Role::Row, Some(table));
                let key = Key::Cell(place.table, place.row, place.column);
                let cell = self.node(key, Role::Cell, Some(row));
                if let Some(grid) = doc.table(place.table) {
                    let node = &mut self.nodes[table].node;
                    let view = layout.look().markup.view();
                    let is_shown = |row: &&TableRow| view.is_none_or(|view| row.is_shown(view));
                    node.set_row_count(grid.rows.iter().filter(is_shown).count());
                    node.set_column_count(grid.columns.len());
                }
                self.nodes[row].node.set_row_index(place.row);
                if let Some(kind) = row_kind {
                    self.nodes[row].node.set_description(match kind {
                        TrackedKind::Deleted => "已删除的行",
                        _ => "已插入的行",
                    });
                }
                let node = &mut self.nodes[cell].node;
                node.set_row_index(place.row);
                node.set_column_index(place.column);
                node.set_row_span(place.row_span);
                node.set_column_span(place.column_span);
                for index in [table, row, cell] {
                    self.cover(index, bounds);
                }
                cell
            });
            let level = shown.and_then(|paragraph| doc.heading_level(paragraph));
            let role = match level {
                Some(_) => Role::Heading,
                None => Role::Paragraph,
            };
            let paragraph = self.node(Key::Paragraph(line.block), role, cell);
            if let Some(level) = level {
                self.nodes[paragraph].node.set_level(usize::from(level));
            }
            let tracked = shown.filter(|_| marks_changes);
            let tracked = tracked.map_or_else(Vec::new, |shown| {
                tracked_text(shown, row_kind, layout.look())
            });
            let at = LineRef { page, line: index };
            self.add_line(at, layout, line, paragraph, &tracked, view);
        }
    }

    /// Adds a line's text runs to its paragraph's node. `tracked` is what of
    /// the paragraph's text was put in or taken out.
    fn add_line(
        &mut self,
        at: LineRef,
        layout: &DocumentLayout,
        placed: &PlacedLine,
        paragraph: usize,
        tracked: &[(Range<usize>, TrackedKind)],
        view: &View,
    ) {
        let line = placed.layout();
        let text = &placed.paragraph.text;
        let left = placed.at.x + line.left;
        let on_line = self.runs.len();

        let runs = Runs {
            paragraph,
            block: placed.block,
            layout,
            top: placed.at.y + line.baseline - line.ascent,
            bottom: placed.at.y + line.baseline + line.descent,
            view,
        };
        if placed.line == 0
            && let Some(marker) = &placed.paragraph.marker
        {
            let start = placed.at.x + marker.piece.x;
            // One character, so that moving by character passes it at once.
            let spoken = format!("{} ", marker.text);
            let marker = Character {
                offset: 0,
                spoken: &spoken,
                starts_word: true,
                left: start,
                right: start + marker.piece.glyphs.width,
            };
            self.add_run(Key::Marker(placed.block), &runs, &[marker], 0);
        }

        let words: Vec<usize> = text[line.range.clone()]
            .split_word_bound_indices()
            .filter(|(_, word)| !word.trim().is_empty())
            .map(|(index, _)| line.range.start + index)
            .collect();
        let mut characters: Vec<Character<'_>> = text[line.range.clone()]
            .grapheme_indices(true)
            .map(|(index, grapheme)| {
                let offset = line.range.start + index;
                let field = line.pieces.iter().find_map(|piece| {
                    (piece.range.start == offset).then_some(piece.shown.as_deref()?)
                });
                Character {
                    offset,
                    spoken: field.unwrap_or(spoken(grapheme)),
                    starts_word: words.binary_search(&offset).is_ok(),
                    left: left + line.x_of(offset),
                    right: left + line.x_of(offset + grapheme.len()),
                }
            })
            .collect();
        if placed.ends_paragraph() {
            let end = left + line.end_x();
            characters.push(Character {
                offset: text.len(),
                spoken: "\n",
                starts_word: false,
                left: end,
                right: end,
            });
        }
        let first = self.runs.len();
        let change_at = |offset: usize| {
            let mut tracked = tracked.iter();
            let change = tracked.find(|(range, _)| range.contains(&offset))?;
            Some(change.1)
        };
        // That a change goes no further than its line needs no words. What
        // was done to only the mark that ends the paragraph does.
        let change_of = |character: &Character<'_>| {
            let before = characters.len().checked_sub(2);
            match character.spoken {
                "\n" => {
                    change_at(character.offset).or_else(|| change_at(characters[before?].offset))
                }
                _ => change_at(character.offset),
            }
        };
        let mut change = None;
        let (mut part, mut said) = (0, 0);
        let mut left = characters.as_slice();
        // An empty line has a run too, for the cursor to be in.
        while part == 0 || !left.is_empty() {
            let kind = left.first().and_then(change_of);
            if kind != change {
                change = kind;
                let only_the_mark = left.len() == 1 && left[0].spoken == "\n";
                let (offset, left) = (left[0].offset, left[0].left);
                let marker = Character {
                    offset,
                    spoken: match kind {
                        Some(TrackedKind::Deleted | TrackedKind::MovedAway) if only_the_mark => {
                            "已删除段落标记"
                        }
                        Some(_) if only_the_mark => "已插入段落标记",
                        Some(TrackedKind::Deleted) => "已删除：",
                        Some(TrackedKind::MovedAway) => "已移走：",
                        Some(TrackedKind::MovedHere) => "已移到这里：",
                        Some(_) => "已插入：",
                        None => "（改动结束）",
                    },
                    starts_word: true,
                    left,
                    right: left,
                };
                let key = Key::Change(placed.block, placed.line, said);
                self.add_run(key, &runs, &[marker], offset);
                said += 1;
            }
            let same = left.iter().take_while(|it| change_of(it) == kind);
            let (characters, rest) = left.split_at(same.count().min(RUN_CHARACTERS));
            left = rest;
            let end = left.first().map_or(line.range.end, |next| next.offset);
            let key = Key::Line(placed.block, placed.line, part);
            self.add_run(key, &runs, characters, end);
            part += 1;
        }
        self.lines.insert(at, first..self.runs.len());
        for run in on_line + 1..self.runs.len() {
            let (before, after) = (self.runs[run - 1].node, self.runs[run].node);
            self.on_line.push((before, after));
        }
    }

    fn add_run(&mut self, key: Key, runs: &Runs<'_>, characters: &[Character<'_>], end: usize) {
        let index = self.node(key, Role::TextRun, Some(runs.paragraph));
        let view = runs.view;
        let left = characters.first().map_or(0.0, |first| view.x(first.left));
        let right = characters.last().map_or(left, |last| view.x(last.right));
        let rect = accesskit::Rect {
            x0: left,
            y0: view.y(runs.top),
            x1: right,
            y1: view.y(runs.bottom),
        };
        let node = &mut self.nodes[index].node;
        node.set_text_direction(TextDirection::LeftToRight);
        node.set_value(characters.iter().map(|c| c.spoken).collect::<String>());
        let lengths: Vec<u8> = characters.iter().map(|c| c.spoken.len() as u8).collect();
        node.set_character_lengths(lengths);
        let words = characters.iter().enumerate().filter(|(_, c)| c.starts_word);
        node.set_word_starts(words.map(|(index, _)| index as u8).collect::<Vec<_>>());
        let positions = characters.iter().map(|c| (view.x(c.left) - left) as f32);
        node.set_character_positions(positions.collect::<Vec<_>>());
        let widths = characters
            .iter()
            .map(|c| f32::from(c.right - c.left) * view.scale);
        node.set_character_widths(widths.collect::<Vec<_>>());
        node.set_bounds(rect);
        node.add_action(Action::ScrollIntoView);
        self.cover(runs.paragraph, rect);
        let mut offsets: Vec<usize> = characters.iter().map(|c| c.offset).collect();
        offsets.push(end);
        let position = |offset: &usize| runs.layout.position_of(runs.block, *offset);
        self.runs.push(TextRun {
            node: index,
            positions: offsets.iter().map(position).collect(),
            offsets,
        });
    }

    /// Where a position is in the text of these pages: before or after all
    /// of it if it is not on them.
    fn place(&self, layout: &DocumentLayout, at: Position, upstream: bool) -> Option<Place> {
        let line = layout.placed_line(at, upstream)?;
        let at = layout.shown_at(at);
        if let Some(runs) = self.lines.get(&line) {
            let run = runs
                .clone()
                .rev()
                .find(|&run| self.runs[run].offsets[0] <= at.offset)
                .unwrap_or(runs.start);
            let offsets = &self.runs[run].offsets;
            let character = offsets[..offsets.len() - 1].partition_point(|o| *o < at.offset);
            return Some((run, character));
        }
        let last = self.runs.len().checked_sub(1)?;
        let after = (self.lines.last_key_value()).is_some_and(|(last, _)| line > *last);
        Some(if after {
            (last, self.runs[last].characters())
        } else {
            (0, 0)
        })
    }

    /// Notes the selection, with the cursor at its end that moves.
    fn select(&mut self, layout: &DocumentLayout, selection: Selection) {
        let upstream = selection.upstream;
        let anchor = self.place(
            layout,
            selection.anchor,
            upstream && selection.is_collapsed(),
        );
        self.selection = anchor.zip(self.place(layout, selection.head, upstream));
    }

    /// The position in the document of a place that a screen reader names,
    /// and whether it is the end of a wrapped line.
    fn position(&self, place: accesskit::TextPosition) -> Option<(Position, bool)> {
        let node = self.ids.iter().position(|id| *id == place.node)?;
        let run = self.runs.iter().find(|run| run.node == node)?;
        let position = *run.positions.get(place.character_index)?;
        let at_end = place.character_index > 0 && place.character_index == run.characters();
        Some((position, at_end))
    }

    /// Gives every node an id and hands them over: each node, those that are
    /// in no other, and the selection.
    fn finish(&mut self, id: impl Fn(&Key) -> NodeId) -> Finished {
        self.ids = self.nodes.iter().map(|node| id(&node.key)).collect();
        let ids = &self.ids;
        for &(before, after) in &self.on_line {
            self.nodes[before].node.set_next_on_line(ids[after]);
            self.nodes[after].node.set_previous_on_line(ids[before]);
        }
        let nodes = std::mem::take(&mut self.nodes);
        let position = |(run, character): Place| accesskit::TextPosition {
            node: ids[self.runs[run].node],
            character_index: character,
        };
        Finished {
            nodes: nodes
                .into_iter()
                .zip(ids)
                .map(|(mut described, id)| {
                    let children: Vec<NodeId> =
                        described.children.iter().map(|child| ids[*child]).collect();
                    described.node.set_children(children);
                    (*id, described.node)
                })
                .collect(),
            top: self.top.iter().map(|index| ids[*index]).collect(),
            selection: self
                .selection
                .map(|(anchor, focus)| accesskit::TextSelection {
                    anchor: position(anchor),
                    focus: position(focus),
                }),
        }
    }

    /// Puts the text under the node of the element that shows it.
    pub(super) fn hand_over(&mut self, builder: &mut A11ySubtreeBuilder<'_>) {
        if self.nodes.is_empty() {
            return;
        }
        let finished = self.finish(|key| builder.synthetic_node_id(key));
        for (id, node) in finished.nodes {
            builder.push_child(id, node);
        }
        // They were all pushed as its children; those in others are not.
        let parent = builder.parent_node();
        parent.set_children(finished.top);
        if let Some(selection) = finished.selection {
            parent.set_text_selection(selection);
        }
    }
}

/// An [`AccessibleText`] as AccessKit takes it.
struct Finished {
    nodes: Vec<(NodeId, Node)>,
    top: Vec<NodeId>,
    selection: Option<accesskit::TextSelection>,
}

/// What the text runs of a line have in common.
struct Runs<'a> {
    paragraph: usize,
    block: BlockId,
    layout: &'a DocumentLayout,
    top: Pixels,
    bottom: Pixels,
    view: &'a View,
}

/// A character as a screen reader moves over it.
struct Character<'a> {
    /// Where it is in its paragraph.
    offset: usize,
    spoken: &'a str,
    starts_word: bool,
    /// Its edges on the page.
    left: Pixels,
    right: Pixels,
}

/// What of a paragraph's text and of the mark that ends it was put in or
/// taken out, in order. Of text that was both it is said that it is gone.
fn tracked_text(
    paragraph: &Paragraph,
    row: Option<TrackedKind>,
    look: &Look,
) -> Vec<(Range<usize>, TrackedKind)> {
    let kind = |deleted: Option<&TrackedEdit>, inserted: Option<&TrackedEdit>| {
        Some(match (deleted, inserted) {
            (Some(edit), _) if look.is_moved(edit) => TrackedKind::MovedAway,
            (Some(_), _) => TrackedKind::Deleted,
            (None, Some(edit)) if look.is_moved(edit) => TrackedKind::MovedHere,
            (None, Some(_)) => TrackedKind::Inserted,
            (None, None) => return None,
        })
    };
    let mut at = 0;
    let runs = paragraph.runs.iter().filter_map(|run| {
        let range = at..at + run.text.len();
        at = range.end;
        let kind = kind(run.props.deleted(), run.props.inserted()).or(row)?;
        Some((range, kind))
    });
    let mut tracked: Vec<_> = runs.collect();
    let mark = kind(paragraph.mark_deleted(), paragraph.mark_inserted());
    let end = paragraph.len();
    tracked.extend(mark.map(|mark| (end..end + 1, mark)));
    tracked
}

/// What was done to the row of a table that a cell's paragraph is in.
fn row_kind(doc: &Document, paragraph: &Paragraph) -> Option<TrackedKind> {
    let cell = paragraph.cell?;
    let mut rows = doc.table(cell.table)?.rows.iter();
    let row = rows.find(|row| row.id == cell.row)?;
    match (row.deleted(), row.inserted()) {
        (Some(_), _) => Some(TrackedKind::Deleted),
        (None, Some(_)) => Some(TrackedKind::Inserted),
        (None, None) => None,
    }
}

/// The text to read out for a character of the document.
fn spoken(grapheme: &str) -> &str {
    match grapheme.chars().next() {
        // What Word gives screen readers for a line break in a paragraph.
        Some(LINE_BREAK) => "\u{b}",
        Some(PAGE_BREAK) => "\u{c}",
        Some(kernova_document::COLUMN_BREAK) => "\u{e}",
        Some(IMAGE_CHAR) => PICTURE,
        // More bytes than a run can say a character has.
        _ if grapheme.len() > usize::from(u8::MAX) => "\u{fffd}",
        _ => grapheme,
    }
}

impl Editor {
    /// Gives the element that takes the keyboard focus the text's node, and
    /// what a screen reader can do with it.
    pub(super) fn accessible(&self, element: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let text = self.accessible_text.clone();
        let (selecting, replacing) = (cx.entity().downgrade(), cx.entity().downgrade());
        element
            .role(Role::MultilineTextInput)
            .aria_label(self.text_name())
            .a11y_synthetic_children(move |builder| text.borrow_mut().hand_over(builder))
            .on_a11y_action(Action::SetTextSelection, move |data, window, cx| {
                if let Some(&ActionData::SetTextSelection(selection)) = data {
                    let _ = selecting.update(cx, |editor, cx| {
                        editor.select_accessible(selection, window, cx);
                    });
                }
            })
            .on_a11y_action(Action::ReplaceSelectedText, move |data, window, cx| {
                if let Some(ActionData::Value(text)) = data {
                    let _ = replacing.update(cx, |editor, cx| editor.insert(text, window, cx));
                }
            })
    }

    /// What a screen reader calls the text the cursor is in.
    fn text_name(&self) -> String {
        match &self.page_text {
            None => "文档正文".into(),
            Some(edit) => {
                let name = match edit.edge {
                    PageEdge::Header => "页眉",
                    PageEdge::Footer => "页脚",
                };
                format!("第 {} 页的{name}", edit.page + 1)
            }
        }
    }

    /// The nodes of the lines described, with where each starts, to bring
    /// into view.
    pub(crate) fn accessible_lines(&self) -> Vec<(NodeId, Position)> {
        let text = self.accessible_text.borrow();
        let line = |run: &TextRun| {
            let id = *text.ids.get(run.node)?;
            Some((id, run.positions[0]))
        };
        text.runs.iter().filter_map(line).collect()
    }

    /// Brings a line into view without moving the cursor.
    pub(crate) fn show_line(&mut self, at: Position, cx: &mut Context<Self>) {
        if let Some(layout) = self.layout.clone() {
            self.reveal(&layout, self.clamp(at), false);
            self.clamp_scroll(&layout);
            cx.notify();
        }
    }

    /// Describes the text of the pages in view and around the cursor, if
    /// anything listens.
    pub(super) fn describe_text(
        &self,
        layout: &DocumentLayout,
        visible: &Range<usize>,
        window: &Window,
    ) {
        let mut text = AccessibleText::default();
        if window.is_a11y_active() {
            let scale = window.scale_factor();
            // While a header or footer is edited it is all there is to read:
            // the cursor does not leave it.
            if let Some(edit) = &self.page_text {
                if let Some(shown) = self.text_view() {
                    let page = edit.page.min(layout.page_count() - 1);
                    let corner = self.page_in_window(layout, page) + shown.corner() * self.zoom;
                    let view = View {
                        corner: corner * scale,
                        scale: self.zoom * scale,
                    };
                    text.add_page(&self.doc, shown.layout(), 0, &view);
                    text.select(shown.layout(), self.selection);
                }
                *self.accessible_text.borrow_mut() = text;
                return;
            }
            let around = |pages: Range<usize>| {
                pages.start.saturating_sub(1)..(pages.end + 1).min(layout.page_count())
            };
            let cursor = layout.page_of(self.selection.head).unwrap_or(visible.start);
            let (seen, near) = (around(visible.clone()), around(cursor..cursor + 1));
            for page in 0..layout.page_count() {
                if !seen.contains(&page) && !near.contains(&page) {
                    continue;
                }
                let corner = self.page_in_window(layout, page);
                let view = View {
                    corner: corner * scale,
                    scale: self.zoom * scale,
                };
                text.add_page(&self.doc, layout, page, &view);
            }
            text.select(layout, self.selection);
        }
        *self.accessible_text.borrow_mut() = text;
    }

    /// Moves the cursor or selects text as a screen reader asks.
    pub(super) fn select_accessible(
        &mut self,
        selection: accesskit::TextSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (anchor, head) = {
            let text = self.accessible_text.borrow();
            (
                text.position(selection.anchor),
                text.position(selection.focus),
            )
        };
        let (Some((anchor, _)), Some((head, at_end))) = (anchor, head) else {
            return;
        };
        // The document may have changed since the text was described.
        let (anchor, head) = (self.clamp(anchor), self.clamp(head));
        // Only where a line wraps are its end and the next one's start the
        // same position.
        self.commit_composition();
        self.goal_x = None;
        let selection = Selection {
            anchor,
            head,
            upstream: at_end,
        };
        self.select(selection, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::FontBook;
    use accesskit_consumer::{NodeRef, Tree};
    use gpui_kit::{TextSystem, WindowTextSystem, point, px};
    use kernova_document::{
        ImageData, ImageFormat, InlineImage, ListDef, ListRef, Moment, Origin, Run, RunProps,
        Stamp, StyleId, TableDef,
    };
    use std::sync::Arc;

    const ROOT: NodeId = NodeId(1);

    fn lay_out(doc: &Document) -> DocumentLayout {
        let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
            gpui_kit::platform::current_text_system(),
        )));
        let fonts = FontBook::new(text_system.all_font_names());
        DocumentLayout::new(doc, &fonts, &text_system)
    }

    fn describe(doc: &Document, layout: &DocumentLayout, pages: Range<usize>) -> AccessibleText {
        let mut text = AccessibleText::default();
        for page in pages {
            let view = View {
                corner: point(px(10.), px(20. + 2000. * page as f32)),
                scale: 2.0,
            };
            text.add_page(doc, layout, page, &view);
        }
        text
    }

    /// The tree as the platforms' adapters see it, under an input as the
    /// editor's element is.
    fn tree(text: &mut AccessibleText) -> Tree {
        let finished = text.finish(|key| {
            use std::hash::{DefaultHasher, Hash as _, Hasher as _};
            let mut hasher = DefaultHasher::new();
            key.hash(&mut hasher);
            NodeId(hasher.finish())
        });
        let mut root = Node::new(Role::MultilineTextInput);
        root.set_children(finished.top);
        if let Some(selection) = finished.selection {
            root.set_text_selection(selection);
        }
        let mut nodes = finished.nodes;
        nodes.push((ROOT, root));
        let update = accesskit::TreeUpdate {
            nodes,
            tree: Some(accesskit::TreeInfo::new(ROOT)),
            tree_id: accesskit::TreeId::ROOT,
            focus: ROOT,
        };
        Tree::new(update, true)
    }

    fn mixed() -> Document {
        let mut builder = Document::builder();
        let list = builder.add_list(ListDef::ordered(1));
        let image = builder.add_image(ImageData::new(ImageFormat::Png, vec![0; 8]));
        builder.push(Paragraph::with_text("大标题").with_style(StyleId::heading(2)));
        builder.push(Paragraph::with_text("第一行\n第二行 two words"));
        let picture = RunProps {
            image: Some(Box::new(InlineImage {
                placement: None,
                image,
                width: 40.0,
                height: 30.0,
            })),
            ..RunProps::default()
        };
        builder.push(
            Paragraph::with_text("看")
                .with_run(Run::styled(IMAGE_CHAR.to_string(), picture))
                .with_run(Run::new("图")),
        );
        builder.push(Paragraph::with_text("一项").with_list(ListRef { list, level: 0 }));
        let grid = TableDef::new(2, 2, 300.0);
        let table = builder.add_table(grid.clone());
        for (cell, text) in grid.cells(table).zip(["甲", "乙", "", "丁"]) {
            builder.push(Paragraph::with_text(text).with_cell(cell));
        }
        builder.push(Paragraph::new());
        builder.build()
    }

    fn roles(node: &NodeRef<'_>) -> Vec<Role> {
        node.children().map(|child| child.role()).collect()
    }

    #[test]
    fn a_screen_reader_gets_the_text_and_its_structure() {
        let doc = mixed();
        let layout = lay_out(&doc);
        let mut text = describe(&doc, &layout, 0..1);
        text.select(&layout, Selection::collapsed(doc.start()));
        let tree = tree(&mut text);
        let root = tree.state().root();
        assert!(root.supports_text_ranges());
        assert_eq!(
            root.document_range().text(),
            "大标题\n第一行\u{b}第二行 two words\n看图片图\n1. 一项\n甲\n乙\n\n丁\n\n"
        );
        use Role::{Cell, Heading, Paragraph, Row, Table};
        assert_eq!(
            roles(&root),
            [Heading, Paragraph, Paragraph, Paragraph, Table, Paragraph]
        );
        let children: Vec<_> = root.children().collect();
        assert_eq!(children[0].data().level(), Some(2));
        let table = children[4];
        assert_eq!(roles(&table), [Row, Row]);
        assert_eq!(table.data().column_count(), Some(2));
        let row = table.children().nth(1).unwrap();
        assert_eq!(roles(&row), [Cell, Cell]);
        assert_eq!(
            row.children().nth(1).unwrap().data().column_index(),
            Some(1)
        );
    }

    #[test]
    fn moving_by_line_word_and_character_goes_where_the_cursor_would() {
        let doc = mixed();
        let layout = lay_out(&doc);
        let mut text = describe(&doc, &layout, 0..1);
        let second = doc.blocks()[1].id;
        let at = Position::new(second, "第一行\n第二行 ".len());
        text.select(&layout, Selection::collapsed(at));
        let tree = tree(&mut text);
        let root = tree.state().root();
        let cursor = root.text_selection_focus().unwrap();
        let to = |end| {
            let mut range = cursor.to_degenerate_range();
            range.set_end(end);
            range.text()
        };
        assert_eq!(to(cursor.forward_to_word_start()), "two ");
        assert_eq!(to(cursor.forward_to_character_start()), "t");
        assert_eq!(to(cursor.forward_to_line_end()), "two words\n");
        let mut line = cursor.to_degenerate_range();
        line.set_start(cursor.backward_to_line_start());
        assert_eq!(line.text(), "第二行 ");
        // The place of a character, for the outline a screen reader draws.
        let mut character = cursor.to_degenerate_range();
        character.set_end(cursor.forward_to_character_end());
        let boxes = character.bounding_boxes();
        let caret = layout.caret(at, false).unwrap();
        assert_eq!(boxes.len(), 1);
        assert!((boxes[0].x0 - (10.0 + f64::from(f32::from(caret.x)) * 2.0)).abs() < 0.01);
    }

    /// `一二三四` whose 二 was taken out and followed by 五, and which runs on
    /// in `六`.
    fn tracked() -> Document {
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("一二三四"));
        builder.push(Paragraph::with_text("六"));
        let mut doc = builder.build();
        doc.edit(Origin::User, |tx| {
            tx.update_settings(|settings| settings.track_changes = true)
        })
        .unwrap();
        let blocks: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        doc.edit_by(Origin::User, Stamp::new("甲", Moment::new(0, 0)), |tx| {
            tx.insert_text(Position::new(blocks[0], 6), "五")?;
            let word = (Position::new(blocks[0], 3), Position::new(blocks[0], 6));
            tx.delete(kernova_document::Range::new(word.0, word.1))?;
            let end = (Position::new(blocks[0], 15), Position::new(blocks[1], 0));
            tx.delete(kernova_document::Range::new(end.0, end.1))
        })
        .unwrap();
        doc
    }

    #[test]
    fn tracked_changes_are_read_out_where_they_are_marked() {
        let doc = tracked();
        let first = doc.blocks()[0].id;
        let read = |markup: Markup| {
            let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
                gpui_kit::platform::current_text_system(),
            )));
            let fonts = FontBook::new(text_system.all_font_names());
            let look = Look::of(&doc, markup);
            let layout = DocumentLayout::with_look(&doc, look, &fonts, &text_system);
            let mut text = describe(&doc, &layout, 0..1);
            text.select(&layout, Selection::collapsed(Position::new(first, 9)));
            let tree = tree(&mut text);
            let root = tree.state().root();
            let cursor = root.text_selection_focus().unwrap();
            let mut next = cursor.to_degenerate_range();
            next.set_end(cursor.forward_to_character_end());
            (root.document_range().text(), next.text())
        };
        let (all, next) = read(Markup::All);
        assert_eq!(
            all,
            "一已删除：二已插入：五（改动结束）三四已删除段落标记\n六\n"
        );
        assert_eq!(
            next, "三",
            "the cursor is at a character, not at what is said"
        );
        let (simple, next) = read(Markup::Simple);
        assert_eq!((simple.as_str(), next.as_str()), ("一五三四六\n", "三"));
        let (original, next) = read(Markup::Original);
        assert_eq!((original.as_str(), next.as_str()), ("一二三四\n六\n", "三"));
    }

    #[test]
    fn what_was_moved_and_rows_put_in_or_taken_out_are_read_out_as_such() {
        let mut builder = Document::builder();
        for text in ["一", "二", "三"] {
            builder.push(Paragraph::with_text(text));
        }
        let mut doc = builder.build();
        let ids: Vec<_> = doc.blocks().iter().map(|block| block.id).collect();
        doc.edit(Origin::User, |tx| {
            let grid = TableDef::new(2, 1, 200.0);
            tx.insert_table(Position::new(ids[2], 3), grid)?;
            let cell = tx
                .doc()
                .paragraphs()
                .filter(|(_, p)| p.cell.is_some())
                .nth(1);
            let cell = Position::new(cell.unwrap().0, 0);
            tx.insert_text(cell, "四")?;
            tx.update_settings(|settings| settings.track_changes = true)
        })
        .unwrap();
        let cells: Vec<_> = (doc.paragraphs())
            .filter_map(|(_, paragraph)| paragraph.cell)
            .collect();
        let by = Stamp::new("甲", Moment::new(0, 0));
        doc.edit_by(Origin::User, by, |tx| {
            tx.move_blocks(ids[0], ids[0], Some(ids[1]))?;
            tx.remove_rows(cells[1].table, &[cells[1].row])
        })
        .unwrap();
        let layout = lay_out(&doc);
        let mut text = describe(&doc, &layout, 0..1);
        let tree = tree(&mut text);
        let all = tree.state().root().document_range().text();
        let moved = "已移走：一\n二\n已移到这里：一\n三\n";
        assert!(all.starts_with(moved), "{all}");
        assert!(all.contains("已删除：四"), "{all}");
    }

    #[test]
    fn places_and_positions_agree() {
        let mut builder = Document::builder();
        let long = "很长的一段字，要折成好几行。".repeat(30);
        for _ in 0..40 {
            builder.push(Paragraph::with_text(long.clone()));
        }
        builder.push(Paragraph::with_text("e\u{301}👨‍👩‍👧 x"));
        let doc = builder.build();
        let layout = lay_out(&doc);
        assert!(layout.page_count() > 4);
        let last = layout.page_count();
        let mut text = describe(&doc, &layout, 1..last);
        text.finish(|key| match key {
            Key::Line(block, line, part) => NodeId(block.0 << 20 | (line << 4 | part) as u64),
            _ => NodeId(u64::MAX),
        });
        let raw = |(run, character): Place| accesskit::TextPosition {
            node: text.ids[text.runs[run].node],
            character_index: character,
        };
        for (block, paragraph) in doc.paragraphs().skip(12) {
            let whole = paragraph.text();
            let ends = whole.grapheme_indices(true).map(|(at, _)| at);
            for offset in ends.chain([whole.len()]) {
                let at = Position::new(block, offset);
                let place = text.place(&layout, at, false).unwrap();
                assert_eq!(text.position(raw(place)).map(|found| found.0), Some(at));
            }
        }
        // What is on no described page is before or after it all.
        let first = text.place(&layout, doc.start(), false);
        assert_eq!(first, Some((0, 0)));
        let nowhere = Position::new(BlockId(u64::MAX), 0);
        assert_eq!(text.place(&layout, nowhere, false), None);

        // The end of a wrapped line and the start of the next are the same
        // position but different places.
        let (block, _) = doc.paragraphs().nth(12).unwrap();
        let line = layout.placed_line(Position::new(block, 0), false).unwrap();
        let wrapped = Position::new(block, layout.line(line).layout().range.end);
        let (end, start) = (
            text.place(&layout, wrapped, true).unwrap(),
            text.place(&layout, wrapped, false).unwrap(),
        );
        assert_ne!(end, start);
        assert_eq!(text.position(raw(end)), Some((wrapped, true)));
        assert_eq!(text.position(raw(start)), Some((wrapped, false)));
    }

    #[gpui_kit::test]
    fn a_screen_reader_moves_the_cursor(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(cx);
        });
        let mut builder = Document::builder();
        builder.push(Paragraph::with_text("第一段"));
        builder.push(Paragraph::with_text("第二段"));
        let doc = builder.build();
        let (first, second) = (doc.blocks()[0].id, doc.blocks()[1].id);
        let (editor, cx) = cx.add_window_view(|_, cx| Editor::new(doc, cx));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let selection = editor.read_with(cx, |editor, _| {
            let text = editor.accessible_text.borrow();
            let place = |run: usize, character_index| accesskit::TextPosition {
                node: text.ids[text.runs[run].node],
                character_index,
            };
            accesskit::TextSelection {
                anchor: place(0, 1),
                focus: place(1, 2),
            }
        });
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.select_accessible(selection, window, cx);
            })
        });
        let selected = editor.read_with(cx, |editor, _| editor.selection());
        assert_eq!(selected.anchor, Position::new(first, "第".len()));
        assert_eq!(selected.head, Position::new(second, "第二".len()));
    }
}
