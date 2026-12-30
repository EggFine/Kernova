//! The workbook window's file for the AI assistant and for AI tools that
//! connect to Kernova.

use super::{WorkbookWindow, grid};
use crate::assistant::{Sidebar, SidebarHost, Surface, WorkbookSurface};
use crate::file_window::{By, FileWindow};
use gpui_kit::{App, Context, Window};
use kernova_document::{Origin, RequestId, RequestState};
use kernova_editor::fonts::FontBook;
use kernova_editor::pdf::PdfFile;
use kernova_editor::sheet_pdf::export_workbook_pdf;
use kernova_mcp::tools::{Open, PreparedEdit, WorkbookSelection};
use kernova_sheet::{EditError, Workbook};
use neo_ui::grid::CommitMove;
use serde_json::Value;

impl FileWindow for WorkbookWindow {
    type File = Workbook;

    /// A cell left open for the sidebar takes what was typed in it, as when
    /// another cell is clicked, and the focus stays in the sidebar.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let edit = self.grid.read(cx).edit();
        if !edit.read(cx).is_editing() {
            return true;
        }
        if !self.sidebar.is_focused(window, cx) {
            return false;
        }
        let focused = window.focused(cx);
        let kept = self.grid.update(cx, |grid, cx| {
            grid.commit_edit(CommitMove::Stay, window, cx).is_ok()
        });
        if let Some(focused) = focused {
            window.focus(&focused, cx);
        }
        kept
    }

    fn file_revision(&self, cx: &App) -> kernova_document::Revision {
        self.grid.read(cx).delegate().revision()
    }
    fn open_file<'a>(&'a self, cx: &'a App) -> Open<'a, Workbook> {
        let shown = self.grid.read(cx);
        let book = shown.delegate();
        let selection = shown.selection();
        let ranges = selection.ranges().iter().copied().map(grid::to_cell_range);
        let selection = WorkbookSelection::new(
            book.sheet,
            ranges.collect(),
            grid::to_ref(selection.active()),
        );
        Open::new(&book.workbook, selection)
            .file_name(self.file.as_ref().map(|_| self.display_name()))
            .modified(book.is_modified())
    }

    fn make_edit(
        &mut self,
        by: By,
        edit: PreparedEdit<Workbook>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, EditError> {
        let (answer, activated) = self.grid.update(cx, |grid, cx| {
            let made = grid.delegate_mut().edit_by(by, |tx| edit.apply(tx))?;
            cx.notify();
            Ok::<_, EditError>(made)
        })?;
        if let Some(sheet) = activated {
            self.show_sheet(sheet, window, cx);
        }
        Ok(answer)
    }

    fn request_state(&self, request: RequestId, cx: &App) -> RequestState {
        self.sheet_grid(cx).request_state(request)
    }

    /// What was typed into a cell left open is kept first: it may be for one
    /// of those that would go.
    fn take_back(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.settle(window, cx)
            && self.grid.update(cx, |grid, cx| {
                let taken = grid.delegate_mut().take_back(request);
                cx.notify();
                taken
            })
    }

    fn undo_origin(&self, cx: &App) -> Option<Origin> {
        self.sheet_grid(cx).undo_origin()
    }

    fn undo_last(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            grid.delegate_mut().undo();
            cx.notify();
        });
    }

    fn pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<PdfFile, String> {
        if self.private_file() {
            return Err("敏感文件不生成共享预览".into());
        }
        let fonts = FontBook::new(window.text_system().all_font_names());
        let workbook = &self.sheet_grid(cx).workbook;
        export_workbook_pdf(workbook, &fonts, window.text_system())
            .map_err(|error| error.to_string())
    }

    fn focus_file(&self, window: &mut Window, cx: &mut App) {
        self.focus_grid(window, cx);
    }
}

impl SidebarHost for WorkbookWindow {
    fn sidebar(&mut self) -> &mut Sidebar {
        &mut self.sidebar
    }

    fn surface(&self, cx: &mut Context<Self>) -> Box<dyn Surface> {
        Box::new(WorkbookSurface::new(cx.weak_entity()))
    }

    fn uncover_file(&mut self) {
        self.print.backstage = None;
    }
}
