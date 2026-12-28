//! What the workbook window's and the presentation window's sides of the
//! assistant share: a part of the file that a question may work on, the
//! tools held to it, and what the model was shown.

use super::surface::{Ran, Step, StepKind, arguments};
use crate::file_window::{By, FileWindow};
use gpui_kit::{App, WeakEntity, Window};
use kernova_ai::ToolCall;
use kernova_document::{RequestId, RequestState};
use kernova_mcp::tools::{File, Open, Prepared, Scope, prepare_within};
use serde_json::{Value, json};

/// The most characters of a file that go along whole. The model reads the
/// rest with its tools.
const MOST: usize = 30_000;
/// The same for a model without tools, which can read no more than this.
const MOST_WITHOUT_TOOLS: usize = 100_000;

pub(super) fn most(tools: bool) -> usize {
    if tools { MOST } else { MOST_WITHOUT_TOOLS }
}

type Selection<W> = <<W as FileWindow>::File as File>::Selection;

pub(super) struct Side<W: FileWindow, P> {
    window: WeakEntity<W>,
    /// What the question being answered may read and change; `None` when
    /// nothing was brought along.
    part: Option<P>,
    /// What was selected when it was asked.
    selection: Option<Selection<W>>,
    /// What the model was last shown of the file.
    shown: Option<Value>,
}

/// What is said of the tools for a kind of file.
pub(super) struct Talk<F: File> {
    /// To the model, when nothing was brought along.
    pub not_brought: &'static str,
    /// To the model, when the user wants an answer only.
    pub answer_only: &'static str,
    /// To the user, of a tool that read: its name, arguments and answer.
    pub read: fn(&str, &Value, &Value, &F) -> String,
    /// To the user, of one that made a change.
    pub edit: fn(&Done<'_, F>) -> String,
    /// Puts an answer worked out on a part right for the whole file.
    pub mend: fn(&mut Value, &F),
}

/// A change a tool made.
pub(super) struct Done<'a, F> {
    pub tool: &'a str,
    pub args: &'a Value,
    pub answer: &'a Value,
    pub before: &'a F,
    pub after: &'a F,
}

impl<W: FileWindow, P: Scope<W::File>> Side<W, P> {
    pub fn new(window: WeakEntity<W>) -> Self {
        Side {
            window,
            part: None,
            selection: None,
            shown: None,
        }
    }

