//! 视图: 缩放, as Word has it: 100%, 单页 and 页宽.

use super::{EditorCommand, Small, group};
use crate::workspace::Workspace;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use neo_ui::ribbon::RibbonGroup;

impl Workspace {
    pub(super) fn view_groups(&mut self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let actual: EditorCommand =
            |e, w, cx| e.zoom_reset(&kernova_editor::actions::ZoomReset, w, cx);
        let one_page: EditorCommand = |e, _, cx| e.zoom_to_whole_page(cx);
        let page_width: EditorCommand = |e, _, cx| e.zoom_to_page_width(cx);
        vec![
            group("outline", "导航", IconName::FileText).child(super::home::workspace_button(
                "outline-pane",
                IconName::FileText,
                "导航窗格",
                "按标题或查找结果跳转",
                cx,
                |this, _, cx| {
                    this.navigation = if this.navigation.is_some() {
                        None
                    } else {
                        Some(0)
                    };
                    cx.notify();
                },
            )),
            group("zoom", "缩放", IconName::ZoomIn)
                .child(self.large_button(
                    Small {
                        id: "zoom-100",
                        icon: IconName::Ratio,
                        label: "100%",
                        tooltip: "显示比例 100%",
                    },
                    actual,
                    cx,
                ))
                .child(self.large_button(
                    Small {
                        id: "zoom-one-page",
                        icon: IconName::FileText,
                        label: "单页",
                        tooltip: "单页：在窗口中查看整个页面",
                    },
                    one_page,
                    cx,
                ))
                .child(self.large_button(
                    Small {
                        id: "zoom-spread",
                        icon: IconName::Grid3x3,
                        label: "双页",
                        tooltip: "并排显示同尺寸的两页",
                    },
                    |e, _, cx| e.zoom_to_spread(cx),
                    cx,
                ))
                .child(self.large_button(
                    Small {
                        id: "zoom-page-width",
                        icon: IconName::MoveHorizontal,
                        label: "页宽",
                        tooltip: "页宽：页面宽度与窗口宽度一致",
                    },
                    page_width,
                    cx,
                )),
        ]
    }
}
