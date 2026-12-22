//! The presentation window's file for the AI assistant and for AI tools
//! that connect to Kernova.

use super::{PresentationWindow, UndoEdit};
use crate::assistant::{PresentationSurface, Sidebar, SidebarHost, Surface};
use crate::file_window::{By, FileWindow};
use gpui_kit::{App, Context, Window};
use kernova_document::{Origin, RequestId, RequestState};
use kernova_editor::pdf::PdfFile;
use kernova_editor::slides_pdf::export_presentation_pdf;
use kernova_mcp::tools::{Open, PreparedEdit, PresentationSelection};
use kernova_slides::{EditError, Presentation, SlideId};
use serde_json::Value;
use std::rc::Rc;

impl FileWindow for PresentationWindow {
    type File = Presentation;

    fn settle(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.is_composing()
    }

    fn open_file<'a>(&'a self, cx: &'a App) -> Open<'a, Presentation> {
        let shown = self.shown_slide().map(|slide| slide.id);
        let selection = PresentationSelection::new(shown, self.selected_shapes())
            .slides(self.chosen_slides(cx))
            .text(self.selected_text());
        Open::new(&*self.presentation, selection)
            .file_name(self.file.as_ref().map(|_| self.display_name()))
            .modified(self.is_modified())
    }

    fn make_edit(
        &mut self,
        by: By,
        edit: PreparedEdit<Presentation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, EditError> {
        let shown = self.shown_slide().map(|slide| slide.id);
        let presentation = Rc::make_mut(&mut self.presentation);
        let (answer, transaction) = presentation.edit(by.origin(), |tx| edit.apply(tx))?;
        if !transaction.is_empty() {
            match by {
                By::Assistant(request) => self.history.record_for(request, transaction),
                By::Agent => self.history.record(transaction),
            }
            self.changed_beside(shown, window, cx);
        }
        Ok(answer)
    }

    fn request_state(&self, request: RequestId, _: &App) -> RequestState {
        self.history.request_state(request)
    }

    fn take_back(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shown = self.shown_slide().map(|slide| slide.id);
        let presentation = Rc::make_mut(&mut self.presentation);
        let taken = matches!(self.history.take_back(request, presentation), Ok(Some(_)));
        if taken {
            self.changed_beside(shown, window, cx);
        }
        taken
    }

    fn undo_origin(&self, _: &App) -> Option<Origin> {
        self.history.undo_origin()
    }

    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo(&UndoEdit, window, cx);
    }

    fn pdf(&mut self, window: &mut Window, _: &mut Context<Self>) -> Result<PdfFile, String> {
        export_presentation_pdf(&self.presentation, &self.fonts, window.text_system())
            .map_err(|error| error.to_string())
    }

    fn focus_file(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
}

impl PresentationWindow {
    /// After a change the user did not make on the slide: `shown` stays the
    /// slide shown wherever it went, and what they are typing goes on from
    /// where the text now lets it.
    fn changed_beside(
        &mut self,
        shown: Option<SlideId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_edit = None;
        self.refresh_slides(cx);
        let place = shown.and_then(|id| self.presentation.slide_index(id));
        let place = place.unwrap_or(self.current);
        if place != self.current || shown != self.shown_slide().map(|slide| slide.id) {
            self.show_slide(place, cx);
        } else {
            self.sync_notes(cx);
        }
        self.keep_caret_in_text(cx);
        self.update_title(window, cx);
        cx.notify();
    }
}

impl SidebarHost for PresentationWindow {
    fn sidebar(&mut self) -> &mut Sidebar {
        &mut self.sidebar
    }

    fn surface(&self, cx: &mut Context<Self>) -> Box<dyn Surface> {
        Box::new(PresentationSurface::new(cx.weak_entity()))
    }

    fn uncover_file(&mut self) {
        self.backstage = None;
    }
}
