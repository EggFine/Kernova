//! Tracked changes in the window: turning them on, how they show, going
//! through them, and accepting and rejecting them, as 审阅 has it in Word.

mod card;
mod describe;
#[cfg(test)]
mod tests;

pub(super) use card::ChangeCard;
pub(crate) use describe::describe;

use super::{TrackChanges, Workspace};
use crate::author;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_document::{Stamp, TrackedKind};
use kernova_editor::layout::Markup;
use kernova_editor::{Editor, Resolved};
use neo_ui::{Button, Toast};
use std::time::Duration;

/// How long the status bar says that a step is no tracked change.
const UNTRACKED_TOLD: Duration = Duration::from_secs(6);

/// Signs what is changed in `editor` with the name of the person here.
pub(super) fn sign(editor: &mut Editor) {
    editor.set_writer(|cx| Stamp::new(author::me(cx), author::now()));
}

/// What a way to show tracked changes is called, as in Word.
pub(super) fn markup_name(markup: Markup) -> &'static str {
    match markup {
        Markup::All => "所有标记",
        Markup::Simple => "简单标记",
        Markup::None => "无标记",
        Markup::Original => "原始版本",
    }
}

/// What it shows, in a few words.
pub(super) fn markup_told(markup: Markup) -> &'static str {
    match markup {
        Markup::All => "改动都标在文字里",
        Markup::Simple => "改完的样子，改过的行旁边有红线",
        Markup::None => "改完的样子，什么也不标",
        Markup::Original => "改动之前的样子，不能编辑",
    }
}

/// What accepting or rejecting a kind of change is called in a menu.
pub(super) fn kind_name(kind: TrackedKind) -> &'static str {
    match kind {
        TrackedKind::Inserted => "插入",
        TrackedKind::Deleted => "删除",
        TrackedKind::MovedAway | TrackedKind::MovedHere => "移动",
        TrackedKind::Formatted | TrackedKind::ParagraphFormatted => "格式更改",
    }
}

impl Workspace {
    /// Ctrl+Shift+E: starts or stops tracking changes.
    pub(super) fn track_changes(
        &mut self,
        _: &TrackChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |editor, cx| {
            let on = !editor.tracks_changes();
            editor.track_changes(on, window, cx);
        });
        self.update_title(window, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub(super) fn set_markup(
        &mut self,
        markup: Markup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| editor.set_markup(markup, window, cx));
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// 上一处 and 下一处: selects the next change, with its card open. All
    /// of the markup shows then, as there is nothing to see of one without.
    pub(super) fn step_change(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self.editor.update(cx, |editor, cx| {
            if !editor.tracked_changes().is_empty() {
                editor.set_markup(Markup::All, window, cx);
            }
            editor
                .step_change(forward, window, cx)
                .then(|| editor.change_here())
        });
        if let Some(change) = change.flatten() {
            self.change_card
                .update(cx, |card, cx| card.show_by_text(change, cx));
        }
        self.focus_editor(window, cx);
    }

    /// 接受 and 拒绝 on the ribbon: the change at the cursor or those in what
    /// is selected, and on to the next one. With none there it only goes to
    /// the next.
    pub(super) fn resolve_here(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resolve(Resolved::Selected, accept, window, cx);
        self.step_change(true, window, cx);
    }

    /// Accepts or rejects changes, and says so when that was the last.
    pub(super) fn resolve(
        &mut self,
        which: Resolved,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_last = self.editor.update(cx, |editor, cx| {
            let done = editor.resolve_changes(which, accept, window, cx);
            done && editor.tracked_changes().is_empty()
        });
        if is_last {
            self.notify(
                Toast::success("文档里的修订都处理完了。").key("changes-done"),
                window,
                cx,
            );
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Accepts or rejects all of them, and stops tracking.
    pub(super) fn resolve_all_and_stop(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resolve(Resolved::All, accept, window, cx);
        self.editor
            .update(cx, |editor, cx| editor.track_changes(false, window, cx));
        self.update_title(window, cx);
    }

    /// Says why nothing can be typed while the text shows as it was, and
    /// offers the way out.
    pub(super) fn tell_original(&self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = cx.weak_entity();
        let toast = Toast::info("现在看到的是改动之前的样子，不能编辑。")
            .title("正在看“原始版本”")
            .key("original-shown")
            .action("回到“所有标记”", move |_, window, cx| {
                let _ = workspace.update(cx, |this, cx| this.set_markup(Markup::All, window, cx));
            });
        self.notify(toast, window, cx);
    }

    /// Says for a while on the status bar that the last step is no tracked
    /// change. Asking about each would only be in the way.
    pub(super) fn tell_untracked(&mut self, cx: &mut Context<Self>) {
        self.untracked = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNTRACKED_TOLD).await;
            let _ = this.update(cx, |this, cx| {
                this.untracked = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn untracked_status(&self, cx: &App) -> Option<AnyElement> {
        self.untracked.as_ref()?;
        Some(
            div()
                .id("untracked-status")
                .role(Role::Status)
                .min_w_0()
                .truncate()
                .text_color(cx.theme().foreground)
                .child("这一步不会记成修订")
                .test_support()
                .into_any_element(),
        )
    }

    /// `修订：打开` on the status bar while changes are tracked, and which
    /// view shows if that is not all of them. A click turns tracking off.
    pub(super) fn tracking_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.editor.read(cx);
        editor.tracks_changes().then(|| {
            Button::new("tracking-status")
                .ghost()
                .xsmall()
                .label("修订：打开")
                .tooltip("改动正在记成修订。点一下关闭 (Ctrl+Shift+E)")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.track_changes(&TrackChanges, window, cx);
                }))
                .into_any_element()
        })
    }
}
