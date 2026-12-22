//! Editing headers and footers on the page.

use super::{EditKind, Editor, PAGE_GAP};
use crate::actions::*;
use crate::element;
use crate::layout::{self, Scale};
use gpui_kit::base::input::InputEditorStyle;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Point, Styled as _, Subscription, TextAlign, Window, div, point,
    px,
};
use kernova_document::{Alignment, FieldNames, HeaderFooter, PageText};
use neo_ui::{Button, Checkbox};

/// A page's header or its footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTextKind {
    Header,
    Footer,
}

/// A header or footer being edited on its page.
pub(super) struct PageTextEdit {
    pub(super) kind: PageTextKind,
    /// The page, from 0, on which it is edited.
    pub(super) page: usize,
    pub(super) input: Entity<InputState>,
    pub(super) alignment: Alignment,
    _subscription: Subscription,
}

impl Editor {
    /// The header or footer whose margin, at the top or the bottom of a
    /// page, holds a point in window coordinates, and its page.
    pub(super) fn page_margin_at(&self, at: Point<Pixels>) -> Option<(PageTextKind, usize)> {
        let layout = self.layout.as_ref()?;
        let geometry = layout.geometry;
        let content = at - self.viewport.origin + self.scroll;
        let stride = geometry.height + PAGE_GAP;
        let page = ((content.y - PAGE_GAP) / stride).floor();
        if page < 0.0 || page as usize >= layout.page_count {
            return None;
        }
        let page = page as usize;
        let x = content.x - self.page_left(layout);
        let y = content.y - self.page_top(layout, page);
        if x < px(0.) || x > geometry.width {
            return None;
        }
        if y >= px(0.) && y < geometry.margin_top {
            Some((PageTextKind::Header, page))
        } else if y > geometry.margin_top + geometry.content_height && y <= geometry.height {
            Some((PageTextKind::Footer, page))
        } else {
            None
        }
    }

    /// Whether a header or footer is being edited on the page.
    pub fn is_editing_page_text(&self) -> bool {
        self.page_text.is_some()
    }

