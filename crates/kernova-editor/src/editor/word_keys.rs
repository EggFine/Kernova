//! What Word's keys and right-click do that is not formatting text: line
//! spacing by Ctrl+1, Ctrl+2 and Ctrl+5, a hanging indent by Ctrl+T, going
//! from page to page by Ctrl+PageDown and Ctrl+PageUp, and where the cursor
//! goes on a right-click, so that the menu acts on it.

use super::paragraphs::{INDENT_CHARACTERS, character_width};
use super::{EditKind, Editor, Selection};
use crate::actions::*;
use crate::links;
use gpui_kit::{Bounds, ClipboardItem, Context, Pixels, Point, Window};
use kernova_document::{BlockId, LineSpacing};

impl Editor {
    /// Ctrl+1: single line spacing.
    pub fn space_single(&mut self, _: &SpaceSingle, window: &mut Window, cx: &mut Context<Self>) {
        self.set_line_spacing(LineSpacing::Multiple(1.0), window, cx);
    }

    /// Ctrl+2: double line spacing.
    pub fn space_double(&mut self, _: &SpaceDouble, window: &mut Window, cx: &mut Context<Self>) {
        self.set_line_spacing(LineSpacing::Multiple(2.0), window, cx);
    }

    /// Ctrl+5: one and a half lines.
    pub fn space_one_and_half(
        &mut self,
        _: &SpaceOneAndHalf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_line_spacing(LineSpacing::Multiple(1.5), window, cx);
    }

    /// Moves the lines after the first in by a tab stop (Ctrl+T), or back
    /// out by one (Ctrl+Shift+T), keeping the first line where it is, as
    /// Word does: the left indent goes to the next or the previous stop and
    /// no further out than the margin, even when that takes it past the
    /// first line. A tab stop is two characters, Chinese Word's default.
    fn change_hanging_indent(&mut self, deeper: bool, window: &mut Window, cx: &mut Context<Self>) {
        let changes: Vec<(BlockId, f32, f32)> = self
            .selected_blocks()
            .into_iter()
            .filter_map(|id| {
                let paragraph = self.doc.paragraph(id)?;
                let props = self.doc.effective_paragraph_props(paragraph);
                let left = props.indent_left.unwrap_or(0.0);
                let first = left + props.first_line_indent.unwrap_or(0.0);
                let step = INDENT_CHARACTERS * character_width(&self.doc, paragraph);
                let next = if deeper {
                    ((left / step + 0.001).floor() + 1.0) * step
                } else {
                    ((left / step - 0.001).ceil() - 1.0) * step
                };
                let next = next.max(0.0);
                (next != left).then_some((id, next, first - next))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for (id, left, first_line) in changes {
                tx.update_paragraph(id, |p| {
                    p.props.indent_left = Some(left);
                    p.props.first_line_indent = Some(first_line);
                })?;
            }
            Ok(selection)
        });
    }

    /// Ctrl+T: 悬挂缩进 by a tab stop more.
    pub fn hanging_indent(
        &mut self,
        _: &HangingIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_hanging_indent(true, window, cx);
    }

    /// Ctrl+Shift+T: a tab stop less.
    pub fn unhang_indent(&mut self, _: &UnhangIndent, window: &mut Window, cx: &mut Context<Self>) {
        self.change_hanging_indent(false, window, cx);
    }

    /// Ctrl+PageDown (`forward`) or Ctrl+PageUp with no search going: the
    /// cursor goes to the start of the next or the previous page, as Word
    /// browses by page. On the last page it goes to that page's start, on
    /// the first to the document's.
    pub fn go_to_page_start(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        let Some(layout) = self.layout.clone() else {
            return;
        };
        let page = layout.page_of(self.selection.head).unwrap_or(0);
        let target = if forward {
            (page + 1).min(layout.page_count().saturating_sub(1))
        } else {
            page.saturating_sub(1)
        };
        if let Some(start) = layout.page_start(target) {
            self.move_head(start, false, false, window, cx);
        }
    }

    /// Readies a right-click at `at`, in window coordinates, for its menu:
    /// on the selection, the selection stays; anywhere else the cursor goes
    /// there first, as in Word.
    pub fn context_click(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.commit_composition();
        if self.click_picture(at, window, cx) {
            return;
        }
        let Some((pos, upstream)) = self.window_hit(at) else {
            return;
        };
        let (start, end) = self.ordered_selection();
        let inside = !self.selection.is_collapsed()
            && self
                .doc
                .compare(start, pos)
                .is_some_and(|order| order.is_le())
            && self
                .doc
                .compare(pos, end)
                .is_some_and(|order| order.is_le());
        if !inside {
            self.select(
                Selection {
                    anchor: pos,
                    head: pos,
                    upstream,
                },
                window,
                cx,
            );
        }
    }

    /// Where the cursor is, in window coordinates, for a menu the keyboard
    /// opens there.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        self.window_caret_at(self.selection.head, self.selection.upstream)
    }

    /// The address of the link the cursor or the selection is on.
    pub fn link_here(&self) -> Option<String> {
        let (start, end) = self.ordered_selection();
        if start.block != end.block {
            return None;
        }
        let paragraph = self.doc.paragraph(start.block)?;
        let (range, address) = links::link_range(paragraph, start.offset)?;
        (range.end >= end.offset).then_some(address)
    }

    /// Opens the link the cursor is on, if it is one Kernova opens.
    pub fn open_link_here(&self, cx: &mut Context<Self>) {
        if let Some(address) = self.link_here()
            && links::opens(&address)
        {
            cx.open_url(&address);
        }
    }

    /// Puts the address of the link the cursor is on on the clipboard.
    pub fn copy_link_here(&self, cx: &mut Context<Self>) {
        if let Some(address) = self.link_here() {
            cx.write_to_clipboard(ClipboardItem::new_string(address));
        }
    }

    /// Makes the link the cursor is on plain text again.
    pub fn remove_link_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_here().is_some() {
            self.link_draft(window, cx);
            self.set_link(None, None, window, cx);
        }
    }
}
