//! The 页码格式 dialog: how the page numbers of a section are written, and
//! what they count from.

use super::Workspace;
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::NumberFormat;
use kernova_editor::Editor;
use neo_ui::{
    Button, Dialog, DialogFooter, Input, Segmented, Select, SelectOption, SelectSize, field, fields,
};
use std::rc::Rc;

/// The highest number a section can start at, as in Word.
const MAX_FIRST: u32 = 32767;

/// The dialog's state while it is open.
struct PageNumberForm {
    /// The formats, each by its first numbers.
    formats: Rc<[SelectOption<NumberFormat>]>,
    format: NumberFormat,
    /// Whether the numbers go on from the section before rather than from
    /// the one typed.
    continues: bool,
    first: Entity<InputState>,
    error: Option<SharedString>,
}

/// A format as the list shows it: 1, 2, 3, ….
fn sample(format: NumberFormat) -> String {
    let numbers = [1, 2, 3].map(|number| format.write(number));
    let sample = format!("{}, …", numbers.join(", "));
    match format {
        // The same up to ninety-nine.
        NumberFormat::ChineseCounting => {
            format!("{sample}（{}）", format.write(101))
        }
        NumberFormat::ChineseCountingThousand => {
            format!("{sample}（{}）", format.write(101))
        }
        _ => sample,
    }
}

impl PageNumberForm {
    fn new(
        first: Option<u32>,
        format: NumberFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let formats = NumberFormat::ALL
            .into_iter()
            .map(|format| SelectOption::new(format, sample(format)));
        let shown = first.unwrap_or(1).to_string();
        PageNumberForm {
            formats: formats.collect(),
            format,
            continues: first.is_none(),
            first: cx.new(|cx| InputState::new(window, cx).default_value(shown)),
            error: None,
        }
    }

    /// What the numbers start from, or `None` after showing why not.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<Option<u32>> {
        let typed = self.first.read(cx).value();
        let first = match self.continues {
            true => Some(None),
            false => {
                let number = typed.trim().parse().ok();
                number.filter(|first| *first <= MAX_FIRST).map(Some)
            }
        };
        self.error = match first {
            Some(_) => None,
            None => Some(format!("起始页码应是 0 到 {MAX_FIRST} 之间的整数。").into()),
        };
        cx.notify();
        first
    }
}

impl Render for PageNumberForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .child(
                field().label("编号格式").child(
                    Select::new("page-number-format", self.formats.clone())
                        .size(SelectSize::Small)
                        .selected(Some(self.format))
                        .accessibility_label("编号格式")
                        .on_change(cx.listener(|this, format: &NumberFormat, _, cx| {
                            this.format = *format;
                            cx.notify();
                        })),
                ),
            )
            .child(
                field().label("页码编号").child(
                    h_flex()
                        .gap_3()
                        .child(
                            Segmented::new("page-number-start")
                                .joined()
                                .small()
                                .child("续前节")
                                .child("起始页码")
                                .selected_index(usize::from(!self.continues))
                                .on_click(cx.listener(|this, ix: &usize, window, cx| {
                                    this.continues = *ix == 0;
                                    this.error = None;
                                    if !this.continues {
                                        this.first.update(cx, |input, cx| input.focus(window, cx));
                                    }
                                    cx.notify();
                                })),
                        )
                        .when(!self.continues, |row| {
                            row.child(
                                div().w(px(88.)).child(
                                    Input::new(&self.first)
                                        .small()
                                        .accessibility_label("起始页码"),
                                ),
                            )
                        }),
                ),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// Numbers the pages as the form says, if it is valid. Returns whether the
/// dialog may close.
fn apply(
    form: &Entity<PageNumberForm>,
    editor: &WeakEntity<Editor>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(first) = form.update(cx, |form, cx| form.validated(cx)) else {
        return false;
    };
    let format = form.read(cx).format;
    let _ = editor.update(cx, |editor, cx| {
        editor.set_page_numbering(first, format, window, cx)
    });
    true
}

impl Workspace {
    /// Opens 页码格式 for the section the cursor is in.
    pub(super) fn format_page_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let section = self.editor.read(cx).section();
        let (first, format) = (section.first_page_number, section.page_number_format);
        let form = cx.new(|cx| PageNumberForm::new(first, format, window, cx));
        let editor = self.editor.downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                let editor = editor.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(&form, &editor, window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title("页码格式")
                .w(px(420.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| apply(&form, &editor, window, cx)
                })
                .footer(
                    DialogFooter::new().cancel("cancel-page-numbers").child(
                        Button::new("apply-page-numbers")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }
}
