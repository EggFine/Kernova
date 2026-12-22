//! 页眉和页脚, the tab Word shows while a header or footer is edited: what
//! to put in it, which pages it is for, and the way back to the text.
//!
//! 插入 has its 页眉, 页脚 and 页码 as well.

use super::home::workspace_button;
use super::{Small, group};
use crate::workspace::page_setup::{cm_text, points_from_cm, typed_cm};
use crate::workspace::{InsertPicture, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use kernova_document::{Alignment, FieldKind, PageEdge, PageText};
use kernova_editor::Editor;
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Checkbox, DropdownMenu as _, Input, Menu, MenuItem};

/// What 页码's 页面顶端 and 页面底端 offer: Word's plain numbers, and the
/// one Chinese documents mostly have.
const PAGE_NUMBERS: [(&str, &str, Alignment); 5] = [
    ("靠左", "{页码}", Alignment::Left),
    ("居中", "{页码}", Alignment::Center),
    ("靠右", "{页码}", Alignment::Right),
    (
        "第 X 页，共 Y 页（居中）",
        "第 {页码} 页，共 {总页数} 页",
        Alignment::Center,
    ),
    ("- X -（居中）", "- {页码} -", Alignment::Center),
];

/// The numbers the document works out that a header can show, and what the
/// buttons for them say.
const FIELDS: [(FieldKind, &str, IconName, &str, &str); 4] = [
    (
        FieldKind::PageNumber,
        "field-page",
        IconName::Hash,
        "页码",
        "在光标处插入页码",
    ),
    (
        FieldKind::PageCount,
        "field-pages",
        IconName::Files,
        "总页数",
        "在光标处插入文档的总页数",
    ),
    (
        FieldKind::SectionPageCount,
        "field-section-pages",
        IconName::FileStack,
        "本节页数",
        "在光标处插入本节的页数",
    ),
    (
        FieldKind::SectionNumber,
        "field-section",
        IconName::ListOrdered,
        "节号",
        "在光标处插入本节是第几节",
    ),
];

/// 位置's fields: how far the header is from the top of the paper and the
/// footer from its bottom.
pub(in crate::workspace) struct PageTextPosition {
    pub(super) header: Entity<InputState>,
    footer: Entity<InputState>,
    /// What they show, in points.
    shown: [f32; 2],
    _subscriptions: Vec<Subscription>,
}

impl PageTextPosition {
    pub(in crate::workspace) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let header = cx.new(|cx| InputState::new(window, cx));
        let footer = cx.new(|cx| InputState::new(window, cx));
        let _subscriptions = [PageEdge::Header, PageEdge::Footer]
            .into_iter()
            .zip([&header, &footer])
            .map(|(edge, input)| {
                cx.subscribe_in(input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.set_page_text_distance(edge, window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_editor(window, cx);
                    }
                })
            })
            .collect();
        PageTextPosition {
            header,
            footer,
            shown: [f32::NAN; 2],
            _subscriptions,
        }
    }
}

