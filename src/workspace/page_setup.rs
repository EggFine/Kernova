//! The 页面设置 dialog: the paper, its orientation and the margins.

use super::{EditPageSetup, Workspace};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Alignment, FieldNames, HeaderFooter, PageSetup, PageText, PaperSize};
use kernova_editor::Editor;

const POINTS_PER_CM: f32 = 72.0 / 2.54;
/// The smallest text area the margins may leave, across and down the page.
const MIN_TEXT_CM: f32 = 2.0;
/// The value of the paper list's entry for a size that is not standard.
const CUSTOM: &str = "custom";

#[derive(Clone)]
struct PaperChoice {
    title: SharedString,
    name: SharedString,
}

impl SelectItem for PaperChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.name
    }
}

/// A length in points as centimetres, without trailing zeros.
fn cm_text(points: f32) -> String {
    let text = format!("{:.2}", points / POINTS_PER_CM);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The dialog's state while it is open.
struct PageSetupForm {
    /// The page as the form now describes it, apart from margins being typed.
    draft: PageSetup,
    paper: Entity<SelectState<Vec<PaperChoice>>>,
    /// Top, bottom, left and right, in centimetres.
    margins: [Entity<InputState>; 4],
    /// The header and footer templates, and how each is aligned.
    header: Entity<InputState>,
    header_alignment: Alignment,
    footer: Entity<InputState>,
    footer_alignment: Alignment,
    different_first_page: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// The alignments a header or footer can have, in the order the form lists
/// them.
const ALIGNMENTS: [Alignment; 3] = [Alignment::Left, Alignment::Center, Alignment::Right];

/// Field markers as the form shows them.
const PAGE_FIELD: &str = "{页码}";
const PAGES_FIELD: &str = "{总页数}";

impl PageSetupForm {
    fn new(
        page: PageSetup,
        header_footer: &HeaderFooter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut choices: Vec<PaperChoice> = PaperSize::ALL
            .iter()
            .map(|paper| PaperChoice {
                title: format!(
                    "{}（{} × {} 厘米）",
                    paper.name(),
                    cm_text(paper.width()),
                    cm_text(paper.height())
                )
                .into(),
                name: paper.name().into(),
            })
            .collect();
        let current: SharedString = match page.paper_size() {
            Some(paper) => paper.name().into(),
            None => {
                choices.push(PaperChoice {
                    title: format!(
                        "自定义（{} × {} 厘米）",
                        cm_text(page.width.min(page.height)),
                        cm_text(page.width.max(page.height))
                    )
                    .into(),
                    name: CUSTOM.into(),
                });
                CUSTOM.into()
            }
        };
        let selected = choices
            .iter()
            .position(|choice| choice.name == current)
            .map(|row| IndexPath::default().row(row));
        let paper = cx.new(|cx| SelectState::new(choices, selected, window, cx));
        let m = page.margins;
        let margins = [m.top, m.bottom, m.left, m.right]
            .map(|value| cx.new(|cx| InputState::new(window, cx).default_value(cm_text(value))));
        let subscriptions = vec![cx.subscribe_in(&paper, window, Self::on_paper_chosen)];
        let mut template = |text: &Option<PageText>, placeholder: &'static str| {
            let value = text
                .as_ref()
                .map(|text| text.template(FieldNames::Chinese))
                .unwrap_or_default();
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let header = template(&header_footer.header, "例如：公司年度报告");
        let footer = template(&header_footer.footer, "例如：第 {页码} 页，共 {总页数} 页");
        let alignment = |text: &Option<PageText>| {
            text.as_ref()
                .map_or(Alignment::Center, |text| text.alignment)
        };
        PageSetupForm {
            draft: page,
            paper,
            margins,
            header_alignment: alignment(&header_footer.header),
            footer_alignment: alignment(&header_footer.footer),
            header,
            footer,
            different_first_page: header_footer.different_first_page,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn on_paper_chosen(
        &mut self,
        _: &Entity<SelectState<Vec<PaperChoice>>>,
        event: &SelectEvent<Vec<PaperChoice>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(name)) = event else {
            return;
        };
        if let Some(paper) = PaperSize::named(name) {
            self.draft = self.draft.with_paper(paper);
            cx.notify();
        }
    }

    /// Turns the page, with the margins as typed so far.
    fn set_landscape(&mut self, landscape: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(margins) = self.typed_margins(cx) {
            self.set_margins(margins);
        }
        self.draft = self.draft.with_landscape(landscape);
        let m = self.draft.margins;
        for (input, value) in self.margins.iter().zip([m.top, m.bottom, m.left, m.right]) {
            input.update(cx, |input, cx| input.set_value(cm_text(value), window, cx));
        }
        self.error = None;
        cx.notify();
    }

    /// The margins typed, in points: top, bottom, left and right.
    fn typed_margins(&self, cx: &App) -> Result<[f32; 4], SharedString> {
        const NAMES: [&str; 4] = ["上", "下", "左", "右"];
        let mut values = [0.0; 4];
        for (ix, input) in self.margins.iter().enumerate() {
            let text = input.read(cx).value();
            let value: f32 = text
                .trim()
                .parse()
                .ok()
                .filter(|value: &f32| (0.0..=100.0).contains(value))
                .ok_or_else(|| {
                    SharedString::from(format!(
                        "{}边距应是 0 到 100 之间的数字，单位为厘米。",
                        NAMES[ix]
                    ))
                })?;
            values[ix] = value * POINTS_PER_CM;
        }
        Ok(values)
    }

    fn set_margins(&mut self, [top, bottom, left, right]: [f32; 4]) {
        let margins = &mut self.draft.margins;
        margins.top = top;
        margins.bottom = bottom;
        margins.left = left;
        margins.right = right;
    }

    /// The header and footer the form describes.
    fn header_footer(&self, cx: &App) -> HeaderFooter {
        let text = |input: &Entity<InputState>, alignment| {
            let template = input.read(cx).value();
            Some(PageText::from_template(&template, alignment))
        };
        HeaderFooter {
            header: text(&self.header, self.header_alignment),
            footer: text(&self.footer, self.footer_alignment),
            different_first_page: self.different_first_page,
        }
        .normalized()
    }

    /// A header or footer field: its text, its alignment, and buttons that
    /// put the page fields in at the cursor.
    fn page_text_field(
        &self,
        id: &'static str,
        input: &Entity<InputState>,
        alignment: Alignment,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let insert = |label: &'static str, field: &'static str, cx: &mut Context<Self>| {
            let input = input.clone();
            Button::new(SharedString::from(format!("{id}-{field}")))
                .ghost()
                .xsmall()
                .label(label)
                .on_click(cx.listener(move |_, _, window, cx| {
                    input.update(cx, |input, cx| {
                        input.insert(field, window, cx);
                        input.focus(window, cx);
                    });
                }))
        };
        let footer = id == "footer";
        let radio = |which: &str, label: &'static str| {
            Radio::new(SharedString::from(format!("{id}-{which}"))).label(label)
        };
        gpui_kit::component::v_flex()
            .gap_1()
            .child(Input::new(input).small())
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        RadioGroup::horizontal(SharedString::from(format!("{id}-alignment")))
                            .child(radio("left", "左"))
                            .child(radio("center", "居中"))
                            .child(radio("right", "右"))
                            .selected_index(ALIGNMENTS.iter().position(|a| *a == alignment))
                            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                                let alignment = ALIGNMENTS[*ix];
                                if footer {
                                    this.footer_alignment = alignment;
                                } else {
                                    this.header_alignment = alignment;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .child(insert("插入页码", PAGE_FIELD, cx))
                            .child(insert("插入总页数", PAGES_FIELD, cx)),
                    ),
            )
    }

    /// The page the form describes, or `None` after showing why it cannot
    /// be used.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<PageSetup> {
        let result = self.typed_margins(cx).and_then(|margins| {
            self.set_margins(margins);
            let min = MIN_TEXT_CM * POINTS_PER_CM;
            if self.draft.content_width() < min || self.draft.content_height() < min {
                Err("页边距太大，页面上留给正文的地方不到 2 厘米。".into())
            } else {
                Ok(self.draft)
            }
        });
        self.error = result.as_ref().err().cloned();
        cx.notify();
        result.ok()
    }
}

