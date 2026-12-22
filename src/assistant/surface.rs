//! What the sidebar needs of the window it is in, whichever kind of file
//! that shows.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString, Window};
use kernova_ai::{ToolCall, ToolSpec};
use kernova_document::{RequestId, RequestState};

/// What of the file goes along with a question, which is also all the model
/// may read and change to answer it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Bring {
    /// What is selected, or everything while nothing is.
    #[default]
    Selected,
    Everything,
    Nothing,
}

/// How a question is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mode {
    /// The model has the tools: without them it reads no more than what
    /// goes along.
    pub tools: bool,
    /// It may change the file with them.
    pub edits: bool,
}

/// What went along with one question.
pub(super) struct Brought {
    /// For the model: JSON, or nothing.
    pub context: Option<String>,
    /// For the user, under their words: 选中的 3 段，共 120 个字.
    pub said: SharedString,
}

/// What a tool call did, in a line of the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub kind: StepKind,
    pub said: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepKind {
    Read,
    Edit,
}

impl StepKind {
    pub fn icon(self) -> IconName {
        match self {
            StepKind::Read => IconName::Eye,
            StepKind::Edit => IconName::Pencil,
        }
    }
}

/// What came of a tool call.
pub(super) struct Ran {
    /// For the model: the answer, or why the call was refused.
    pub outcome: Result<String, String>,
    /// For the user; nothing for a call that was refused, which the model
    /// sets right by itself.
    pub step: Option<Step>,
}

impl Ran {
    pub fn refused(why: impl Into<String>) -> Self {
        Ran {
            outcome: Err(why.into()),
            step: None,
        }
    }
}

/// A way to start a conversation: what the button says and what it writes
/// in the box, for the user to send or to change first.
pub(super) struct Starter {
    pub icon: IconName,
    pub label: &'static str,
    pub prompt: &'static str,
}

/// The file in the window, as the assistant works on it.
pub(super) trait Surface {
    /// What people call it: 文档.
    fn noun(&self) -> &'static str;

    fn starters(&self, cx: &App) -> &'static [Starter];

    /// What the model is told of the file and its tools, once for a whole
    /// conversation.
    fn prompt(&self) -> &'static str;

    /// The tools that stay inside the open file. The same ones for a whole
    /// conversation; what they may touch is up to [`Surface::bring`].
    fn tools(&self) -> Vec<ToolSpec>;

    /// How much is selected, such as 3 段; nothing when nothing is.
    fn selected(&self, cx: &App) -> Option<SharedString>;

    /// Works out what goes along with the question being asked, and from
    /// then on holds the tools to it.
    fn bring(&mut self, bring: Bring, mode: Mode, cx: &App) -> Brought;

    /// Forgets what the model was shown, so that all of it goes along with
    /// the next question.
    fn forget(&mut self);

    /// Runs a call. `may_edit` is false when the user wants an answer only.
    fn run(
        &mut self,
        call: &ToolCall,
        may_edit: bool,
        request: RequestId,
        window: &mut Window,
        cx: &mut App,
    ) -> Ran;

    /// Whether what was changed for `request` can be taken back.
    fn request_state(&self, request: RequestId, cx: &App) -> RequestState;

    /// Takes it back, if it can.
    fn take_back(&mut self, request: RequestId, window: &mut Window, cx: &mut App) -> bool;

    /// Moves the focus back to the file.
    fn focus(&self, window: &mut Window, cx: &mut App);
}
