//! The 页面设置 dialog, as Word's: the margins, the paper and its
//! orientation, the headers' and footers' places, where the section starts,
//! and which part of the document it is all for.

use super::{EditPageSetup, Workspace};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Margins, PageSetup, PaperSize, SectionStart};
use kernova_editor::{Editor, PageScope, PageSettings};
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, Input, Segmented, Select, SelectOption, SelectSize,
    field, fields,
};
use std::rc::Rc;

/// Word's centimetre: 567 twips, so 28.35 points, which is why Word shows
/// 90 points (1.25 inches) as 3.17 cm rather than 3.18.
const POINTS_PER_CM: f64 = 28.35;
/// The smallest text area the margins may leave, across and down the page.
const MIN_TEXT_CM: f32 = 2.0;
/// The value of the paper list's entry for a size that is not standard.
const CUSTOM: &str = "custom";

/// A length in points as Word's page setup shows it in centimetres: to two
/// places, without trailing zeros, as `2.54`, `3.17`, `1.9` or `21`.
pub(super) fn cm_text(points: f32) -> String {
    let text = format!("{:.2}", f64::from(points) / POINTS_PER_CM);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Centimetres typed, in points, as Word takes them: to the nearest twip.
pub(super) fn points_from_cm(cm: f32) -> f32 {
    ((f64::from(cm) * POINTS_PER_CM * 20.0).round() / 20.0) as f32
}

/// Centimetres typed into a field, if they can be a distance on a page.
pub(super) fn typed_cm(text: &str) -> Option<f32> {
    let cm: f32 = text.trim().parse().ok()?;
    (0.0..=100.0).contains(&cm).then_some(cm)
}

/// Where a section starts, in Word's words.
const STARTS: [(SectionStart, &str); 4] = [
    (SectionStart::Continuous, "接续本页"),
    (SectionStart::NextPage, "新建页"),
    (SectionStart::EvenPage, "偶数页"),
    (SectionStart::OddPage, "奇数页"),
];

/// The lengths typed, as the form names them: 上, 下, 左 and 右 of 页边距,
/// and how far 页眉 and 页脚 are from the edge of the paper.
const LENGTHS: [&str; 6] = ["上", "下", "左", "右", "页眉", "页脚"];

/// The dialog's state while it is open.
struct PageSetupForm {
    /// The settings as the form now describes them, apart from lengths being
    /// typed.
    draft: PageSettings,
    /// The paper list, each paper by its name, and the one chosen.
    papers: Rc<[SelectOption<SharedString>]>,
    paper: SharedString,
    /// The lengths typed, in centimetres, in the order of [`LENGTHS`].
    lengths: [Entity<InputState>; 6],
    /// 应用于: what the settings can be for, and are.
    scopes: Rc<[SelectOption<PageScope>]>,
    scope: PageScope,
    error: Option<SharedString>,
}

impl PageSetupForm {
    fn new(
        draft: PageSettings,
        (scopes, scope): (Vec<PageScope>, PageScope),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = draft.page;
        let mut papers: Vec<SelectOption<SharedString>> = PaperSize::ALL
            .iter()
            .map(|paper| {
                let title = format!(
                    "{}（{} × {} 厘米）",
                    paper.name(),
                    cm_text(paper.width()),
                    cm_text(paper.height())
                );
                SelectOption::new(SharedString::from(paper.name()), title)
            })
            .collect();
        let paper: SharedString = match page.paper_size() {
            Some(paper) => paper.name().into(),
            None => {
                let title = format!(
                    "自定义（{} × {} 厘米）",
                    cm_text(page.width.min(page.height)),
                    cm_text(page.width.max(page.height))
                );
                papers.push(SelectOption::new(SharedString::from(CUSTOM), title));
                CUSTOM.into()
            }
        };
        let lengths = lengths_of(&page)
            .map(|value| cx.new(|cx| InputState::new(window, cx).default_value(cm_text(value))));
        let scopes = scopes.into_iter().map(|scope| {
            let label = match scope {
                PageScope::Section => "本节",
                PageScope::Document => "整篇文档",
                PageScope::FromCursor => "插入点之后",
                PageScope::Selection => "所选文字",
            };
            SelectOption::new(scope, label)
        });
        PageSetupForm {
            draft,
            papers: papers.into(),
            paper,
            lengths,
            scopes: scopes.collect(),
            scope,
            error: None,
        }
    }

    fn choose_paper(&mut self, name: &SharedString, cx: &mut Context<Self>) {
        self.paper = name.clone();
        if let Some(paper) = PaperSize::named(name) {
            self.draft.page = self.draft.page.with_paper(paper);
        }
        cx.notify();
    }

    /// Turns the page, with the margins as typed so far.
    fn set_landscape(&mut self, landscape: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(lengths) = self.typed(cx) {
            self.set_lengths(lengths);
        }
        self.draft.page = self.draft.page.with_landscape(landscape);
        for (input, value) in self.lengths.iter().zip(lengths_of(&self.draft.page)) {
            input.update(cx, |input, cx| input.set_value(cm_text(value), window, cx));
        }
        self.error = None;
        cx.notify();
    }

    /// The lengths typed, in points.
    fn typed(&self, cx: &App) -> Result<[f32; 6], SharedString> {
        let mut values = [0.0; 6];
        for ((value, input), name) in values.iter_mut().zip(&self.lengths).zip(LENGTHS) {
            let typed = typed_cm(&input.read(cx).value()).ok_or_else(|| {
                SharedString::from(match name {
                    "页眉" | "页脚" => {
                        format!("{name}距边界的距离应是 0 到 100 之间的数字，单位为厘米。")
                    }
                    _ => format!("{name}边距应是 0 到 100 之间的数字，单位为厘米。"),
                })
            })?;
            *value = points_from_cm(typed);
        }
        Ok(values)
    }

    fn set_lengths(&mut self, [top, bottom, left, right, header, footer]: [f32; 6]) {
        self.draft.page.margins = Margins {
            top,
            bottom,
            left,
            right,
            header,
            footer,
        };
    }

    /// The settings the form describes, or `None` after showing why they
    /// cannot be used.
    fn validated(&mut self, cx: &mut Context<Self>) -> Option<PageSettings> {
        let result = self.typed(cx).and_then(|lengths| {
            self.set_lengths(lengths);
            let min = points_from_cm(MIN_TEXT_CM);
            let page = &self.draft.page;
            if page.content_width() < min || page.content_height() < min {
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

/// A page's lengths in the order of [`LENGTHS`].
fn lengths_of(page: &PageSetup) -> [f32; 6] {
    let m = page.margins;
    [m.top, m.bottom, m.left, m.right, m.header, m.footer]
}

impl Render for PageSetupForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let landscape = self.draft.page.is_landscape();
        let length = |at: usize| {
            let name = LENGTHS[at];
            let said = match at {
                4.. => format!("{name}距边界"),
                _ => format!("{name}边距"),
            };
            h_flex()
                .gap_2()
                .child(div().w(rems(2.)).text_sm().child(name))
                .child(
                    div().w(px(120.)).child(
                        Input::new(&self.lengths[at])
                            .small()
                            .accessibility_label(said)
                            .suffix("厘米"),
                    ),
                )
        };
        let pair = |a: usize, b: usize| h_flex().gap_6().child(length(a)).child(length(b));
        let check = |id: &'static str,
                     label: &'static str,
                     checked: bool,
                     set: fn(&mut PageSettings, bool),
                     cx: &mut Context<Self>| {
            Checkbox::new(id)
                .label(label)
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    set(&mut this.draft, *checked);
                    cx.notify();
                }))
        };
        // The first section starts with the document, whatever it says.
        let starts = self.scope != PageScope::Document;
        fields()
            .child(
                field()
                    .label("页边距")
                    .child(v_flex().gap_2().child(pair(0, 1)).child(pair(2, 3))),
            )
            .child(
                h_flex()
                    .gap_6()
                    .items_start()
                    .child(
                        field().label("纸张方向").child(
                            Segmented::new("orientation")
                                .joined()
                                .small()
                                .child("纵向")
                                .child("横向")
                                .selected_index(usize::from(landscape))
                                .on_click(cx.listener(|this, ix: &usize, window, cx| {
                                    this.set_landscape(*ix == 1, window, cx)
                                })),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            field().label("纸张大小").child(
                                Select::new("paper", self.papers.clone())
                                    .size(SelectSize::Small)
                                    .selected(Some(self.paper.clone()))
                                    .accessibility_label("纸张大小")
                                    .on_change(cx.listener(|this, name: &SharedString, _, cx| {
                                        this.choose_paper(name, cx)
                                    })),
                            ),
                        ),
                    ),
            )
            .child(
                field().label("页眉和页脚").child(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_6()
                                .child(check(
                                    "odd-even",
                                    "奇偶页不同",
                                    self.draft.different_even_pages,
                                    |draft, on| draft.different_even_pages = on,
                                    cx,
                                ))
                                .child(check(
                                    "first-page",
                                    "首页不同",
                                    self.draft.different_first_page,
                                    |draft, on| draft.different_first_page = on,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("到纸张边缘的距离"),
                        )
                        .child(pair(4, 5)),
                ),
            )
            .child(
                h_flex()
                    .gap_6()
                    .items_start()
                    .child(
                        div().flex_1().child(
                            field().label("应用于").child(
                                Select::new("page-scope", self.scopes.clone())
                                    .size(SelectSize::Small)
                                    .selected(Some(self.scope))
                                    .accessibility_label("应用于")
                                    .on_change(cx.listener(|this, scope: &PageScope, _, cx| {
                                        this.scope = *scope;
                                        cx.notify();
                                    })),
                            ),
                        ),
                    )
                    .child(div().flex_1().when(starts, |place| {
                        let options = STARTS.map(|(start, label)| SelectOption::new(start, label));
                        place.child(
                            field().label("节的起始位置").child(
                                Select::new("section-start", Rc::from(options))
                                    .size(SelectSize::Small)
                                    .selected(Some(self.draft.start))
                                    .accessibility_label("节的起始位置")
                                    .on_change(cx.listener(|this, start: &SectionStart, _, cx| {
                                        this.draft.start = *start;
                                        cx.notify();
                                    })),
                            ),
                        )
                    })),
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
    let Some(settings) = form.update(cx, |form, cx| form.validated(cx)) else {
        return false;
    };
    let scope = form.read(cx).scope;
    let _ = editor.update(cx, |editor, cx| {
        editor.set_page_settings(scope, settings, window, cx)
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
        let shown = self.editor.clone();
        let form = cx.new(|cx| {
            let draft = shown.read(cx).page_settings();
            let scopes = shown.read(cx).page_scopes();
            PageSetupForm::new(draft, scopes, window, cx)
        });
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
                .title("页面设置")
                .w(px(480.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| apply(&form, &editor, window, cx)
                })
                .footer(
                    DialogFooter::new().cancel("cancel-page-setup").child(
                        Button::new("apply-page-setup")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }
}