    /// Starts editing a header or footer on page `page`, as double-clicking
    /// it does: an input takes its place on the page, with its tools.
    pub fn edit_page_text(
        &mut self,
        kind: PageTextKind,
        page: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .page_text
            .as_ref()
            .is_some_and(|edit| edit.kind == kind && edit.page == page)
        {
            return;
        }
        self.commit_composition();
        let header_footer = self.doc.header_footer();
        let text = match kind {
            PageTextKind::Header => header_footer.header.as_ref(),
            PageTextKind::Footer => header_footer.footer.as_ref(),
        };
        let template = text
            .map(|text| text.template(FieldNames::Chinese))
            .unwrap_or_default();
        let alignment = text.map_or(Alignment::Center, |text| text.alignment);
        let placeholder = match kind {
            PageTextKind::Header => "页眉",
            PageTextKind::Footer => "页脚",
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(template)
        });
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => this.apply_page_text(window, cx),
                InputEvent::PressEnter { .. } => this.end_page_text_edit(window, cx),
                _ => {}
            });
        // The click that started this focuses the editor once it is handled,
        // so the input takes the focus after it, with the cursor at the end.
        let focus = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            focus.update(cx, |input, cx| {
                let end = input.value().encode_utf16().count() as u32;
                input.set_cursor_position(
                    gpui_kit::component::input::Position::new(0, end),
                    window,
                    cx,
                );
            });
        });
        self.page_text = Some(PageTextEdit {
            kind,
            page,
            input,
            alignment,
            _subscription: subscription,
        });
        self.page_text_changed = false;
        cx.notify();
    }

    /// Stops editing the header or footer, and goes back to the body text.
    pub fn end_page_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_text.take().is_some() {
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn end_page_text_action(
        &mut self,
        _: &EndPageTextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_page_text_edit(window, cx);
    }

    /// Puts what the header or footer input holds into the document. The
    /// changes of one editing join one step to undo.
    fn apply_page_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.page_text.as_ref() else {
            return;
        };
        let template = edit.input.read(cx).value();
        let text = PageText::from_template(&template, edit.alignment);
        let mut header_footer = self.doc.header_footer().clone();
        match edit.kind {
            PageTextKind::Header => header_footer.header = Some(text),
            PageTextKind::Footer => header_footer.footer = Some(text),
        }
        self.set_page_text(header_footer, window, cx);
    }

    fn set_page_text(
        &mut self,
        header_footer: HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit(EditKind::PageText, window, cx, move |tx, selection| {
            tx.set_header_footer(header_footer)?;
            Ok(selection)
        }) {
            self.page_text_changed = true;
        }
    }

    fn set_page_text_alignment(
        &mut self,
        alignment: Alignment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.page_text.as_mut() else {
            return;
        };
        edit.alignment = alignment;
        let input = edit.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.apply_page_text(window, cx);
        cx.notify();
    }

    fn insert_page_field(
        &mut self,
        field: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.page_text.as_ref() else {
            return;
        };
        let input = edit.input.clone();
        input.update(cx, |input, cx| {
            input.insert(field, window, cx);
            input.focus(window, cx);
        });
    }

    fn toggle_different_first_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut header_footer = self.doc.header_footer().clone();
        header_footer.different_first_page = !header_footer.different_first_page;
        if let Some(edit) = self.page_text.as_ref() {
            // A header or footer still empty would be dropped with nothing
            // for the first page to leave out; keep the one being edited.
            let template = edit.input.read(cx).value();
            let text = PageText::from_template(&template, edit.alignment);
            match edit.kind {
                PageTextKind::Header => header_footer.header = Some(text),
                PageTextKind::Footer => header_footer.footer = Some(text),
            }
            let input = edit.input.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        self.set_page_text(header_footer, window, cx);
        cx.notify();
    }

    /// Where the header or footer being edited is, from the editor's
    /// top-left corner: its line on its page.
    fn page_text_bounds(&self) -> Option<(PageTextKind, Bounds<Pixels>)> {
        let edit = self.page_text.as_ref()?;
        let layout = self.layout.as_ref()?;
        let geometry = layout.geometry;
        let height = page_text_height(Scale(self.zoom));
        let page_top = self.page_top(layout, edit.page.min(layout.page_count - 1));
        let top = match edit.kind {
            PageTextKind::Header => page_top + geometry.header,
            PageTextKind::Footer => page_top + geometry.height - geometry.footer - height,
        };
        let left = self.page_left(layout) + geometry.margin_left;
        let origin = point(left, top) - self.scroll;
        Some((
            edit.kind,
            Bounds::new(origin, gpui_kit::size(geometry.content_width, height)),
        ))
    }

    /// The input of the header or footer being edited, on its page, and its
    /// tools beside it.
    pub(super) fn page_text_overlay(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let edit = self.page_text.as_ref()?;
        let (kind, bounds) = self.page_text_bounds()?;
        let font_size = Scale(self.zoom).pt(layout::PAGE_TEXT_PT);
        let fonts = self.fonts.as_ref();
        let family = fonts.map(|fonts| fonts.east_asian(None));
        let different_first_page = self.doc.header_footer().different_first_page;
        let align_button = |id: &'static str, icon, label: &'static str, alignment: Alignment| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .selected(edit.alignment == alignment)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_page_text_alignment(alignment, window, cx)
                }))
        };
        let field_button = |id: &'static str, label: &'static str, field: &'static str| {
            Button::new(id).ghost().xsmall().label(label).on_click(
                cx.listener(move |this, _, window, cx| this.insert_page_field(field, window, cx)),
            )
        };
        let tools = neo_ui::floating(cx)
            .id("page-text-tools")
            .occlude()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .p_1()
            .child(field_button("page-text-page", "页码", "{页码}"))
            .child(field_button("page-text-pages", "总页数", "{总页数}"))
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(align_button(
                "page-text-left",
                gpui_kit::assets::IconName::TextAlignStart,
                "左对齐",
                Alignment::Left,
            ))
            .child(align_button(
                "page-text-center",
                gpui_kit::assets::IconName::TextAlignCenter,
                "居中",
                Alignment::Center,
            ))
            .child(align_button(
                "page-text-right",
                gpui_kit::assets::IconName::TextAlignEnd,
                "右对齐",
                Alignment::Right,
            ))
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(
                Checkbox::new("page-text-first-page")
                    .label("首页不同")
                    .checked(different_first_page)
                    .on_click(cx.listener(|this, _: &bool, window, cx| {
                        this.toggle_different_first_page(window, cx)
                    })),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(cx.theme().border))
            .child(
                Button::new("page-text-close")
                    .ghost()
                    .xsmall()
                    .label(match kind {
                        PageTextKind::Header => "关闭页眉",
                        PageTextKind::Footer => "关闭页脚",
                    })
                    .tooltip("回到正文 (Esc)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.end_page_text_edit(window, cx)),
                    ),
            );
        let tools_gap = px(6.);
        let tools = match kind {
            PageTextKind::Header => div()
                .absolute()
                .left(bounds.left())
                .top(bounds.bottom() + tools_gap)
                .child(tools),
            // Above the footer: hung from a point just over it.
            PageTextKind::Footer => div()
                .absolute()
                .left(bounds.left())
                .top(bounds.top() - tools_gap)
                .h(px(0.))
                .child(div().absolute().bottom_0().left_0().child(tools)),
        };
        let align = match edit.alignment {
            Alignment::Center => TextAlign::Center,
            Alignment::Right => TextAlign::Right,
            _ => TextAlign::Left,
        };
        edit.input.update(cx, |input, cx| {
            input.set_editor_style(InputEditorStyle {
                foreground: element::ink_color(),
                muted_foreground: element::quiet_ink_color(),
                selection: element::selection_color(),
                caret: element::caret_color(),
                ..InputEditorStyle::default()
            });
            input.set_text_align(align, cx);
        });
        let input = div()
            .id("page-text-input")
            .occlude()
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .child(
                // The kit's unstyled input, in the ink of the page rather
                // than of the window's theme: the page stays white in dark
                // mode too.
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .text_size(font_size)
                    .line_height(bounds.size.height)
                    .text_color(element::ink_color())
                    .when_some(family, |input, family| input.font_family(family))
                    .child(gpui_kit::base::Input::new(&edit.input)),
            );
        Some(
            div()
                .key_context(PAGE_TEXT_CONTEXT)
                .on_action(cx.listener(Self::end_page_text_action))
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .child(input)
                .child(tools)
                .into_any_element(),
        )
    }
}

/// The height of a header or footer line on the page.
pub(super) fn page_text_height(scale: Scale) -> Pixels {
    scale.pt(layout::PAGE_TEXT_PT * 1.6)
}
