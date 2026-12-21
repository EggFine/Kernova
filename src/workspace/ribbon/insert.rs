//! 插入: 页面, 表格, 插图, 链接 and 页眉和页脚, as Word lays them out.

use super::home::workspace_button;
use super::{EditorCommand, Small, group};
use crate::workspace::{InsertLink, InsertPicture, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_document::{Alignment, HeaderFooter, PagePart, PageText};
use kernova_editor::{Formatting, PageTextKind};
use neo_ui::ribbon::{RibbonButton, RibbonGroup};

/// The rows and columns the insert-table grid offers, as Word's does.
const TABLE_GRID: (usize, usize) = (8, 10);

/// Where 页码 puts the page number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum PageNumberAt {
    /// 页面顶端: the header.
    Top,
    /// 页面底端: the footer.
    Bottom,
}

/// The header and footer with a page number, centred, in place of the
/// header's or the footer's text, as Word's 页面顶端 and 页面底端 put one.
pub(in crate::workspace) fn with_page_number(
    mut header_footer: HeaderFooter,
    at: PageNumberAt,
) -> HeaderFooter {
    let number = PageText {
        parts: vec![PagePart::PageNumber],
        alignment: Alignment::Center,
    };
    match at {
        PageNumberAt::Top => header_footer.header = Some(number),
        PageNumberAt::Bottom => header_footer.footer = Some(number),
    }
    header_footer
}

/// The header and footer without their page numbers, as Word's 删除页码
/// leaves them: the rest of their text stays, and an empty one goes.
pub(in crate::workspace) fn without_page_numbers(mut header_footer: HeaderFooter) -> HeaderFooter {
    let strip = |text: Option<PageText>| {
        text.map(|mut text| {
            text.parts.retain(|part| *part != PagePart::PageNumber);
            text
        })
    };
    header_footer.header = strip(header_footer.header);
    header_footer.footer = strip(header_footer.footer);
    header_footer.normalized()
}

/// Whether the header or the footer shows a page number.
fn has_page_numbers(header_footer: &HeaderFooter) -> bool {
    [&header_footer.header, &header_footer.footer]
        .into_iter()
        .flatten()
        .any(|text| text.parts.contains(&PagePart::PageNumber))
}

impl Workspace {
    pub(super) fn insert_groups(
        &mut self,
        formatting: &Formatting,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let page_break: EditorCommand = |e, w, cx| e.insert_page_break_action(w, cx);
        vec![
            group("pages", "页面", IconName::FilePlus).child(self.large_button(
                Small {
                    id: "insert-page-break",
                    icon: IconName::SeparatorHorizontal,
                    label: "分页",
                    tooltip: "插入分页符 (Ctrl+Enter)",
                },
                page_break,
                cx,
            )),
            group("tables", "表格", IconName::Table).child(self.table_picker(formatting, cx)),
            group("illustrations", "插图", IconName::Image).child(workspace_button(
                "insert-picture",
                IconName::ImagePlus,
                "图片",
                "插入图片…",
                cx,
                |this, window, cx| this.choose_picture(&InsertPicture, window, cx),
            )),
            group("links", "链接", IconName::Link).child(workspace_button(
                "insert-link",
                IconName::Link,
                "链接",
                "添加超链接 (Ctrl+K)",
                cx,
                |this, window, cx| this.insert_link(&InsertLink, window, cx),
            )),
            self.header_footer_group(cx),
        ]
    }

    fn header_footer_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let workspace = cx.entity().downgrade();
        let numbered = has_page_numbers(self.editor.read(cx).document().header_footer());
        group("header-footer", "页眉和页脚", IconName::PanelTop)
            .child(workspace_button(
                "insert-header",
                IconName::PanelTop,
                "页眉",
                "编辑页眉",
                cx,
                |this, window, cx| this.edit_page_text(PageTextKind::Header, window, cx),
            ))
            .child(workspace_button(
                "insert-footer",
                IconName::PanelBottom,
                "页脚",
                "编辑页脚",
                cx,
                |this, window, cx| this.edit_page_text(PageTextKind::Footer, window, cx),
            ))
            .child(
                RibbonButton::new("page-number", IconName::Hash, "页码")
                    .caret()
                    .tooltip("页码")
                    .dropdown_menu(move |menu, _, _| {
                        let item =
                            |label: &'static str, change: fn(HeaderFooter) -> HeaderFooter| {
                                let workspace = workspace.clone();
                                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                    let _ = workspace.update(cx, |this, cx| {
                                        this.change_header_footer(change, window, cx)
                                    });
                                })
                            };
                        menu.item(item("页面顶端", |hf| {
                            with_page_number(hf, PageNumberAt::Top)
                        }))
                        .item(item("页面底端", |hf| {
                            with_page_number(hf, PageNumberAt::Bottom)
                        }))
                        .separator()
                        .item(item("删除页码", without_page_numbers).disabled(!numbered))
                    }),
            )
    }

    /// Edits the header or footer of the page the cursor is on, as
    /// double-clicking it does.
    fn edit_page_text(&mut self, kind: PageTextKind, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.editor.read(cx).current_page().saturating_sub(1);
        self.editor.update(cx, |editor, cx| {
            editor.edit_page_text(kind, page, window, cx)
        });
    }

    /// Changes the header and footer as one step to undo.
    fn change_header_footer(
        &mut self,
        change: fn(HeaderFooter) -> HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.editor.read(cx).document();
        let page = *doc.page();
        let header_footer = change(doc.header_footer().clone());
        self.editor.update(cx, |editor, cx| {
            editor.set_page_layout(page, header_footer, window, cx)
        });
        self.focus_editor(window, cx);
    }

    /// The insert-table button and its grid: pointing at a square picks a
    /// table that size, clicking inserts it.
    fn table_picker(&self, formatting: &Formatting, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.format.table_picker_open;
        let (rows, columns) = self.format.table_size;
        let theme = cx.theme();
        let squares = (0..TABLE_GRID.0).map(|row| {
            h_flex()
                .gap(px(2.))
                .children((0..TABLE_GRID.1).map(|column| {
                    let size = (row + 1, column + 1);
                    let picked = row < rows && column < columns;
                    KitButton::new(ElementId::NamedInteger(
                        "table-size".into(),
                        (row * TABLE_GRID.1 + column) as u64,
                    ))
                    .ghost()
                    .p_0()
                    .size(px(16.))
                    .child(
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(if picked { theme.primary } else { theme.border })
                            .bg(if picked {
                                theme.primary.opacity(0.25)
                            } else {
                                theme.background
                            }),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.format.table_size != size {
                            this.format.table_size = size;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.format.table_picker_open = false;
                        this.format.table_size = (0, 0);
                        this.editor.update(cx, |editor, cx| {
                            editor.insert_table(size.0, size.1, window, cx)
                        });
                        this.focus_editor(window, cx);
                    }))
                }))
        });
        let title = if rows == 0 {
            "插入表格".to_owned()
        } else {
            format!("{rows} 行 × {columns} 列")
        };
        Popover::new("insert-table")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.format.table_picker_open = *open;
                this.format.table_size = (0, 0);
                cx.notify();
            }))
            .trigger(
                RibbonButton::new("insert-table-button", IconName::Table, "表格")
                    .caret()
                    .tooltip(if formatting.table.is_some() {
                        "表格里不能再插入表格"
                    } else {
                        "添加表格"
                    })
                    .disabled(formatting.table.is_some())
                    .selected(open),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(div().pb_1().text_sm().child(title))
                    .children(squares),
            )
    }
}
