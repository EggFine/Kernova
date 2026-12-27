//! Character formatting: what the cursor's is, and changing the selection's.

use super::{EditKind, Editor, EditorEvent, navigation::next_grapheme, tables::TablePlace};
use crate::actions::*;
use crate::layout;
use gpui_kit::{Context, Window};
use kernova_document::{Alignment, Color, LineSpacing, ListKind, RunProps, StyleId};

/// The formatting at the cursor, for showing in a toolbar.
#[derive(Clone, Debug, PartialEq)]
pub struct Formatting {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub style: StyleId,
    pub list: Option<ListKind>,
    pub alignment: Alignment,
    /// The font requested for Latin text, `None` for the default.
    pub font_family: Option<String>,
    /// The font requested for Chinese, Japanese and Korean text.
    pub font_family_east_asia: Option<String>,
    /// Whether the text at the cursor is Chinese, Japanese or Korean, so it
    /// shows in [`Formatting::font_family_east_asia`].
    pub east_asian: bool,
    /// Font size in points.
    pub font_size: f32,
    pub color: Option<Color>,
    pub highlight: Option<Color>,
    /// The line spacing of the paragraph at the cursor.
    pub line_spacing: LineSpacing,
    /// The table the cursor is in.
    pub table: Option<TablePlace>,
}

impl Editor {
    /// Where in its paragraph, whose text is `text`, the character ends
    /// whose formatting shows: the one typed text would continue at a
    /// cursor, the first selected one otherwise.
    fn sampled_offset(&self, text: &str) -> usize {
        let (start, _) = self.ordered_selection();
        match self.selection.is_collapsed() {
            true => start.offset,
            false => next_grapheme(text, start.offset),
        }
    }

    /// What that character's formatting says beyond its paragraph's style.
    pub(super) fn own_props(&self) -> RunProps {
        if let Some(pending) = &self.pending {
            return pending.clone();
        }
        let (start, _) = self.ordered_selection();
        let Some(paragraph) = self.doc.paragraph(start.block) else {
            return RunProps::default();
        };
        paragraph.props_at(self.sampled_offset(&paragraph.text()))
    }

    /// The formatting at the cursor or at the start of the selection.
    pub fn formatting(&self) -> Formatting {
        let (start, _) = self.ordered_selection();
        let paragraph = self.doc.paragraph(start.block).cloned().unwrap_or_default();
        let text = paragraph.text();
        let offset = self.sampled_offset(&text);
        let props = self.own_props();
        let shown = text[..offset]
            .chars()
            .next_back()
            .or_else(|| text[offset..].chars().next());
        let run = self.doc.effective_run_props(&paragraph, &props);
        Formatting {
            bold: run.bold == Some(true),
            italic: run.italic == Some(true),
            underline: run.underline == Some(true),
            strikethrough: run.strikethrough == Some(true),
            superscript: run.vertical_align == Some(kernova_document::VerticalAlign::Superscript),
            subscript: run.vertical_align == Some(kernova_document::VerticalAlign::Subscript),
            style: paragraph.style.clone(),
            list: paragraph
                .list
                .and_then(|list| self.doc.list(list.list))
                .map(|list| list.kind),
            alignment: self
                .doc
                .effective_paragraph_props(&paragraph)
                .alignment
                .unwrap_or_default(),
            font_family: run.font_family.clone(),
            font_family_east_asia: run.font_family_east_asia.clone(),
            east_asian: shown.is_none_or(crate::breaking::is_east_asian),
            font_size: run.font_size.unwrap_or(layout::DEFAULT_FONT_SIZE_PT),
            color: run.color,
            highlight: run.highlight,
            line_spacing: self
                .doc
                .effective_paragraph_props(&paragraph)
                .line_spacing
                .unwrap_or(LineSpacing::Multiple(1.0)),
            table: paragraph.cell.and_then(|cell| {
                let table = self.doc.table(cell.table)?;
                let (row, column) = table.cell_index(cell)?;
                let (_, end) = self.ordered_selection();
                let end_cell = self.doc.paragraph(end.block).and_then(|p| p.cell);
                let (rows, columns) = table.area_at(row, column);
                Some(TablePlace {
                    table: cell.table,
                    row,
                    column,
                    rows: table.rows.len(),
                    columns: table.columns.len(),
                    header: table.rows[row].header,
                    borders: table.borders,
                    spans_cells: end_cell.is_some_and(|end| end.table == cell.table && end != cell),
                    merged: rows.len() * columns.len() > 1,
                })
            }),
        }
    }

