//! The window's own title bar, drawn by neo-ui as the other Neo apps draw
//! theirs: Kernova's mark and, as in Word, save, undo and redo after it, the
//! document's name in the middle, search, and the window buttons. A
//! document window has no sidebar or history, and its look follows the
//! system, so those controls are left out.

use super::{Find, SaveDocument, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::Origin;
use neo_ui::Button;
use neo_ui::neo_chrome::{NeoTitlebarCallbacks, NeoTitlebarProps, render_neo_titlebar};

/// The window options for a window that draws its own title bar.
pub(super) fn titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: Some("Kernova".into()),
        ..gpui_kit::component::TitleBar::title_bar_options()
    }
}

impl Workspace {
    pub(super) fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let (foreground, muted, primary, dark) = (
            theme.foreground,
            theme.muted_foreground,
            theme.primary,
            theme.is_dark(),
        );
        let modified = self.editor.read(cx).is_modified();
        let name = h_flex_center()
            .id("document-title")
            .min_w_0()
            .gap_1()
            .text_sm()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(foreground)
                    .child(self.display_name()),
            )
            .when(modified, |row| {
                row.child(div().flex_shrink_0().text_color(muted).child("· 已修改"))
            });
        let mark = Icon::new(IconName::FileText).size_5().text_color(primary);
        let find = Button::new("find")
            .ghost()
            .icon(IconName::Search)
            .accessibility_label("查找")
            .tooltip("查找和替换 (Ctrl+F / Ctrl+H)")
            .on_click(cx.listener(|this, _, window, cx| this.find(&Find, window, cx)));
        let editor = self.editor.read(cx);
        let (can_undo, can_redo) = (editor.can_undo(), editor.can_redo());
        let undo_tooltip = if editor.undo_origin() == Some(Origin::Mcp) {
            "撤销 MCP 所做的修改 (Ctrl+Z)"
        } else {
            "撤销 (Ctrl+Z)"
        };
        let save = Button::new("quick-save")
            .ghost()
            .icon(IconName::Save)
            .accessibility_label("保存")
            .tooltip("保存 (Ctrl+S)")
            .disabled(self.busy)
            .on_click(
                cx.listener(|this, _, window, cx| this.save_document(&SaveDocument, window, cx)),
            );
        let undo = Button::new("undo")
            .ghost()
            .icon(IconName::Undo2)
            .accessibility_label("撤销")
            .tooltip(undo_tooltip)
            .disabled(!can_undo)
            .on_click(cx.listener(|this, _, window, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.undo_action(window, cx));
                this.focus_editor(window, cx);
            }));
        let redo = Button::new("redo")
            .ghost()
            .icon(IconName::Redo2)
            .accessibility_label("重做")
            .tooltip("重做 (Ctrl+Y)")
            .disabled(!can_redo)
            .on_click(cx.listener(|this, _, window, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.redo_action(window, cx));
                this.focus_editor(window, cx);
            }));
        let props = NeoTitlebarProps::new("Kernova", mark)
            .navigation(false)
            .mode_toggle(false)
            .is_dark(dark)
            .push_left(save)
            .push_left(undo)
            .push_left(redo)
            .center(name)
            .push_right(find);
        render_neo_titlebar(props, window_buttons(cx), window, cx)
    }
}

/// On Windows and macOS the system handles the window buttons; on Linux the
/// app does, and closing asks about unsaved changes first, as a close from
/// the system does.
fn window_buttons(cx: &mut Context<Workspace>) -> NeoTitlebarCallbacks {
    if !cfg!(target_os = "linux") {
        return NeoTitlebarCallbacks::new();
    }
    let workspace = cx.entity().downgrade();
    NeoTitlebarCallbacks::new()
        .on_minimize(|window, _| window.minimize_window())
        .on_maximize(|window, _| window.zoom_window())
        .on_close(move |window, cx| {
            let close = workspace
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true);
            if close {
                window.remove_window();
            }
        })
}

fn h_flex_center() -> Div {
    div().flex().flex_row().items_center().justify_center()
}
