//! Keeping a copy of the unsaved document for after a crash, and offering
//! the copies a crash left behind.

use super::{FileInfo, Workspace};
use crate::recovery::{self, Orphan, RecoveryDir, RecoveryInfo};
use gpui_kit::*;
use kernova_format::Format;
use std::time::Duration;

/// How often an unsaved document is copied.
pub(super) const INTERVAL: Duration = Duration::from_secs(15);

impl Workspace {
    /// Copies the document if it changed since the last copy, or removes the
    /// copy once it is saved.
    pub(super) fn autosave(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.recovery.clone() else {
            return;
        };
        if !std::mem::take(&mut self.unsaved_edits) {
            return;
        }
        let editor = self.editor.read(cx);
        if !editor.is_modified() {
            cx.background_spawn(async move { session.clear() }).detach();
            return;
        }
        let doc = editor.document().clone();
        let info = RecoveryInfo {
            name: self.display_name(),
            file: self.file.as_ref().map(|file| file.path.clone()),
            dropped: self
                .file
                .as_ref()
                .map(|file| file.dropped.clone())
                .unwrap_or_default(),
            saved_at: recovery::now(),
        };
        cx.background_spawn(async move {
            if let Err(error) = session.save(&doc, &info) {
                log::warn!("could not keep a recovery copy: {error}");
            }
        })
        .detach();
    }

    /// Removes the copy, as when the window closes.
    pub(super) fn end_autosave(&mut self) {
        if let Some(session) = &self.recovery {
            session.clear();
        }
    }

    /// Offers to recover the documents a crash left, if there are any.
    pub(super) fn offer_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = RecoveryDir::for_user() else {
            return;
        };
        let orphans = dir.orphans();
        if orphans.is_empty() {
            return;
        }
        let list: Vec<String> = orphans
            .iter()
            .map(|orphan| {
                let info = orphan.info();
                format!(
                    "· {}（{}自动保存）",
                    info.name,
                    recovery::age(info.saved_at)
                )
            })
            .collect();
        let mut detail = vec![format!("找到 {} 份没有保存的文档：", orphans.len())];
        detail.extend(list);
        detail.push("恢复后请记得保存。放弃后这些内容将无法找回。".into());
        let question = super::confirm::Question {
            title: "Kernova 上次没有正常关闭".into(),
            detail,
            choices: vec![
                super::confirm::Choice::primary("恢复"),
                super::confirm::Choice::danger("放弃"),
            ],
            // Both answers keep something or lose it for good.
            escape: None,
        };
        let orphans = std::cell::RefCell::new(Some(orphans));
        self.ask(question, window, cx, move |this, answer, window, cx| {
            let Some(orphans) = orphans.borrow_mut().take() else {
                return;
            };
            if answer == 0 {
                this.recover(orphans, window, cx);
            } else {
                orphans.into_iter().for_each(Orphan::discard);
            }
        });
    }

    /// Opens recovered documents: the first in this window if it holds
    /// nothing yet, the others in windows of their own.
    fn recover(&mut self, orphans: Vec<Orphan>, window: &mut Window, cx: &mut Context<Self>) {
        let mut orphans = orphans.into_iter();
        let pristine = self.file.is_none()
            && !self.editor.read(cx).is_modified()
            && self.editor.read(cx).document().plain_text().is_empty();
        if pristine && let Some(orphan) = orphans.next() {
            self.recover_one(orphan, window, cx);
        }
        for orphan in orphans {
            let opening = super::open_window(cx);
            cx.spawn(async move |_, cx| {
                let (handle, workspace) = opening.await?;
                handle.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.recover_one(orphan, window, cx)
                    })
                })
            })
            .detach_and_log_err(cx);
        }
    }

    fn recover_one(&mut self, orphan: Orphan, window: &mut Window, cx: &mut Context<Self>) {
        let doc = match orphan.load() {
            Ok(doc) => doc,
            Err(error) => {
                self.notify(
                    gpui_kit::component::notification::Notification::error(error.to_string())
                        .title("无法恢复文档"),
                    window,
                    cx,
                );
                return;
            }
        };
        let info = orphan.info().clone();
        self.file = info.file.as_ref().and_then(|path| {
            Some(FileInfo {
                format: Format::from_path(path)?,
                path: path.clone(),
                dropped: info.dropped.clone(),
            })
        });
        self.mcp.document_replaced();
        self.editor.update(cx, |editor, cx| {
            editor.set_document(doc, cx);
            editor.mark_modified(cx);
        });
        // The copy becomes this window's, so it stays safe until the next one.
        match &self.recovery {
            Some(session) => {
                if let Err(error) = session.adopt(orphan) {
                    log::warn!("could not keep the recovered copy: {error}");
                }
            }
            None => orphan.discard(),
        }
        self.update_title(window, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }
}
