//! Paragraph formatting: styles, alignment, spacing and indents.

use super::{EditKind, Editor};
use crate::actions::*;
use crate::layout;
use gpui_kit::{Context, Window};
use kernova_document::{
    Alignment, BlockId, Document, LineSpacing, Paragraph, ParagraphProps, RunProps, StyleId,
};

/// How far 增加缩进 and 减少缩进 move a paragraph, in characters.
pub(super) const INDENT_CHARACTERS: f32 = 2.0;

impl Editor {
    pub(super) fn selected_blocks(&self) -> Vec<BlockId> {
        let (start, end) = self.ordered_selection();
        let (Some(first), Some(last)) =
            (self.doc.index_of(start.block), self.doc.index_of(end.block))
        else {
            return Vec::new();
        };
        self.doc.blocks()[first..=last]
            .iter()
            .map(|block| block.id)
            .collect()
    }

    fn set_style(&mut self, style: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        let all_have = blocks
            .iter()
            .all(|id| self.doc.paragraph(*id).is_some_and(|p| p.style == style));
        let target = if all_have && style != StyleId::NORMAL {
            StyleId::NORMAL
        } else {
            style
        };
        self.restyle(blocks, target, window, cx);
    }

    fn restyle(
        &mut self,
        blocks: Vec<BlockId>,
        style: StyleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.set_paragraph_style(id, style.clone())?;
            }
            Ok(selection)
        });
    }

    /// The paragraph formatting at the cursor, as its style and its own
    /// formatting make it together.
    pub fn paragraph_format(&self) -> ParagraphProps {
        let (start, _) = self.ordered_selection();
        self.doc
            .paragraph(start.block)
            .map(|paragraph| self.doc.effective_paragraph_props(paragraph))
            .unwrap_or_default()
    }

    /// One character of the paragraph at the cursor, in points: the unit
    /// Chinese Word counts indents in, the font size of the paragraph's
    /// style.
    pub fn character_width(&self) -> f32 {
        let (start, _) = self.ordered_selection();
        self.doc
            .paragraph(start.block)
            .map_or(layout::DEFAULT_FONT_SIZE_PT, |paragraph| {
                character_width(&self.doc, paragraph)
            })
    }

    /// Changes the formatting of every selected paragraph, as one step to
    /// undo. `change` is given each paragraph's own formatting, the part
    /// that is not its style's.
    pub fn change_paragraphs(
        &mut self,
        change: impl Fn(&mut ParagraphProps),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |p| change(&mut p.props))?;
            }
            Ok(selection)
        });
    }

    /// Sets the line spacing of the selected paragraphs.
    pub fn set_line_spacing(
        &mut self,
        spacing: LineSpacing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paragraphs(|props| props.line_spacing = Some(spacing), window, cx);
    }

    /// Indents the selected paragraphs by two characters more or less, as
    /// Word's 增加缩进 and 减少缩进 do; list items move a level instead.
    fn change_indent(&mut self, deeper: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.change_list_level(deeper, window, cx) {
            return;
        }
        let changes: Vec<(BlockId, f32)> = self
            .selected_blocks()
            .into_iter()
            .filter_map(|id| {
                let paragraph = self.doc.paragraph(id)?;
                let left = self
                    .doc
                    .effective_paragraph_props(paragraph)
                    .indent_left
                    .unwrap_or(0.0);
                let step = INDENT_CHARACTERS * character_width(&self.doc, paragraph);
                let next = if deeper {
                    left + step
                } else {
                    (left - step).max(0.0)
                };
                (next != left).then_some((id, next))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for (id, left) in changes {
                tx.update_paragraph(id, |p| p.props.indent_left = Some(left))?;
            }
            Ok(selection)
        });
    }

    pub fn increase_indent(
        &mut self,
        _: &IncreaseIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_indent(true, window, cx);
    }

    pub fn decrease_indent(
        &mut self,
        _: &DecreaseIndent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_indent(false, window, cx);
    }

    fn set_alignment(&mut self, alignment: Alignment, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                tx.update_paragraph(id, |p| p.props.alignment = Some(alignment))?;
            }
            Ok(selection)
        });
    }

    pub fn style_normal(&mut self, _: &StyleNormal, window: &mut Window, cx: &mut Context<Self>) {
        self.set_style(StyleId::NORMAL, window, cx);
    }

    pub fn style_heading1(
        &mut self,
        _: &StyleHeading1,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(1), window, cx);
    }

    pub fn style_heading2(
        &mut self,
        _: &StyleHeading2,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(2), window, cx);
    }

    pub fn style_heading3(
        &mut self,
        _: &StyleHeading3,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_style(StyleId::heading(3), window, cx);
    }

    /// Gives the selected paragraphs a paragraph style. Unlike the heading
    /// shortcuts, applying the style they already have keeps it.
    pub fn apply_style(&mut self, style: StyleId, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        self.restyle(blocks, style, window, cx);
    }

    pub fn align_left(&mut self, _: &AlignLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Left, window, cx);
    }

    pub fn align_center(&mut self, _: &AlignCenter, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Center, window, cx);
    }

    pub fn align_right(&mut self, _: &AlignRight, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Right, window, cx);
    }

    pub fn align_justify(&mut self, _: &AlignJustify, window: &mut Window, cx: &mut Context<Self>) {
        self.set_alignment(Alignment::Justify, window, cx);
    }
}

/// One character of `paragraph` in points: the font size of its style.
pub(super) fn character_width(doc: &Document, paragraph: &Paragraph) -> f32 {
    doc.effective_run_props(paragraph, &RunProps::default())
        .font_size
        .unwrap_or(layout::DEFAULT_FONT_SIZE_PT)
}
