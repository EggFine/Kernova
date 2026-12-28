//! A window's open file for what works on it besides the window's own
//! commands: the AI assistant in its sidebar, and AI tools that connect to
//! Kernova.

use gpui_kit::{App, Context, Window};
use kernova_document::{Origin, RequestId, RequestState};
use kernova_editor::pdf::PdfFile;
use kernova_mcp::tools::{File, Open, PdfMarks, PreparedEdit};
use serde_json::Value;

/// Who makes an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The assistant, for a question the user asked it. All it does for one
    /// is one step to undo.
    Assistant(RequestId),
    /// An AI tool from outside Kernova, of this name.
    Agent(String),
}

impl By {
    pub(crate) fn origin(&self) -> Origin {
        match self {
            By::Assistant(_) => Origin::Ai,
            By::Agent(_) => Origin::Mcp,
        }
    }
}

/// What the title bar's undo says it does, by who made the last change.
pub(crate) fn undo_tooltip(origin: Option<Origin>) -> &'static str {
    match origin {
        Some(Origin::Mcp) => "撤销外部 AI 工具所做的修改 (Ctrl+Z)",
        Some(Origin::Ai) => "撤销 AI 助手所做的修改 (Ctrl+Z)",
        _ => "撤销 (Ctrl+Z)",
    }
}

pub(crate) trait FileWindow: Sized + 'static {
    type File: File;

    /// Puts into the file what the user typed and left there, where typing
    /// goes in only once it is done. False while they are still at it: then
    /// nothing may change under their hands.
    fn settle(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        true
    }

    /// Reject an approval if the file changed while the review was visible.
    fn file_revision(&self, cx: &App) -> kernova_document::Revision;

    /// The file, and what the user has selected in it.
    fn open_file<'a>(&'a self, cx: &'a App) -> Open<'a, Self::File>;

    /// Makes an edit prepared against the file as it is now.
    fn make_edit(
        &mut self,
        by: By,
        edit: PreparedEdit<Self::File>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, <Self::File as File>::EditError>;

    /// Whether what the assistant changed for a question can be taken back.
    fn request_state(&self, request: RequestId, cx: &App) -> RequestState;

    /// Takes it back, if it can, and says whether it did.
    fn take_back(
        &mut self,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;

    /// Who made the change that would be undone next.
    fn undo_origin(&self, cx: &App) -> Option<Origin>;

    /// Undoes the last change, as Ctrl+Z does, and leaves the focus where it
    /// is.
    fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// The file as a PDF, all of it, or why there is none.
    fn pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<PdfFile, String>;

    /// The same with the comments and tracked changes that are asked for, for
    /// a file that can have them.
    fn pdf_with(
        &mut self,
        _: PdfMarks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<PdfFile, String> {
        self.pdf(window, cx)
    }

    /// Moves the focus to the file.
    fn focus_file(&self, window: &mut Window, cx: &mut App);
}