    /// Effective character formatting of every run the selection covers.
    pub(super) fn selected_run_props(&self) -> Vec<RunProps> {
        let (start, end) = self.ordered_selection();
        let mut result = Vec::new();
        for id in self.selected_blocks() {
            let Some(paragraph) = self.doc.paragraph(id) else {
                continue;
            };
            let from = if id == start.block { start.offset } else { 0 };
            let to = if id == end.block {
                end.offset
            } else {
                paragraph.len()
            };
            let mut offset = 0;
            for run in &paragraph.runs {
                let run_end = offset + run.text.len();
                if run_end > from && offset < to {
                    result.push(self.doc.effective_run_props(paragraph, &run.props));
                }
                offset = run_end;
            }
        }
        result
    }

    fn toggle_run_flag(
        &mut self,
        get: fn(&RunProps) -> Option<bool>,
        set: fn(&mut RunProps, Option<bool>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let head = self.selection.head;
            let paragraph = self.doc.paragraph(head.block).cloned().unwrap_or_default();
            let mut props = self
                .pending
                .clone()
                .unwrap_or_else(|| paragraph.props_at(head.offset));
            let on = get(&self.doc.effective_run_props(&paragraph, &props)) == Some(true);
            set(&mut props, Some(!on));
            self.pending = Some(props);
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
            return;
        }
        let all_on = self
            .selected_run_props()
            .iter()
            .all(|props| get(props) == Some(true));
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            tx.format_text(selection.range(), |props| set(props, Some(!all_on)))?;
            Ok(selection)
        });
    }

    /// Changes the character formatting of the selected text, or, at a
    /// cursor, of the text typed next. Changes to the same selection made in
    /// quick succession are undone together.
    pub fn format_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut RunProps),
    ) {
        self.commit_composition();
        if self.selection.is_collapsed() {
            let head = self.selection.head;
            let mut props = self.pending.clone().unwrap_or_else(|| {
                self.doc
                    .paragraph(head.block)
                    .map(|paragraph| paragraph.props_at(head.offset))
                    .unwrap_or_default()
            });
            f(&mut props);
            self.pending = Some(props);
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
            return;
        }
        self.edit(EditKind::Formatting, window, cx, |tx, selection| {
            tx.format_text(selection.range(), &f)?;
            Ok(selection)
        });
    }

    pub fn toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_run_flag(|p| p.bold, |p, v| p.bold = v, window, cx);
    }

    pub fn toggle_italic(&mut self, _: &ToggleItalic, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_run_flag(|p| p.italic, |p, v| p.italic = v, window, cx);
    }

    pub fn toggle_underline(
        &mut self,
        _: &ToggleUnderline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_run_flag(|p| p.underline, |p, v| p.underline = v, window, cx);
    }

    pub fn toggle_strikethrough(
        &mut self,
        _: &ToggleStrikethrough,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_run_flag(|p| p.strikethrough, |p, v| p.strikethrough = v, window, cx);
    }
}

/// Character effects that require knowing the selected text or the beginning
/// of its paragraph. All the changes are one undoable formatting operation.
impl Editor {
    pub fn annotate_pinyin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use kernova_document::{Position, Range};
        use pinyin::ToPinyin;
        let (start, end) = self.ordered_selection();
        if start == end {
            return;
        }
        let mut readings = vec![];
        for block in self.blocks_between(start.block, end.block) {
            let Some(p) = block.as_paragraph() else {
                continue;
            };
            for (offset, ch) in p.text().char_indices() {
                if (block.id == start.block && offset < start.offset)
                    || (block.id == end.block && offset >= end.offset)
                {
                    continue;
                }
                if let Some(py) = ch.to_pinyin() {
                    readings.push((
                        Range::new(
                            Position::new(block.id, offset),
                            Position::new(block.id, offset + ch.len_utf8()),
                        ),
                        py.with_tone().to_owned(),
                    ));
                }
            }
        }
        self.edit(EditKind::Formatting, window, cx, |tx, s| {
            for (range, text) in readings {
                tx.format_text(range, |p| p.typography_mut().ruby = Some(text.clone()))?;
            }
            Ok(s)
        });
    }
    pub fn paragraph_initial(
        &mut self,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use kernova_document::{Position, Range};
        let block = self.selection.head.block;
        let Some(p) = self.doc.paragraph(block) else {
            return;
        };
        let text = p.text();
        if text.is_empty() || p.images().next().is_some() {
            return;
        }
        let at = Position::new(block, 0);
        let first = Range::new(at, Position::new(block, next_grapheme(&text, 0)));
        self.edit(EditKind::Formatting, window, cx, |tx, s| {
            tx.format_text(first, |p| {
                let t = p.typography_mut();
                if vertical {
                    t.vertical = !t.vertical;
                    t.drop_cap = false
                } else {
                    t.drop_cap = !t.drop_cap;
                    t.vertical = false
                }
            })?;
            Ok(s)
        });
    }
    pub fn design_paper(
        &mut self,
        change: impl FnOnce(&mut kernova_document::PaperDesign),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(EditKind::Other, window, cx, |tx, s| {
            tx.update_settings(|settings| change(&mut settings.paper))?;
            Ok(s)
        });
    }
}
