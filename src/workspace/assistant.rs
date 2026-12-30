//! The document window's file for the AI assistant and for AI tools that
//! connect to Kernova.

use super::{Workspace, export::document_pdf};
use crate::assistant::{Assistant, DocumentSurface, Sidebar, SidebarHost, Surface};
use crate::file_window::{By, FileWindow};
use gpui_kit::{App, Context, Subscription, WeakEntity, Window};
use kernova_document::{Document, EditError, Origin, RequestId, RequestState};
use kernova_editor::{EditBy, pdf::PdfFile};
use kernova_mcp::agent;
use kernova_mcp::tools::{Open, PdfMarks, PreparedEdit};
use serde_json::Value;

impl FileWindow for Workspace {
    type File = Document;

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.markdown.is_none() && !self.editor.read(cx).is_composing(window)
    }

    fn file_revision(&self, cx: &App) -> kernova_document::Revision {
        self.editor.read(cx).revision()
    }
    fn open_file<'a>(&'a self, cx: &'a App) -> Open<'a, Document> {
        let editor = self.editor.read(cx);
        Open::new(editor.document(), editor.selection().range())
            .file_name(self.file_name())
            .modified(self.modified(cx))
    }

    fn make_edit(
        &mut self,
        by: By,
        edit: PreparedEdit<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, EditError> {
        let origin = by.origin();
        let signed = |name: &str| EditBy {
            stamp: agent::stamp(name),
            always: false,
        };
        self.editor.update(cx, |editor, cx| match by {
            By::Assistant(request) => {
                let by = signed(agent::ASSISTANT);
                editor.edit_document_for(request, by, window, cx, |tx| edit.apply(tx))
            }
            By::Agent(name) => {
                editor.edit_document_by(origin, signed(&name), window, cx, |tx| edit.apply(tx))
            }
        })
    }

    fn request_state(&self, request: RequestId, cx: &App) -> RequestState {
        self.editor.read(cx).request_state(request)
    }

    fn take_back(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.editor
            .update(cx, |editor, cx| editor.take_back(request, window, cx))
    }

    fn undo_origin(&self, cx: &App) -> Option<Origin> {
        self.editor.read(cx).undo_origin()
    }

    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.undo_action(window, cx));
    }

    fn pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<PdfFile, String> {
        self.pdf_with(PdfMarks::default(), window, cx)
    }

    fn pdf_with(
        &mut self,
        marks: PdfMarks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PdfFile, String> {
        if self.private_text() {
            return Err("敏感文件不生成共享预览".into());
        }
        self.project_markdown(cx);
        self.editor
            .update(cx, |editor, _| document_pdf(editor, marks, window))
            .map_err(|error| error.to_string())
    }

    fn focus_file(&self, window: &mut Window, cx: &mut App) {
        self.focus_editor(window, cx);
    }
}

impl SidebarHost for Workspace {
    fn sidebar(&mut self) -> &mut Sidebar {
        &mut self.sidebar
    }

    fn surface(&self, cx: &mut Context<Self>) -> Box<dyn Surface> {
        Box::new(DocumentSurface::new(self.editor.clone(), cx.weak_entity()))
    }

    fn uncover_file(&mut self) {
        self.backstage = None;
    }

    fn tell(&self, sidebar: WeakEntity<Assistant>, cx: &mut Context<Self>) -> Subscription {
        cx.observe(&self.editor, move |_, _, cx| {
            let _ = sidebar.update(cx, |_, cx| cx.notify());
        })
    }
}

#[cfg(test)]
impl Workspace {
    pub(crate) fn editor(&self) -> &gpui_kit::Entity<kernova_editor::Editor> {
        &self.editor
    }
}