    /// The open file as it is now.
    pub fn with_file<R>(&self, cx: &App, f: impl FnOnce(&Open<'_, W::File>) -> R) -> Option<R> {
        let window = self.window.upgrade()?;
        Some(f(&window.read(cx).open_file(cx)))
    }

    /// Holds the tools to a part of the file from here on.
    pub fn hold(&mut self, part: Option<P>, cx: &App) {
        self.selection = self.with_file(cx, |open| open.selection().clone());
        self.part = part;
    }

    /// What a tool that reads answers, within the part.
    pub fn read(&self, tool: &str, args: Value, cx: &App) -> Option<Value> {
        let part = self.part.as_ref()?;
        let prepared = self.with_file(cx, |open| prepare_within(part, tool, &args, open))?;
        match prepared {
            Ok(Prepared::Read(answer)) => Some(answer),
            _ => None,
        }
    }

    /// Puts `content` along, or says it is what the model was shown last.
    pub fn show(&mut self, content: Value) -> Value {
        if self.shown.as_ref() == Some(&content) {
            return json!({ "same_as_before": true });
        }
        self.shown = Some(content.clone());
        content
    }

    pub fn forget(&mut self) {
        self.shown = None;
    }

    pub fn proposal(
        &self,
        call: &ToolCall,
        talk: &Talk<W::File>,
        cx: &App,
    ) -> Option<super::review::Proposal>
    where
        W::File: super::review::Difference,
    {
        let args = arguments::<W::File>(call).ok()?;
        let host = self.window.upgrade()?;
        let source = host.read(cx);
        let open = source.open_file(cx);
        let open = match &self.selection {
            Some(s) => open.selecting(s.clone()),
            None => open,
        };
        let Prepared::Edit(edit) =
            prepare_within(self.part.as_ref()?, &call.name, &args, &open).ok()?
        else {
            return None;
        };
        let before = open.content();
        let mut after = before.clone();
        let mut answer = after.make(edit).ok()?;
        (talk.mend)(&mut answer, &after);
        let text = (talk.edit)(&Done {
            tool: &call.name,
            args: &args,
            answer: &answer,
            before,
            after: &after,
        });
        Some(super::review::Proposal::new(
            source.file_revision(cx),
            &text,
            &args,
            before,
            &after,
        ))
    }
    pub fn run(
        &mut self,
        call: &ToolCall,
        may_edit: bool,
        request: RequestId,
        talk: &Talk<W::File>,
        window: &mut Window,
        cx: &mut App,
    ) -> Ran {
        let args = match arguments::<W::File>(call) {
            Ok(args) => args,
            Err(refused) => return refused,
        };
        let Some(part) = &mut self.part else {
            return Ran::refused(talk.not_brought);
        };
        let Some(file_window) = self.window.upgrade() else {
            return Ran::refused("The user closed the file.");
        };
        // A call that names no sheet means the one that was shown when the
        // user asked, wherever they have gone since.
        let open = file_window.read(cx).open_file(cx);
        let before = open.content().clone();
        let selected = open.selection().clone();
        let open = match &self.selection {
            Some(selection) => open.selecting(selection.clone()),
            None => open,
        };
        let edit = match prepare_within(part, &call.name, &args, &open) {
            Err(error) => return Ran::refused(error.message()),
            Ok(Prepared::Read(mut answer)) => {
                (talk.mend)(&mut answer, &before);
                return Ran {
                    step: Some(Step {
                        kind: StepKind::Read,
                        said: (talk.read)(&call.name, &args, &answer, &before).into(),
                    }),
                    outcome: Ok(answer.to_string()),
                };
            }
            Ok(Prepared::Edit(edit)) => edit,
            Ok(Prepared::Undo | Prepared::ExportPdf { .. }) => {
                return Ran::refused("That is the user's to do.");
            }
        };
        if !may_edit {
            return Ran::refused(talk.answer_only);
        }
        let made = file_window.update(cx, |file_window, cx| {
            file_window.make_edit(By::Assistant(request), edit, window, cx)
        });
        let mut answer = match made {
            Ok(answer) => answer,
            Err(error) => {
                return Ran::refused(format!(
                    "The change could not be made ({error}). Read the file again and retry."
                ));
            }
        };
        // The next question shows it as it is then, changed back or not.
        self.shown = None;
        let open = file_window.read(cx).open_file(cx);
        let after = open.content();
        part.grow(&before, after);
        // The change may have taken the user to another sheet.
        if *open.selection() != selected {
            self.selection = Some(open.selection().clone());
        }
        (talk.mend)(&mut answer, after);
        let done = Done {
            tool: &call.name,
            args: &args,
            answer: &answer,
            before: &before,
            after,
        };
        Ran {
            step: Some(Step {
                kind: StepKind::Edit,
                said: (talk.edit)(&done).into(),
            }),
            outcome: Ok(answer.to_string()),
        }
    }

    pub fn settle(&self, window: &mut Window, cx: &mut App) -> bool {
        self.window
            .update(cx, |file, cx| file.settle(window, cx))
            .unwrap_or(true)
    }

    pub fn request_state(&self, request: RequestId, cx: &App) -> RequestState {
        self.window
            .upgrade()
            .map_or(RequestState::Absent, |window| {
                window.read(cx).request_state(request, cx)
            })
    }

    pub fn take_back(&mut self, request: RequestId, window: &mut Window, cx: &mut App) -> bool {
        self.window
            .update(cx, |file, cx| file.take_back(request, window, cx))
            .unwrap_or(false)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(file) = self.window.upgrade() {
            file.update(cx, |file, cx| file.focus_file(window, cx));
        }
    }
}
