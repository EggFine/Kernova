//! 布局: 页面设置, as Word has it: margins, orientation, paper and breaks,
//! and its launcher for the 页面设置 dialog.

use super::group;
use crate::workspace::page_setup::cm_text;
use crate::workspace::{EditPageSetup, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;
use kernova_document::{Margins, PageSetup, PaperSize};
use neo_ui::ribbon::{RibbonButton, RibbonGroup};

/// One of Word's margin presets: top, bottom, left and right in points,
/// whole inches and their halves and quarters as Word defines them, and
/// the centimetres its gallery shows for them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::workspace) struct MarginPreset {
    pub(in crate::workspace) name: &'static str,
    pub(in crate::workspace) top: f32,
    pub(in crate::workspace) bottom: f32,
    pub(in crate::workspace) left: f32,
    pub(in crate::workspace) right: f32,
    /// The gallery's line: Word's own, which rounds 1.25 inches to 3.18
    /// cm though its page setup shows 3.17.
    shown: [&'static str; 4],
}

/// Word's 常规, 窄, 中等 and 宽, as Chinese Word lists them. 常规 is what a
/// new document has.
pub(in crate::workspace) const MARGIN_PRESETS: [MarginPreset; 4] = [
    MarginPreset {
        name: "常规",
        top: 72.0,
        bottom: 72.0,
        left: 90.0,
        right: 90.0,
        shown: ["2.54", "2.54", "3.18", "3.18"],
    },
    MarginPreset {
        name: "窄",
        top: 36.0,
        bottom: 36.0,
        left: 36.0,
        right: 36.0,
        shown: ["1.27", "1.27", "1.27", "1.27"],
    },
    MarginPreset {
        name: "中等",
        top: 72.0,
        bottom: 72.0,
        left: 54.0,
        right: 54.0,
        shown: ["2.54", "2.54", "1.91", "1.91"],
    },
    MarginPreset {
        name: "宽",
        top: 72.0,
        bottom: 72.0,
        left: 144.0,
        right: 144.0,
        shown: ["2.54", "2.54", "5.08", "5.08"],
    },
];

impl MarginPreset {
    /// The page with these margins; the header's and footer's distances
    /// from the edge stay.
    pub(in crate::workspace) fn apply(&self, page: PageSetup) -> PageSetup {
        PageSetup {
            margins: Margins {
                top: self.top,
                bottom: self.bottom,
                left: self.left,
                right: self.right,
                ..page.margins
            },
            ..page
        }
    }

    /// Whether the page's margins are these, to the twip Word keeps them in.
    pub(in crate::workspace) fn matches(&self, page: &PageSetup) -> bool {
        let close = |points: f32, preset: f32| (points - preset).abs() < 0.05;
        let m = page.margins;
        close(m.top, self.top)
            && close(m.bottom, self.bottom)
            && close(m.left, self.left)
            && close(m.right, self.right)
    }

    /// The menu's line: its name and its margins, as Word's gallery shows
    /// them.
    fn label(&self) -> String {
        let [top, bottom, left, right] = self.shown;
        format!(
            "{}　上: {top} 厘米 下: {bottom} 厘米 左: {left} 厘米 右: {right} 厘米",
            self.name
        )
    }
}

/// A paper's line in the 纸张大小 menu: its name and its size.
fn paper_label(paper: &PaperSize) -> String {
    format!(
        "{}　{} 厘米 × {} 厘米",
        paper.name(),
        cm_text(paper.width()),
        cm_text(paper.height())
    )
}

impl Workspace {
    pub(super) fn layout_groups(&mut self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let page = *self.editor.read(cx).document().page();
        let editor = self.editor.clone();
        let workspace = cx.entity().downgrade();
        let set_page = move |change: Box<dyn Fn(PageSetup) -> PageSetup>| {
            let editor = editor.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| {
                    let page = change(*editor.document().page());
                    editor.set_page_setup(page, window, cx);
                    window.focus(&editor.focus_handle(cx), cx);
                });
            }
        };
        let open_dialog = {
            let workspace = workspace.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = workspace.update(cx, |this, cx| {
                    this.edit_page_setup(&EditPageSetup, window, cx)
                });
            }
        };

        let margins = {
            let set_page = set_page.clone();
            let open_dialog = open_dialog.clone();
            RibbonButton::new("margins", IconName::Proportions, "页边距")
                .caret()
                .tooltip("调整页边距")
                .dropdown_menu(move |menu, _, _| {
                    let menu = MARGIN_PRESETS.iter().fold(menu, |menu, preset| {
                        let preset = *preset;
                        menu.item(
                            PopupMenuItem::new(preset.label())
                                .checked(preset.matches(&page))
                                .on_click(set_page(Box::new(move |page| preset.apply(page)))),
                        )
                    });
                    menu.separator()
                        .item(PopupMenuItem::new("自定义页边距…").on_click(open_dialog.clone()))
                })
        };
        let orientation = {
            let set_page = set_page.clone();
            RibbonButton::new("orientation", IconName::RectangleVertical, "纸张方向")
                .caret()
                .tooltip("更改页面方向")
                .dropdown_menu(move |menu, _, _| {
                    menu.item(
                        PopupMenuItem::new("纵向")
                            .checked(!page.is_landscape())
                            .on_click(set_page(Box::new(|page| page.with_landscape(false)))),
                    )
                    .item(
                        PopupMenuItem::new("横向")
                            .checked(page.is_landscape())
                            .on_click(set_page(Box::new(|page| page.with_landscape(true)))),
                    )
                })
        };
        let size = {
            let set_page = set_page.clone();
            let open_dialog = open_dialog.clone();
            RibbonButton::new("paper-size", IconName::File, "纸张大小")
                .caret()
                .tooltip("选择页面大小")
                .dropdown_menu(move |menu, _, _| {
                    let current = page.paper_size();
                    let menu = PaperSize::ALL.iter().fold(menu, |menu, paper| {
                        let paper = *paper;
                        menu.item(
                            PopupMenuItem::new(paper_label(&paper))
                                .checked(current == Some(paper))
                                .on_click(set_page(Box::new(move |page| page.with_paper(paper)))),
                        )
                    });
                    menu.separator()
                        .item(PopupMenuItem::new("其他纸张大小…").on_click(open_dialog.clone()))
                })
        };
        let breaks = {
            let editor = self.editor.clone();
            RibbonButton::new("breaks", IconName::SeparatorHorizontal, "分隔符")
                .caret()
                .tooltip("插入分页符")
                .dropdown_menu(move |menu, _, _| {
                    let editor = editor.clone();
                    menu.label("分页符")
                        .item(PopupMenuItem::new("分页符 (Ctrl+Enter)").on_click(
                            move |_, window, cx| {
                                editor.update(cx, |editor, cx| {
                                    editor.insert_page_break_action(window, cx);
                                    window.focus(&editor.focus_handle(cx), cx);
                                })
                            },
                        ))
                })
        };
        vec![
            group("page-setup", "页面设置", IconName::Proportions)
                .launcher("页面设置", open_dialog)
                .child(margins)
                .child(orientation)
                .child(size)
                .child(breaks),
        ]
    }
}
