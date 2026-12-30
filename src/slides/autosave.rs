//! Keeping a copy of the unsaved presentation for after a crash, every 15
//! seconds as the document window does, and offering the copies a crash
//! left behind when a presentation window opens.

use super::{PresentationWindow, SlidesFile};
use crate::recovery::{self, Autosave, CopyKind, Orphan, RecoveryDir, RecoveryInfo};
use gpui_kit::*;
use kernova_format::PresentationFormat;
use neo_ui::Toast;
use std::cell::RefCell;
use std::time::Duration;

/// How often an unsaved presentation is copied.
const INTERVAL: Duration = Duration::from_secs(15);

impl PresentationWindow {
    /// Starts keeping copies in the user's recovery directory, and offers
    /// the copies a crash left. Tests keep none.
    pub(super) fn start_autosave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        self.autosave = Autosave::start(RecoveryDir::for_user());
        if self.autosave.is_none() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(INTERVAL).await;
                if this.update(cx, |this, cx| this.autosave(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.defer_in(window, Self::offer_recovery);
    }

    /// Copies the presentation if it changed since the last copy, or
    /// removes the copy once it is saved.
    pub(super) fn autosave(&mut self, cx: &mut Context<Self>) {
        let modified = self.is_modified() && !self.private_file();
        let info = RecoveryInfo {
            kind: CopyKind::Presentation,
            name: self.display_name(),
            file: self.file.as_ref().map(|file| file.path.clone()),
            dropped: self
                .file
                .as_ref()
                .map(|file| file.dropped.clone())
                .unwrap_or_default(),
            saved_at: recovery::now(),
        };
        let revision = self.history.revision();
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        if !autosave.changed(revision, modified) {
            return;
        }
        let session = autosave.session();
        if !modified {
            cx.background_spawn(async move { session.clear() }).detach();
            return;
        }
        let presentation = (*self.presentation).clone();
        cx.background_spawn(async move {
            if let Err(error) = session.save_presentation(&presentation, &info) {
                log::warn!("could not keep a recovery copy: {error}");
            }
        })
        .detach();
    }

    /// Offers to recover the files a crash left, if there are any.
    pub(super) fn offer_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(autosave) = &self.autosave else {
            return;
        };
        let orphans = autosave.orphans();
        if orphans.is_empty() {
            return;
        }
        let (title, detail) = recovery::question(&orphans);
        let asked = detail
            .into_iter()
            .fold(neo_ui::Question::new(title), |asked, line| {
                asked.detail(line)
            })
            .primary("恢复")
            .danger("放弃")
            // Both answers keep something or lose it for good.
            .w(px(440.));
        let orphans = RefCell::new(Some(orphans));
        let shown = cx.entity().downgrade();
        asked.ask(window, cx, move |answer, window, cx| {
            let Some(orphans) = orphans.borrow_mut().take() else {
                return;
            };
            if answer == 0 {
                let _ = shown.update(cx, |this, cx| this.recover(orphans, window, cx));
            } else {
                orphans.into_iter().for_each(Orphan::discard);
            }
        });
    }

    /// Opens recovered copies: the first presentation in this window if it
    /// holds nothing yet, the others in windows of their own kind.
    fn recover(&mut self, mut orphans: Vec<Orphan>, window: &mut Window, cx: &mut Context<Self>) {
        let pristine = self.file.is_none()
            && !self.history.can_undo()
            && !self.history.can_redo()
            && !self.is_modified();
        let first = orphans
            .iter()
            .position(|orphan| orphan.info().kind == CopyKind::Presentation);
        if pristine && let Some(at) = first {
            let orphan = orphans.remove(at);
            self.recover_one(orphan, window, cx);
        }
        for orphan in orphans {
            recovery::open_in_new_window(orphan, cx);
        }
    }

    /// Puts a recovered presentation in this window, unsaved, as it was
    /// when it was last copied.
    pub(crate) fn recover_one(
        &mut self,
        orphan: Orphan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let presentation = match orphan.load_presentation() {
            Ok(presentation) => presentation,
            Err(error) => {
                self.notify(
                    Toast::error(error.to_string()).title("无法恢复演示文稿"),
                    window,
                    cx,
                );
                return;
            }
        };
        let info = orphan.info().clone();
        self.file = info.file.as_ref().and_then(|path| {
            Some(SlidesFile {
                format: PresentationFormat::from_path(path)?,
                path: path.clone(),
                dropped: info.dropped.clone(),
                stamp: None,
            })
        });
        self.replace(presentation, cx);
        // Not saved in any state the history has.
        self.saved_revision = None;
        let revision = self.history.revision();
        match &mut self.autosave {
            Some(autosave) => autosave.adopt(orphan, revision),
            None => orphan.discard(),
        }
        self.fit_to_window(cx);
        self.update_title(window, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }
}