impl Render for PageSetupForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let landscape = self.draft.is_landscape();
        let margin = |label: &'static str, input: &Entity<InputState>| {
            h_flex().gap_2().child(div().w(px(20.)).child(label)).child(
                div()
                    .w(px(120.))
                    .child(Input::new(input).small().suffix("厘米")),
            )
        };
        let [top, bottom, left, right] = &self.margins;
        v_form()
            .child(
                field()
                    .label("纸张")
                    .child(Select::new(&self.paper).small().accessibility_label("纸张")),
            )
            .child(
                field().label("方向").child(
                    RadioGroup::horizontal("orientation")
                        .child(Radio::new("portrait").label("纵向"))
                        .child(Radio::new("landscape").label("横向"))
                        .selected_index(Some(usize::from(landscape)))
                        .on_click(cx.listener(|this, ix: &usize, window, cx| {
                            this.set_landscape(*ix == 1, window, cx)
                        })),
                ),
            )
            .child(
                field().label("页边距").child(
                    gpui_kit::component::v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_6()
                                .child(margin("上", top))
                                .child(margin("下", bottom)),
                        )
                        .child(
                            h_flex()
                                .gap_6()
                                .child(margin("左", left))
                                .child(margin("右", right)),
                        ),
                ),
            )
            .child(field().label("页眉").child(self.page_text_field(
                "header",
                &self.header.clone(),
                self.header_alignment,
                cx,
            )))
            .child(field().label("页脚").child(self.page_text_field(
                "footer",
                &self.footer.clone(),
                self.footer_alignment,
                cx,
            )))
            .child(
                field().child(
                    gpui_kit::component::v_flex()
                        .gap_1()
                        .child(
                            Checkbox::new("different-first-page")
                                .label("首页不显示页眉和页脚")
                                .checked(self.different_first_page)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.different_first_page = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("{页码} 和 {总页数} 会换成每一页的页码和文档的总页数。"),
                        ),
                ),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    field().child(div().text_sm().text_color(cx.theme().danger).child(error)),
                )
            })
    }
}

