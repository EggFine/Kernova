//! Questions asked in the window, in place of the system's message boxes,
//! whose titles Kernova cannot put into Chinese.

use super::Workspace;
use gpui_kit::*;

/// How a choice's button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Emphasis {
    /// The suggested answer.
    Primary,
    /// An answer that loses something.
    Danger,
    Normal,
}

/// One answer to a question.
#[derive(Clone)]
pub(super) struct Choice {
    pub label: &'static str,
    pub emphasis: Emphasis,
}

impl Choice {
    pub fn primary(label: &'static str) -> Self {
        Choice {
            label,
            emphasis: Emphasis::Primary,
        }
    }

    pub fn danger(label: &'static str) -> Self {
        Choice {
            label,
            emphasis: Emphasis::Danger,
        }
    }

    pub fn normal(label: &'static str) -> Self {
        Choice {
            label,
            emphasis: Emphasis::Normal,
        }
    }
}

/// A question for the user, and what each answer does.
pub(super) struct Question {
    pub title: String,
    /// Lines below the title: what the answer decides.
    pub detail: Vec<String>,
    pub choices: Vec<Choice>,
    /// The answer that Escape gives: the index of a choice, or `None` to
    /// ignore it, when every answer has a consequence.
    pub escape: Option<usize>,
}

impl Workspace {
    /// Asks a question in the window and calls `answered` with the index of
    /// the choice made.
    pub(super) fn ask(
        &self,
        question: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
        answered: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let workspace = cx.entity().downgrade();
        let Question {
            title,
            detail,
            choices,
            escape,
        } = question;
        let asked = detail
            .into_iter()
            .fold(neo_ui::Question::new(title), |asked, line| {
                asked.detail(line)
            });
        let asked = choices
            .iter()
            .fold(asked, |asked, choice| match choice.emphasis {
                Emphasis::Primary => asked.primary(choice.label),
                Emphasis::Danger => asked.danger(choice.label),
                Emphasis::Normal => asked.answer(choice.label),
            });
        let asked = match escape {
            Some(index) => asked.escape(index),
            None => asked,
        };
        asked.w(px(440.)).ask(window, cx, move |index, window, cx| {
            let _ = workspace.update(cx, |this, cx| answered(this, index, window, cx));
        });
    }
}
