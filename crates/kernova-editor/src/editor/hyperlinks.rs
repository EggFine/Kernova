//! Links: following them, and what the 插入链接 dialog reads and changes.

use super::{EditKind, Editor, Selection, input::delete_selection, navigation::next_grapheme};
use crate::links::{self, LinkDraft};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Point,
    Styled as _, Window, div, px,
};
use kernova_document::{IMAGE_CHAR, Paragraph, Position, Range};

/// The link under the pointer.
pub(super) struct HoveredLink {
    pub(super) address: String,
    /// Where the pointer met it, relative to the view.
    pub(super) at: Point<Pixels>,
    /// Whether Ctrl is held, so that a click opens it.
    pub(super) ready: bool,
}

impl Editor {
    /// The address of the link under the pointer, and how to open it, below
    /// the pointer as Word shows it.
    pub(super) fn link_tip(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let link = self.hovered_link.as_ref()?;
        let hint = if !links::opens(&link.address) {
            "Kernova 只打开网页和邮件链接"
        } else if cfg!(target_os = "macos") {
            "按住 ⌘ 并单击可打开链接"
        } else {
            "按住 Ctrl 并单击可打开链接"
        };
        let theme = cx.theme();
        let (foreground, muted) = (theme.foreground, theme.muted_foreground);
        // Above the pointer near the bottom of the view.
        let below = link.at.y + px(72.) < self.viewport.size.height;
        let tip = neo_ui::floating(cx)
            .id("link-tip")
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .max_w(px(420.))
            .text_xs()
            .child(
                div()
                    .text_color(foreground)
                    .truncate()
                    .child(link.address.clone()),
            )
            .child(div().text_color(muted).child(hint));
        let x = (link.at.x + px(12.)).min((self.viewport.size.width - px(240.)).max(px(0.)));
        Some(
            div()
                .absolute()
                .left(x)
                .map(|this| {
                    if below {
                        this.top(link.at.y + px(20.))
                    } else {
                        this.bottom(self.viewport.size.height - link.at.y + px(8.))
                    }
                })
                .child(tip)
                .into_any_element(),
        )
    }

    /// The address of the link under `at`, in window coordinates: of the
    /// character the pointer is on, not merely the nearest one.
    pub(super) fn link_at(&self, at: Point<Pixels>) -> Option<String> {
        let (_, end) = self.character_at(at)?;
        self.doc.paragraph(end.block)?.props_at(end.offset).link
    }

    /// Where the character starts and ends that a point in the window is on,
    /// not merely the nearest one.
    pub(super) fn character_at(&self, at: Point<Pixels>) -> Option<(Position, Position)> {
        if !self.viewport.contains(&at) {
            return None;
        }
        let (pos, _) = self.window_hit(at)?;
        let around = [
            (pos, self.step(pos, true, false)),
            (self.step(pos, false, false), pos),
        ];
        around.into_iter().find(|(start, end)| {
            let is_one = start.block == end.block && start.offset < end.offset;
            let places = (
                self.window_caret_at(*start, false),
                self.window_caret_at(*end, true),
            );
            let (Some(from), Some(to), true) = (places.0, places.1, is_one) else {
                return false;
            };
            let (left, right) = (from.left().min(to.left()), from.left().max(to.left()));
            at.x >= left && at.x <= right && at.y >= from.top() && at.y <= from.bottom()
        })
    }

    /// What the 插入链接 dialog starts with. A cursor in a link selects the
    /// whole link, which the dialog then edits.
    pub fn link_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> LinkDraft {
        let head = self.selection.head;
        if self.selection.is_collapsed()
            && let Some((range, _)) = self
                .doc
                .paragraph(head.block)
                .and_then(|paragraph| links::link_range(paragraph, head.offset))
        {
            self.select(
                Selection {
                    anchor: Position::new(head.block, range.start),
                    head: Position::new(head.block, range.end),
                    upstream: false,
                },
                window,
                cx,
            );
        }
        let (start, end) = self.ordered_selection();
        if start.block != end.block {
            return LinkDraft::default();
        }
        let Some(paragraph) = self.doc.paragraph(start.block) else {
            return LinkDraft::default();
        };
        let text = paragraph.text()[start.offset..end.offset].to_owned();
        // The address every selected character links to.
        let mut addresses = Vec::new();
        let mut at = 0;
        for run in &paragraph.runs {
            let run_end = at + run.text.len();
            if at < end.offset && run_end > start.offset {
                addresses.push(run.props.link.clone());
            }
            at = run_end;
        }
        let address = match addresses.split_first() {
            Some((first, rest)) if rest.iter().all(|other| other == first) => first.clone(),
            _ => None,
        };
        LinkDraft {
            text: (!text.contains(IMAGE_CHAR)).then_some(text),
            address,
        }
    }

    /// Links the selection to `address`, or takes its links away when
    /// `address` is `None`. With `text`, the selection is replaced by it, or
    /// it is put in at the cursor; without, the selection is linked as it
    /// is. A link put in at the cursor without text shows its address.
    pub fn set_link(
        &mut self,
        text: Option<String>,
        address: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, end) = self.ordered_selection();
        let Some(address) = address else {
            if start != end {
                self.edit(EditKind::Untracked, window, cx, |tx, selection| {
                    tx.format_text(Range::new(start, end), links::unlink)?;
                    Ok(selection)
                });
            }
            return;
        };
        let current = (start.block == end.block)
            .then(|| self.paragraph_text(start.block)[start.offset..end.offset].to_owned());
        let text = text.filter(|text| !text.is_empty());
        let shown = match (&text, start == end) {
            (Some(text), _) if current.as_deref() != Some(text.as_str()) => Some(text.clone()),
            (None, true) => Some(address.clone()),
            _ => None,
        };
        match shown {
            Some(shown) => {
                self.edit(EditKind::Other, window, cx, |tx, selection| {
                    // The formatting of the first character replaced, or of
                    // the text before the cursor.
                    let props_from = if start == end {
                        start
                    } else {
                        let text = tx.doc().paragraph(start.block).map(Paragraph::text);
                        let next =
                            text.map_or(start.offset, |text| next_grapheme(&text, start.offset));
                        Position::new(start.block, next)
                    };
                    let mut props = tx
                        .doc()
                        .paragraph(props_from.block)
                        .map(|paragraph| paragraph.props_at(props_from.offset))
                        .unwrap_or_default();
                    links::link(&mut props, &address);
                    let at = delete_selection(tx, selection)?;
                    let end = tx.insert_text_with(at, &shown, props)?;
                    Ok(Selection::collapsed(end))
                });
            }
            None => {
                self.edit(EditKind::Untracked, window, cx, |tx, selection| {
                    tx.format_text(Range::new(start, end), |props| links::link(props, &address))?;
                    Ok(selection)
                });
            }
        }
    }
}