/// Applies the form to the editor's document if it is valid. Returns
/// whether the dialog may close.
fn apply(
    form: &Entity<PageSetupForm>,
    editor: &WeakEntity<Editor>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(page) = form.update(cx, |form, cx| form.validated(cx)) else {
        return false;
    };
    let header_footer = form.read(cx).header_footer(cx);
    let _ = editor.update(cx, |editor, cx| {
        editor.set_page_layout(page, header_footer, window, cx)
    });
    true
}

impl Workspace {
    pub(super) fn edit_page_setup(
        &mut self,
        _: &EditPageSetup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.editor.read(cx).document();
        let page = *doc.page();
        let header_footer = doc.header_footer().clone();
        let form = cx.new(|cx| PageSetupForm::new(page, &header_footer, window, cx));
        let editor = self.editor.downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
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
                .title("页面设置")
                .w(px(520.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| apply(&form, &editor, window, cx)
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-page-setup")
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("apply-page-setup")
                                .primary()
                                .label("确定")
                                .on_click(ok),
                        ),
                )
        });
    }

    /// The paper and orientation, for the status bar.
    pub(super) fn page_label(&self, cx: &App) -> String {
        let page = self.editor.read(cx).document().page();
        let paper = page.paper_size().map_or("自定义纸张", |paper| paper.name());
        let orientation = if page.is_landscape() {
            "横向"
        } else {
            "纵向"
        };
        format!("{paper} · {orientation}")
    }
}
