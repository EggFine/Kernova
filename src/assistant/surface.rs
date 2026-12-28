//! What the sidebar needs of the window it is in, whichever kind of file
//! that shows.

use gpui_kit::assets::IconName;
use gpui_kit::{App, SharedString, Window};
use kernova_ai::{ToolCall, ToolSpec};
use kernova_document::{RequestId, RequestState};
use kernova_mcp::tools::{File, Reach, Tool, tools_for};
use serde_json::{Value, json};

/// What of the file goes along with a question, which is also all the model
/// may read and change to answer it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bring {
    /// What is selected.
    Selected,
    /// The sheet or the slide shown.
    Shown,
    Everything,
    Nothing,
}

/// One of the things the user can have go along.
pub(crate) struct Choice {
    pub bring: Bring,
    pub icon: IconName,
    /// What the menu calls it: 选中的内容.
    pub name: SharedString,
    /// What the button says while it is the one: 选中的 3 段.
    pub now: SharedString,
    /// A line under its name.
    pub note: Option<SharedString>,
    pub disabled: bool,
}

impl Choice {
    pub fn new(bring: Bring, icon: IconName, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        Choice {
            bring,
            icon,
            now: name.clone(),
            name,
            note: None,
            disabled: false,
        }
    }

    /// What is selected: `what` it comes to, such as 3 段, or nothing, and
    /// then `how` to have something.
    pub fn selected(name: &'static str, what: Option<&str>, how: &'static str) -> Self {
        let choice = Choice::new(Bring::Selected, IconName::SquareDashedText, name);
        match what {
            Some(what) => Choice {
                now: format!("选中的 {what}").into(),
                note: Some(format!("现在选中了 {what}").into()),
                ..choice
            },
            None => Choice {
                note: Some(how.into()),
                disabled: true,
                ..choice
            },
        }
    }

    pub fn nothing(noun: &str) -> Self {
        let name = format!("不带{noun}");
        Choice {
            note: Some("它看不到也改不了".into()),
            ..Choice::new(Bring::Nothing, IconName::EyeOff, name)
        }
    }
}

/// How a question is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mode {
    /// The model has the tools: without them it reads no more than what
    /// goes along.
    pub tools: bool,
    /// It may change the file with them.
    pub edits: bool,
}

/// What went along with one question.
pub(crate) struct Brought {
    /// For the model: JSON, or nothing.
    pub context: Option<String>,
    /// For the user, under their words: 选中的 3 段，共 120 个字.
    pub said: SharedString,
}

/// What a tool call did, in a line of the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub kind: StepKind,
    pub said: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepKind {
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
pub(crate) struct Ran {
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
pub(crate) struct Starter {
    pub icon: IconName,
    pub label: &'static str,
    pub prompt: &'static str,
}

/// The file in the window, as the assistant works on it.
pub(crate) trait Surface {
    /// What people call it: 文档.
    fn noun(&self) -> &'static str;

    fn starters(&self, cx: &App) -> &'static [Starter];

    /// What the model is told of the file and its tools, once for a whole
    /// conversation.
    fn prompt(&self) -> &'static str;

    /// The tools that stay inside the open file. The same ones for a whole
    /// conversation; what they may touch is up to [`Surface::bring`].
    fn tools(&self) -> Vec<ToolSpec>;

    /// What can go along, in the order the menu has it.
    fn choices(&self, cx: &App) -> Vec<Choice>;

    /// What goes along until the user chooses.
    fn usual(&self, cx: &App) -> Bring;

    /// Works out what goes along with the question being asked, and from
    /// then on holds the tools to it.
    fn bring(&mut self, bring: Bring, mode: Mode, cx: &App) -> Brought;

    /// Forgets what the model was shown, so that all of it goes along with
    /// the next question.
    fn forget(&mut self);

    fn proposal(&self, call: &ToolCall, cx: &App) -> Option<super::review::Proposal>;

    /// Runs a call. `may_edit` is false when the user wants an answer only.
    fn run(
        &mut self,
        call: &ToolCall,
        may_edit: bool,
        request: RequestId,
        window: &mut Window,
        cx: &mut App,
    ) -> Ran;

    /// As [`FileWindow::settle`](crate::file_window::FileWindow::settle).
    fn settle(&mut self, _: &mut Window, _: &mut App) -> bool {
        true
    }

    /// Whether what was changed for `request` can be taken back.
    fn request_state(&self, request: RequestId, cx: &App) -> RequestState;

    /// How many of the things taken out for `request` the user has accepted
    /// since, as tracked changes. Those stay gone when it is taken back.
    fn accepted_of(&self, _: RequestId, _: &App) -> usize {
        0
    }

    /// Takes it back, if it can.
    fn take_back(&mut self, request: RequestId, window: &mut Window, cx: &mut App) -> bool;

    /// Moves the focus back to the file.
    fn focus(&self, window: &mut Window, cx: &mut App);
}

/// The tools the assistant goes without: undoing is the user's, and the
/// selection comes with the question, as it was when they asked.
const NOT_OFFERED: [&str; 4] = [
    "undo",
    "get_selection",
    "get_selected_cells",
    "get_selected_slide",
];

/// The tools the assistant has for a kind of file: those that stay inside
/// the open one.
fn offered<F: File>() -> impl Iterator<Item = &'static Tool<F>> {
    tools_for::<F>()
        .filter(|tool| tool.reach() == Reach::OpenFile && !NOT_OFFERED.contains(&tool.name()))
}

pub(super) fn specs<F: File>() -> Vec<ToolSpec> {
    offered::<F>()
        .map(|tool| ToolSpec {
            name: tool.name().to_owned(),
            description: tool.description().to_owned(),
            schema: tool.schema(),
        })
        .collect()
}

/// The arguments of a call to a tool the assistant has, or why it is
/// refused: the registry has more tools, and a model may name any.
pub(super) fn arguments<F: File>(call: &ToolCall) -> Result<Value, Ran> {
    if !offered::<F>().any(|tool| tool.name() == call.name) {
        let why = format!("There is no tool named `{}`.", call.name);
        return Err(Ran::refused(why));
    }
    match &call.arguments {
        Ok(arguments) => Ok(arguments.clone()),
        Err(_) => Err(Ran::refused("The arguments are not valid JSON.")),
    }
}

/// What goes along, as the model reads it.
pub(super) fn written(kind: &str, mut content: Value, mode: Mode) -> String {
    if mode.tools && !mode.edits {
        content["answer_only"] = json!(true);
    }
    json!({ kind: content }).to_string()
}

/// The longest piece of text a line of the conversation quotes, in
/// characters.
const QUOTED: usize = 12;

pub(super) fn quoted(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= QUOTED {
        return format!("“{line}”");
    }
    let start: String = line.chars().take(QUOTED).collect();
    format!("“{}…”", start.trim_end())
}

/// What replacing `args`' text did: 把“甲”换成了“乙”.
pub(super) fn replaced_said(args: &Value) -> String {
    let find = quoted(args["find"].as_str().unwrap_or_default());
    match args["replace"].as_str().unwrap_or_default() {
        "" => format!("删了{find}"),
        text => format!("把{find}换成了{}", quoted(text)),
    }
}

/// What a search came to: 查找“甲”，3 处.
pub(super) fn found_said(args: &Value, answer: &Value) -> String {
    format!(
        "查找{}，{} 处",
        quoted(args["query"].as_str().unwrap_or_default()),
        answer["total"].as_u64().unwrap_or_default()
    )
}
