//! The window's own title bar, drawn by neo-ui as the other Neo apps draw
//! theirs: Kernova's mark and, as in Word, save, undo and redo after it, the
//! document's name in the middle, search, and the window buttons. A
//! document window has no sidebar or history, and its look follows the
//! system, so those controls are left out.

use super::{Find, SaveDocument, Workspace};
use crate::file_window::undo_tooltip;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use neo_ui::Button;
use neo_ui::chrome::Titlebar;

/// The window options for a window that draws its own title bar.
pub(crate) fn titlebar_options() -> TitlebarOptions {
    TitlebarOptions {
        title: Some("Kernova".into()),
        ..gpui_kit::component::TitleBar::title_bar_options()
    }
}

impl Workspace {
    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let theme = cx.theme();
        let (foreground, muted) = (theme.foreground, theme.muted_foreground);
        let modified = self.modified(cx);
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
                row.child(div().flex_shrink_0().text_color(muted).child("已修改"))
            });
        let mark = crate::assets::app_icon().size_5();
        let find = Button::new("find")
            .ghost()
            .icon(IconName::Search)
            .accessibility_label("查找")
            .tooltip("查找和替换 (Ctrl+F / Ctrl+H)")
            .on_click(cx.listener(|this, _, window, cx| {
                if this.markdown.is_some() {
                    this.search_source(false, window, cx);
                } else {
                    this.find(&Find, window, cx)
                }
            }));
        let editor = self.editor.read(cx);
        let (can_undo, can_redo) = if self.markdown.is_some() {
            (true, true)
        } else {
            (editor.can_undo(), editor.can_redo())
        };
        let undo_tooltip = undo_tooltip(editor.undo_origin());
        let save = Button::new("quick-save")
            .ghost()
            .icon(IconName::Save)
            .accessibility_label("保存")
            .tooltip(crate::shortcuts::tip(1, "保存", cx))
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
                if this.markdown.is_some() {
                    this.markdown_history(true, window, cx);
                    return;
                }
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
                if this.markdown.is_some() {
                    this.markdown_history(false, window, cx);
                    return;
                }
                this.editor
                    .update(cx, |editor, cx| editor.redo_action(window, cx));
                this.focus_editor(window, cx);
            }));
        let assistant = self.sidebar.button(cx);
        let titlebar = Titlebar::new("Kernova", mark)
            .navigation(false)
            .mode_toggle(false)
            .push_left(save)
            .push_left(undo)
            .push_left(redo)
            .center(name)
            .push_right(find)
            .when(self.markdown.is_none(), |bar| bar.push_right(assistant));
        window_buttons(titlebar, cx)
    }
}

/// On Windows and macOS the system handles the window buttons; on Linux the
/// app does, and closing asks about unsaved changes first, as a close from
/// the system does.
fn window_buttons(titlebar: Titlebar, cx: &mut Context<Workspace>) -> Titlebar {
    if !cfg!(target_os = "linux") {
        return titlebar;
    }
    let workspace = cx.entity().downgrade();
    titlebar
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
