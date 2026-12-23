//! What the AI assistant changes for one request: a step of its own in the
//! undo history, however many edits it takes, which can be taken back from
//! the conversation too.

use super::{Editor, EditorEvent, Selection};
use gpui_kit::{Context, Window};
use kernova_document::{EditError, Origin, RequestId, RequestState, Tx};

impl Editor {
    /// Makes an edit of the assistant's for `request`, as
    /// [`Editor::edit_document`] does. Ctrl+Z undoes everything edited for
    /// one request at once, unless the person changed something in between.
    pub fn edit_document_for<T>(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, EditError>,
    ) -> Result<T, EditError> {
        let by = Some(self.agent(cx));
        self.make_edit(Origin::Ai, by, Some(request), window, cx, f)
    }

    /// Whether what was edited for `request` can be taken back.
    pub fn request_state(&self, request: RequestId) -> RequestState {
        match self.history.request_state(request) {
            // Text being composed counts as typed after it.
            RequestState::Ready if self.composition.is_some() => RequestState::Covered,
            state => state,
        }
    }

    /// In how many places what was edited for `request` was accepted since,
    /// as tracked changes, and so stays if it is [taken
    /// back](Self::take_back).
    pub fn accepted_of(&self, request: RequestId) -> usize {
        self.doc.accepted_of(&self.history, request)
    }

    /// Undoes what was edited for `request` and leaves what was edited
    /// since, if it is [`RequestState::Ready`], and returns whether it did.
    /// That is an edit like any other, so Ctrl+Z brings it back. The cursor
    /// stays with the text it is in, and the view where it is.
    pub fn take_back(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.request_state(request) != RequestState::Ready {
            return false;
        }
        let inverse = match self.history.take_back(request, &mut self.doc) {
            Ok(Some(inverse)) => inverse,
            Ok(None) => return false,
            Err(error) => {
                log::warn!("could not take back an assistant's edits: {error}");
                return false;
            }
        };
        let before = self.selection;
        self.selection = Selection {
            anchor: inverse.map_position(&self.doc, before.anchor),
            head: inverse.map_position(&self.doc, before.head),
            upstream: false,
        };
        self.last_typing = None;
        self.last_formatting = None;
        self.goal_x = None;
        self.stepped(&inverse, window, cx);
        window.notify_text_selection_changed(&self.focus_handle);
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
        true
    }
}