impl Workspace {
    pub(super) fn page_text_groups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let Some(place) = self.editor.read(cx).page_text_place() else {
            return Vec::new();
        };
        let fields = h_flex().gap_1().children(FIELDS.chunks(2).map(|column| {
            ribbon_rows().children(column.iter().map(|(kind, id, icon, label, tooltip)| {
                let kind = *kind;
                let small = Small {
                    id,
                    icon: *icon,
                    label,
                    tooltip,
                };
                let button = self.labelled_button(small, cx, |_, _, _| {});
                ribbon_row().child(button.on_click(cx.listener(move |this, _, window, cx| {
                    this.editor.update(cx, |editor, cx| {
                        editor.insert_field(kind.into(), window, cx)
                    });
                    this.focus_editor(window, cx);
                })))
            }))
        }));
        let other = match place.edge {
            PageEdge::Header => PageEdge::Footer,
            PageEdge::Footer => PageEdge::Header,
        };
        let to_other = match other {
            PageEdge::Header => RibbonButton::new("go-to-header", IconName::PanelTop, "转至页眉")
                .tooltip("转至页眉：编辑这一页的页眉"),
            PageEdge::Footer => {
                RibbonButton::new("go-to-footer", IconName::PanelBottom, "转至页脚")
                    .tooltip("转至页脚：编辑这一页的页脚")
            }
        };
        let to_other = to_other.on_click(cx.listener(move |this, _, window, cx| {
            this.edit_page_text(other, window, cx);
            this.focus_editor(window, cx);
        }));
        let linked = place.linked == Some(true);
        let link = self
            .labelled_editor_button(
                Small {
                    id: "link-to-previous",
                    icon: IconName::Link2,
                    label: "链接到前一节",
                    tooltip: if place.linked.is_some() {
                        "链接到前一节：和前一节用同一个页眉或页脚，改一处两处都变"
                    } else {
                        "第一节前面没有别的节"
                    },
                },
                |editor, window, cx| {
                    let linked = editor.page_text_place().and_then(|place| place.linked);
                    if let Some(linked) = linked {
                        editor.set_page_text_linked(!linked, window, cx);
                    }
                },
                cx,
            )
            .selected(linked)
            .disabled(place.linked.is_none());
        let navigation = ribbon_rows()
            .child(ribbon_row().child(self.labelled_editor_button(
                Small {
                    id: "previous-section",
                    icon: IconName::ArrowUp,
                    label: "上一节",
                    tooltip: "上一节：转到前面一个不同的页眉或页脚",
                },
                |editor, window, cx| editor.go_to_section_page_text(false, window, cx),
                cx,
            )))
            .child(ribbon_row().child(self.labelled_editor_button(
                Small {
                    id: "next-section",
                    icon: IconName::ArrowDown,
                    label: "下一节",
                    tooltip: "下一节：转到后面一个不同的页眉或页脚",
                },
                |editor, window, cx| editor.go_to_section_page_text(true, window, cx),
                cx,
            )))
            .child(ribbon_row().child(link));
        let option = |id: &'static str,
                      label: &'static str,
                      checked: bool,
                      set: fn(&mut Editor, bool, &mut Window, &mut Context<Editor>),
                      cx: &mut Context<Self>| {
            Checkbox::new(id)
                .label(label)
                .checked(checked)
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    let on = *on;
                    this.editor
                        .update(cx, |editor, cx| set(editor, on, window, cx));
                    this.focus_editor(window, cx);
                }))
        };
        let options = ribbon_rows()
            .child(ribbon_row().child(option(
                "different-first-page",
                "首页不同",
                place.different_first_page,
                Editor::set_different_first_page,
                cx,
            )))
            .child(ribbon_row().child(option(
                "different-odd-even",
                "奇偶页不同",
                place.different_even_pages,
                Editor::set_different_even_pages,
                cx,
            )));
        vec![
            // The way back to the text folds last.
            self.page_text_group(cx).fold_order(4),
            group("page-text-insert", "插入", IconName::Hash)
                .fold_order(2)
                .child(fields)
                .child(workspace_button(
                    "page-text-picture",
                    IconName::ImagePlus,
                    "图片",
                    "插入图片，如单位的标志…",
                    cx,
                    |this, window, cx| this.choose_picture(&InsertPicture, window, cx),
                )),
            group("page-text-navigation", "导航", IconName::ArrowUpDown)
                .fold_order(3)
                .child(to_other)
                .child(navigation),
            group("page-text-options", "选项", IconName::Settings)
                .fold_order(1)
                .child(options),
            group(
                "page-text-position",
                "位置",
                IconName::AlignVerticalJustifyStart,
            )
            .fold_order(0)
            .child(self.page_text_position(window, cx)),
            group("page-text-close", "关闭", IconName::X)
                .fold_order(5)
                .child(self.large_button(
                    Small {
                        id: "close-page-text",
                        icon: IconName::X,
                        label: "关闭页眉和页脚",
                        tooltip: "关闭页眉和页脚，回到正文 (Esc)",
                    },
                    |editor, window, cx| editor.end_page_text_edit(window, cx),
                    cx,
                )),
        ]
    }

    /// 页眉和页脚: 页眉, 页脚 and 页码, on 插入 and on the tab of its own.
    pub(super) fn page_text_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let workspace = cx.entity().downgrade();
        group("header-footer", "页眉和页脚", IconName::PanelTop)
            .child(workspace_button(
                "insert-header",
                IconName::PanelTop,
                "页眉",
                "编辑页眉",
                cx,
                |this, window, cx| this.edit_page_text(PageEdge::Header, window, cx),
            ))
            .child(workspace_button(
                "insert-footer",
                IconName::PanelBottom,
                "页脚",
                "编辑页脚",
                cx,
                |this, window, cx| this.edit_page_text(PageEdge::Footer, window, cx),
            ))
            .child(
                RibbonButton::new("page-number", IconName::Hash, "页码")
                    .caret()
                    .tooltip("页码")
                    .dropdown_menu(move |menu, _, cx| page_number_menu(menu, &workspace, cx)),
            )
    }

    /// Edits the header or footer of the page the cursor is on, as
    /// double-clicking it does.
    pub(super) fn edit_page_text(
        &mut self,
        edge: PageEdge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |editor, cx| {
            let page = editor.current_page().saturating_sub(1);
            editor.edit_page_text(edge, page, window, cx)
        });
        self.focus_editor(window, cx);
    }

    /// Takes the tab along when a header is gone into or left, as Word does:
    /// to 页眉和页脚, and back to the one before.
    pub(super) fn sync_page_text_tab(&mut self, editing: bool) {
        use super::RibbonTabId::PageText;
        match (editing, self.ribbon.before_page_text) {
            (true, None) => {
                self.ribbon.before_page_text = Some(self.ribbon.tab);
                self.ribbon.tab = PageText;
            }
            (false, Some(before)) => {
                self.ribbon.before_page_text = None;
                if self.ribbon.tab == PageText {
                    self.ribbon.tab = before;
                }
            }
            _ => {}
        }
    }

    fn page_text_position(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let margins = self.editor.read(cx).page_settings().page.margins;
        let position = &mut self.ribbon.position;
        let now = [margins.header, margins.footer];
        if position.shown != now {
            position.shown = now;
            for (input, points) in [&position.header, &position.footer].into_iter().zip(now) {
                input.update(cx, |input, cx| input.set_value(cm_text(points), window, cx));
            }
        }
        let row = |label: &'static str, input: &Entity<InputState>| {
            h_flex()
                .gap_2()
                .justify_between()
                .child(div().text_sm().child(label))
                .child(
                    div().w(rems(6.25)).child(
                        Input::new(input)
                            .small()
                            .h(rems(1.75))
                            .accessibility_label(label)
                            .suffix("厘米"),
                    ),
                )
        };
        v_flex()
            .h_full()
            .gap_1()
            .justify_center()
            .child(row("页眉顶端距离", &position.header))
            .child(row("页脚底端距离", &position.footer))
    }

    /// Puts the header or footer as far from the paper's edge as typed.
    fn set_page_text_distance(
        &mut self,
        edge: PageEdge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = &self.ribbon.position;
        let (input, shown) = match edge {
            PageEdge::Header => (&position.header, position.shown[0]),
            PageEdge::Footer => (&position.footer, position.shown[1]),
        };
        let typed = input.read(cx).value();
        // What cannot be a distance goes back to what it was.
        let Some(cm) = typed_cm(&typed) else {
            self.ribbon.position.shown = [f32::NAN; 2];
            cx.notify();
            return;
        };
        if typed == cm_text(shown) || !self.editor.read(cx).is_editing_page_text() {
            return;
        }
        let points = points_from_cm(cm);
        self.editor.update(cx, |editor, cx| {
            let change = move |mut page: kernova_document::PageSetup| {
                match edge {
                    PageEdge::Header => page.margins.header = points,
                    PageEdge::Footer => page.margins.footer = points,
                }
                page
            };
            editor.change_page(change, window, cx)
        });
    }
}

