//! Short, locally validated entries used by the ribbon commands.
use gpui_kit::{
    component::{ActiveTheme as _, WindowExt as _, input::InputState},
    prelude::FluentBuilder as _,
    *,
};
use neo_ui::{Button, Dialog, DialogFooter, Input, field, fields};
use std::rc::Rc;
struct Form {
    inputs: Vec<(&'static str, Entity<InputState>)>,
    error: Option<String>,
}
impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        fields()
            .children(
                self.inputs
                    .iter()
                    .map(|(label, input)| field().label(*label).child(Input::new(input))),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(div().text_sm().text_color(cx.theme().danger).child(error))
            })
    }
}
pub fn open<const N: usize>(
    title: &'static str,
    values: [(&'static str, String); N],
    window: &mut Window,
    cx: &mut App,
    apply: impl Fn(&[String], &mut Window, &mut App) -> Result<(), String> + 'static,
) {
    let form = cx.new(|cx| Form {
        inputs: values
            .into_iter()
            .map(|(label, value)| {
                (
                    label,
                    cx.new(|cx| InputState::new(window, cx).default_value(value)),
                )
            })
            .collect(),
        error: None,
    });
    if let Some((_, focus)) = form.read(cx).inputs.first().cloned() {
        window.defer(cx, move |w, cx| {
            focus.update(cx, |input, cx| input.focus(w, cx))
        });
    }
    let submit = {
        let form = form.clone();
        Rc::new(move |w: &mut Window, cx: &mut App| {
            let values: Vec<String> = form
                .read(cx)
                .inputs
                .iter()
                .map(|(_, input)| input.read(cx).value().to_string())
                .collect();
            match apply(&values, w, cx) {
                Ok(()) => true,
                Err(error) => {
                    form.update(cx, |f, cx| {
                        f.error = Some(error);
                        cx.notify()
                    });
                    false
                }
            }
        })
    };
    Dialog::open(window, cx, move |dialog, _, _| {
        let ok = submit.clone();
        let click = submit.clone();
        dialog
            .title(title)
            .w(px(460.))
            .child(form.clone())
            .on_ok(move |_, w, cx| ok(w, cx))
            .footer(
                DialogFooter::new().cancel("entry-cancel").child(
                    Button::new("entry-apply")
                        .primary()
                        .label("确定")
                        .on_click(move |_, w, cx| {
                            if click(w, cx) {
                                w.close_dialog(cx)
                            }
                        }),
                ),
            )
    });
}
