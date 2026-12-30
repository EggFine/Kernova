//! Keeping a copy of the unsaved document for after a crash, and offering
//! the copies a crash left behind.

use super::{FileInfo, Workspace, saving::Snapshot};
use crate::recovery::{self, CopyKind, Orphan, RecoveryDir, RecoveryInfo};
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
        if !self.modified(cx) || self.private_text() {
            cx.background_spawn(async move { session.clear() }).detach();
            return;
        }
        let snapshot = self.save_snapshot(cx);
        let info = RecoveryInfo {
            kind: CopyKind::Document,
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
            let result = match snapshot {
                Snapshot::Text(source) => {
                    source.recovery().and_then(|s| session.save_text(&s, &info))
                }
                Snapshot::Markdown(source) => session.save_markdown(&source.encode(), &info),
                Snapshot::Document(doc, _) | Snapshot::ConvertedCopy(doc) => {
                    session.save(&doc, &info)
                }
            };
            if let Err(error) = result {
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
        let (title, detail) = recovery::question(&orphans);
        let question = super::confirm::Question {
            title,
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

    /// Opens recovered copies: the first document in this window if it
    /// holds nothing yet, the others in windows of their own kind.
    fn recover(&mut self, orphans: Vec<Orphan>, window: &mut Window, cx: &mut Context<Self>) {
        let mut orphans: Vec<Orphan> = orphans;
        let pristine = self.file.is_none()
            && self.markdown.is_none()
            && !self.modified(cx)
            && self.editor.read(cx).document().plain_text().is_empty();
        let first = orphans.iter().position(|orphan| {
            matches!(
                orphan.info().kind,
                CopyKind::Document | CopyKind::Markdown | CopyKind::Text
            )
        });
        if pristine && let Some(at) = first {
            let orphan = orphans.remove(at);
            self.recover_one(orphan, window, cx);
        }
        for orphan in orphans {
            recovery::open_in_new_window(orphan, cx);
        }
    }

    pub(crate) fn recover_one(
        &mut self,
        orphan: Orphan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = if orphan.info().kind == CopyKind::Text {
            match orphan.load_text().and_then(|s| {
                serde_json::from_str::<super::text::Draft>(&s).map_err(std::io::Error::other)
            }) {
                Ok(d) => Some(d),
                Err(e) => {
                    self.notify(
                        neo_ui::Toast::error(e.to_string()).title("无法恢复文本"),
                        window,
                        cx,
                    );
                    return;
                }
            }
        } else {
            None
        };
        let raw = if orphan.info().kind == CopyKind::Markdown {
            match orphan.load_markdown() {
                Ok(raw) => Some(raw),
                Err(error) => {
                    self.notify(
                        neo_ui::Toast::error(error.to_string()).title("无法恢复 Markdown"),
                        window,
                        cx,
                    );
                    return;
                }
            }
        } else {
            None
        };
        let doc = if raw.is_some() || draft.is_some() {
            kernova_document::Document::new()
        } else {
            match orphan.load() {
                Ok(doc) => doc,
                Err(error) => {
                    self.notify(
                        neo_ui::Toast::error(error.to_string()).title("无法恢复文档"),
                        window,
                        cx,
                    );
                    return;
                }
            }
        };
        let info = orphan.info().clone();
        self.file = info.file.as_ref().and_then(|path| {
            Some(FileInfo {
                format: if draft.is_some() {
                    Format::Text
                } else {
                    Format::from_path(path)?
                },
                path: path.clone(),
                dropped: info.dropped.clone(),
                stamp: None,
            })
        });
        self.document_replaced(cx);
        self.editor.update(cx, |editor, cx| {
            editor.set_document(doc, cx);
            editor.mark_modified(cx);
        });
        if let Some(draft) = draft {
            self.restore_text(draft, window, cx);
        } else if let Some(raw) = raw {
            self.start_markdown(
                kernova_markdown::writing::Source::new(&raw),
                true,
                window,
                cx,
            );
        }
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