/// 页码's menu.
fn page_number_menu(menu: Menu, workspace: &WeakEntity<Workspace>, cx: &App) -> Menu {
    let numbered = workspace
        .upgrade()
        .is_some_and(|this| this.read(cx).editor.read(cx).has_page_numbers());
    let item = |label: &'static str,
                run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
        let workspace = workspace.clone();
        MenuItem::new(label).on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |this, cx| run(this, window, cx));
        })
    };
    let at = |edge: PageEdge| {
        let workspace = workspace.clone();
        move |menu: Menu, _: &mut Window, _: &mut App| {
            PAGE_NUMBERS
                .iter()
                .fold(menu, |menu, (label, template, alignment)| {
                    let workspace = workspace.clone();
                    let text = PageText::from_template(template, *alignment);
                    menu.item(MenuItem::new(*label).on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            this.editor.update(cx, |editor, cx| {
                                editor.insert_page_number(edge, &text, window, cx)
                            });
                            this.focus_editor(window, cx);
                        });
                    }))
                })
        }
    };
    menu.submenu("页面顶端", at(PageEdge::Header))
        .submenu("页面底端", at(PageEdge::Footer))
        .item(item("当前位置", |this, window, cx| {
            this.editor.update(cx, |editor, cx| {
                editor.insert_field(FieldKind::PageNumber.into(), window, cx)
            });
            this.focus_editor(window, cx);
        }))
        .separator()
        .item(item("设置页码格式…", |this, window, cx| {
            this.format_page_numbers(window, cx)
        }))
        .item(
            item("删除页码", |this, window, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.remove_page_numbers(window, cx));
                this.focus_editor(window, cx);
            })
            .disabled(!numbered),
        )
}
