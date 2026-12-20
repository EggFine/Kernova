//! Questions asked in the window, in place of the system's message boxes,
//! whose titles Kernova cannot put into Chinese.

use super::Workspace;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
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
        let answered = std::rc::Rc::new(answered);
        let Question {
            title,
            detail,
            choices,
            escape,
        } = question;
        window.open_alert_dialog(cx, move |alert, _, cx| {
            // Closes the dialog, unless it closes itself, and gives the answer.
            let answer = |index: usize, close: bool| {
                let workspace = workspace.clone();
                let answered = answered.clone();
                move |window: &mut Window, cx: &mut App| {
                    if close {
                        window.close_dialog(cx);
                    }
                    let _ = workspace.update(cx, |this, cx| answered(this, index, window, cx));
                }
            };
            let buttons = choices.iter().enumerate().map(|(index, choice)| {
                let button = Button::new(ElementId::NamedInteger("answer".into(), index as u64))
                    .label(choice.label)
                    .min_w(px(88.));
                let button = match choice.emphasis {
                    Emphasis::Primary => button.primary(),
                    Emphasis::Danger => button.danger(),
                    Emphasis::Normal => button,
                };
                let answer = answer(index, true);
                button.on_click(move |_, window, cx| answer(window, cx))
            });
            let muted = cx.theme().muted_foreground;
            let description = v_flex()
                .gap_1()
                .text_color(muted)
                .children(detail.iter().map(|line| div().child(line.clone())));
            let alert = alert
                .title(title.clone())
                .description(description)
                .width(px(440.))
                .footer(DialogFooter::new().children(buttons));
            match escape {
                Some(index) => {
                    let answer = answer(index, false);
                    alert.on_cancel(move |_, window, cx| {
                        answer(window, cx);
                        true
                    })
                }
                None => alert.keyboard(false),
            }
        });
    }
}
