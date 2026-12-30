//! Keeping a copy of the unsaved workbook for after a crash, every 15
//! seconds as the document window does, and offering the copies a crash
//! left behind when a workbook window opens.

use super::{SheetFile, SheetGrid, WorkbookWindow};
use crate::recovery::{self, Autosave, CopyKind, Orphan, RecoveryDir, RecoveryInfo};
use gpui_kit::*;
use kernova_format::WorkbookFormat;
use neo_ui::Toast;
use neo_ui::grid::GridSelection;
use std::cell::RefCell;
use std::time::Duration;

/// How often an unsaved workbook is copied.
const INTERVAL: Duration = Duration::from_secs(15);

impl WorkbookWindow {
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

    /// Copies the workbook if it changed since the last copy, or removes
    /// the copy once it is saved. What is being typed in a cell is not in
    /// it yet.
    pub(super) fn autosave(&mut self, cx: &mut Context<Self>) {
        let modified = self.is_modified(cx) && !self.private_file();
        let version = self.sheet_grid(cx).revision();
        let Some(autosave) = &mut self.autosave else {
            return;
        };
        if !autosave.changed(version, modified) {
            return;
        }
        if modified {
            self.keep_copy(cx).detach();
        } else {
            let session = autosave.session();
            cx.background_spawn(async move { session.clear() }).detach();
        }
    }

    /// Copies the workbook as it is, and tells whether that went well.
    pub(super) fn keep_copy(&self, cx: &mut Context<Self>) -> Task<bool> {
        if self.private_file() {
            return Task::ready(false);
        }
        let Some(autosave) = &self.autosave else {
            return Task::ready(false);
        };
        let session = autosave.session();
        let file = self.file.as_ref();
        let info = RecoveryInfo {
            kind: CopyKind::Workbook,
            name: self.display_name(),
            file: file.map(|file| file.path.clone()),
            dropped: file.map(|file| file.dropped.clone()).unwrap_or_default(),
            saved_at: recovery::now(),
        };
        let workbook = self.sheet_grid(cx).workbook_to_save();
        cx.background_spawn(async move {
            let kept = session.save_workbook(&workbook, &info);
            if let Err(error) = &kept {
                log::warn!("could not keep a recovery copy: {error}");
            }
            kept.is_ok()
        })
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
        let book = cx.entity().downgrade();
        asked.ask(window, cx, move |answer, window, cx| {
            let Some(orphans) = orphans.borrow_mut().take() else {
                return;
            };
            if answer == 0 {
                let _ = book.update(cx, |this, cx| this.recover(orphans, window, cx));
            } else {
                orphans.into_iter().for_each(Orphan::discard);
            }
        });
    }

    /// Opens recovered copies: the first workbook in this window if it
    /// holds nothing yet, the others in windows of their own kind.
    fn recover(&mut self, mut orphans: Vec<Orphan>, window: &mut Window, cx: &mut Context<Self>) {
        let pristine = self.file.is_none() && !self.sheet_grid(cx).can_undo();
        let first = orphans
            .iter()
            .position(|orphan| orphan.info().kind == CopyKind::Workbook);
        if pristine && let Some(at) = first {
            let orphan = orphans.remove(at);
            self.recover_one(orphan, window, cx);
        }
        for orphan in orphans {
            recovery::open_in_new_window(orphan, cx);
        }
    }

    /// Puts a recovered workbook in this window, unsaved, as it was when it
    /// was last copied.
    pub(crate) fn recover_one(
        &mut self,
        orphan: Orphan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workbook = match orphan.load_workbook() {
            Ok(workbook) => workbook,
            Err(error) => {
                self.notify(
                    Toast::error(error.to_string()).title("无法恢复工作簿"),
                    window,
                    cx,
                );
                return;
            }
        };
        let info = orphan.info().clone();
        self.file = info.file.as_ref().and_then(|path| {
            Some(SheetFile {
                format: WorkbookFormat::from_path(path)?,
                path: path.clone(),
                dropped: info.dropped.clone(),
                stamp: None,
            })
        });
        self.views.clear();
        self.grid.update(cx, |grid, cx| {
            let letters = grid.delegate().letters.clone();
            let mut book = SheetGrid::new(workbook).with_letters(letters);
            book.mark_modified();
            *grid.delegate_mut() = book;
            SheetGrid::push_shape(grid, cx);
            grid.set_selection(GridSelection::cell(Default::default()), cx);
            grid.refresh(cx);
        });
        crate::agents::file_replaced(cx);
        self.sidebar.file_replaced(cx);
        let version = self.sheet_grid(cx).revision();
        match &mut self.autosave {
            Some(autosave) => autosave.adopt(orphan, version),
            None => orphan.discard(),
        }
        self.update_title(window, cx);
        self.focus_grid(window, cx);
        cx.notify();
    }
}
