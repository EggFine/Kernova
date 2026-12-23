//! The dialog that makes a style or changes one, as Word's 修改样式 does:
//! its name, what it is based on and what comes after it, its text and its
//! paragraphs' formatting, with a sample of it all.

use super::describe::{describe, new_name, next_title, taken_by};
use crate::colours;
use crate::workspace::Workspace;
use crate::workspace::font_dialog::{Font, FontForm};
use crate::workspace::paragraph::ParagraphForm;
use crate::workspace::style_names::{is_built_in, style_title};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Color, Document, Style, StyleId, StyleKind};
use kernova_editor::layout::DEFAULT_FONT_SIZE_PT;
use kernova_editor::{Editor, StyleLook, goes_round, new_style_id, style_sample, style_to_look};
use neo_ui::{
    Button, Checkbox, ColourMenu, Dialog, DialogFooter, Input, Segmented, Select, SelectOption,
    SelectSize,
};
use std::rc::Rc;

/// The least room for the page of the form that shows, so that the sample
/// under it stays where it is from page to page.
const PAGE: f32 = 268.;

/// As tall as the fields beside it.
const CONTROL: Rems = Rems(1.75);

/// The pages of the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Font,
    Paragraph,
}

/// The dialog's state while it is open.
pub(super) struct StyleForm {
    workspace: WeakEntity<Workspace>,
    editor: Entity<Editor>,
    /// Whether the style is not in the document yet.
    is_new: bool,
    /// The style as it was opened with, or as it was when the forms were
    /// last filled in: what they change comes on top.
    style: Style,
    name: Entity<InputState>,
    page: Page,
    font: Entity<FontForm>,
    paragraph: Entity<ParagraphForm>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// The two pages, saying how a style looks.
fn forms(
    style: &Style,
    workspace: &Workspace,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<FontForm>, Entity<ParagraphForm>) {
    let fonts = workspace.format.fonts.clone();
    let recent = workspace.format.recent_colors.clone();
    let doc = workspace.editor.read(cx).document();
    let look = StyleLook::of_new(doc, style);
    let font = Font::of(&look.run, &fonts, &doc.theme().fonts);
    let palette = doc.theme().palette();
    let font = cx.new(|_| FontForm::new(font, &fonts, palette, recent).without_preview());
    let width = look.run.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT);
    let paragraph = cx.new(|cx| ParagraphForm::new(&look.paragraph, width, window, cx).compact());
    (font, paragraph)
}

impl StyleForm {
    fn new(
        style: Style,
        is_new: bool,
        workspace: &Workspace,
        owner: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = if is_new {
            style.name.clone().into()
        } else {
            style_title(&style)
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let renamed = cx.subscribe(&name, |this, _, event, cx| {
            if let InputEvent::Change = event {
                this.error = None;
                cx.notify();
            }
        });
        let editor = workspace.editor.clone();
        let (font, paragraph) = forms(&style, workspace, window, cx);
        let mut form = StyleForm {
            workspace: owner,
            editor,
            is_new,
            style,
            name,
            page: Page::Font,
            font,
            paragraph,
            error: None,
            _subscriptions: vec![renamed],
        };
        form.watch(cx);
        form
    }

    /// Shows the sample again as the forms change.
    fn watch(&mut self, cx: &mut Context<Self>) {
        self._subscriptions.truncate(1);
        self._subscriptions
            .push(cx.observe(&self.font, |_, _, cx| cx.notify()));
        self._subscriptions
            .push(cx.observe(&self.paragraph, |_, _, cx| cx.notify()));
    }

    /// Fills the forms in from the style again, after something else of it
    /// changed how it looks.
    fn fill_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let style = &self.style;
        (self.font, self.paragraph) =
            workspace.update(cx, |workspace, cx| forms(style, workspace, window, cx));
        self.watch(cx);
        cx.notify();
    }

    /// The style as the forms make it, or why it cannot be made.
    fn made(&self, cx: &App) -> Result<Style, SharedString> {
        let doc = self.editor.read(cx).document();
        let mut look = StyleLook::of_new(doc, &self.style);
        let font = self.font.read(cx).change();
        font.apply(&mut look.run);
        // The automatic colour is black, over a style of another one.
        look.run.color = look.run.color.or(Some(Color::BLACK));
        if self.style.kind == StyleKind::Paragraph {
            self.paragraph
                .read(cx)
                .change(cx)?
                .apply(&mut look.paragraph);
        }
        let mut style = self.style.clone();
        style_to_look(doc, &mut style, &look);
        Ok(style)
    }

    /// The style to keep, if all of it can be used. Otherwise says why not.
    fn checked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Style> {
        let checked = self.named(cx).and_then(|name| {
            let mut style = self.made(cx)?;
            if self.is_new {
                let old = std::mem::replace(
                    &mut style.id,
                    new_style_id(self.editor.read(cx).document(), &name),
                );
                if style.next == Some(old) {
                    style.next = Some(style.id.clone());
                }
            }
            style.name = name;
            Ok(style)
        });
        match checked {
            Ok(style) => Some(style),
            Err(error) => {
                // One of the numbers on the paragraphs' page.
                if self.paragraph.read(cx).change(cx).is_err() {
                    self.page = Page::Paragraph;
                    self.paragraph.update(cx, |form, cx| form.validated(cx));
                } else {
                    self.error = Some(error);
                    self.name.update(cx, |name, cx| name.focus(window, cx));
                }
                cx.notify();
                None
            }
        }
    }

    /// The name typed, if a style may have it.
    fn named(&self, cx: &App) -> Result<String, SharedString> {
        if !self.can_rename() {
            return Ok(self.style.name.clone());
        }
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err("样式要有名称。".into());
        }
        if name.contains([',', ';', '，', '；']) {
            // Word files list a style's other names after commas.
            return Err("名称里不能有逗号和分号。".into());
        }
        let doc = self.editor.read(cx).document();
        let own = (!self.is_new).then_some(&self.style.id);
        match taken_by(doc, &name, own) {
            Some(_) => Err(format!("已经有叫“{name}”的样式了。").into()),
            None => Ok(name),
        }
    }

    /// The names of the built-in styles stay, as in Word.
    fn can_rename(&self) -> bool {
        self.is_new || !is_built_in(&self.style)
    }

    /// Changes something of the style other than its formatting, which keeps
    /// what the forms have said so far.
    fn change(
        &mut self,
        change: impl FnOnce(&mut Style),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.made(cx) {
            Ok(style) => {
                self.style = style;
                change(&mut self.style);
                self.error = None;
                self.fill_in(window, cx);
            }
            Err(_) => {
                self.page = Page::Paragraph;
                self.paragraph.update(cx, |form, cx| form.validated(cx));
                cx.notify();
            }
        }
    }

    fn choose_kind(&mut self, kind: StyleKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.style.kind {
            return;
        }
        let name = self.style.name.clone();
        let editor = self.editor.read(cx);
        self.style = editor.style_from_selection(kind, name);
        self.page = Page::Font;
        self.fill_in(window, cx);
    }

    /// The styles that `is_offered` says yes to, by their names.
    fn styles(
        doc: &Document,
        none: Option<&'static str>,
        is_offered: impl Fn(&Style) -> bool,
    ) -> Vec<SelectOption<Option<StyleId>>> {
        let mut styles: Vec<&Style> = (doc.styles().iter())
            .filter(|style| is_offered(style))
            .collect();
        styles.sort_by_key(|style| (style.listing().hidden, style.listing().priority));
        let none = none.map(|title| SelectOption::new(None, title));
        let options = styles
            .into_iter()
            .map(|style| SelectOption::new(Some(style.id.clone()), style_title(style)));
        none.into_iter().chain(options).collect()
    }

    /// A field with its name before it.
    fn named_field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(div().flex_none().w(rems(3.)).text_sm().child(label))
            .child(div().flex_1().min_w_0().child(control))
    }
}

impl Render for StyleForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let doc = self.editor.read(cx).document();
        let (id, kind) = (self.style.id.clone(), self.style.kind);
        let is_paragraph = kind == StyleKind::Paragraph;
        let bases = Self::styles(doc, Some("（无样式）"), |style| {
            style.kind == kind && style.id != id && !goes_round(doc, &id, &style.id)
        });
        let title_of = |id: &Option<StyleId>| {
            let style = id.as_ref().and_then(|id| doc.styles().get(id));
            style.map_or("（无样式）".into(), style_title)
        };
        let base_shown = title_of(&self.style.based_on);
        // A new style is not in the document's list, and comes after itself.
        let mut nexts = Self::styles(doc, None, |style| {
            style.kind == StyleKind::Paragraph && style.id != id
        });
        let own_name: SharedString = "和它一样".into();
        nexts.insert(0, SelectOption::new(Some(id.clone()), own_name.clone()));
        let next = self.style.next.clone().unwrap_or(id.clone());
        let next_shown = match next == id {
            true => own_name,
            false => title_of(&Some(next.clone())),
        };
        let made = self.made(cx);
        let shown = made.as_ref().unwrap_or(&self.style);
        let mut said = describe(doc, shown);
        if let Some(next) = next_title(doc, shown).filter(|_| is_paragraph) {
            said = format!("{said}；下一段用“{next}”");
        }
        let fonts = self.workspace.upgrade();
        let fonts = fonts.map(|workspace| workspace.read(cx).format.fonts.clone());
        let sample = fonts.map(|fonts| style_sample(doc, shown, fonts));
        let theme = cx.theme();
        let (border, muted, danger) = (theme.border, theme.muted_foreground, theme.danger);
        let kinds: Rc<[SelectOption<StyleKind>]> = Rc::new([
            SelectOption::new(StyleKind::Paragraph, "段落"),
            SelectOption::new(StyleKind::Character, "字符"),
        ]);
        let page = if is_paragraph { self.page } else { Page::Font };
        let quick = Checkbox::new("style-is-quick")
            .label("添加到样式库")
            .checked(self.style.listing().quick)
            .on_click(cx.listener(|this, quick: &bool, _, cx| {
                let mut listing = this.style.listing();
                listing.quick = *quick;
                this.style.listing = Some(listing);
                cx.notify();
            }));
        let name = match self.can_rename() {
            true => Input::new(&self.name)
                .small()
                .accessibility_label("名称")
                .into_any_element(),
            false => h_flex()
                .id("style-name")
                .h(CONTROL)
                .text_sm()
                .child(style_title(&self.style))
                .tooltip(neo_ui::tooltip("自带的样式不能改名"))
                .test_support()
                .into_any_element(),
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_4()
                    .child(Self::named_field("名称", name))
                    .child(Self::named_field(
                        "类型",
                        Select::new("style-kind", kinds)
                            .size(SelectSize::Small)
                            .selected(Some(kind))
                            .disabled(!self.is_new)
                            .accessibility_label("样式类型")
                            .on_change(cx.listener(|this, kind: &StyleKind, window, cx| {
                                this.choose_kind(*kind, window, cx)
                            })),
                    )),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(Self::named_field(
                        "基于",
                        Select::new("style-base", Rc::from(bases))
                            .size(SelectSize::Small)
                            .searchable(true)
                            .selected(Some(self.style.based_on.clone()))
                            .shown_text(base_shown)
                            .accessibility_label("基于哪个样式")
                            .on_change(cx.listener(|this, base: &Option<StyleId>, window, cx| {
                                let base = base.clone();
                                this.change(|style| style.based_on = base, window, cx)
                            })),
                    ))
                    .child(Self::named_field(
                        "下一段",
                        Select::new("style-next", Rc::from(nexts))
                            .size(SelectSize::Small)
                            .searchable(true)
                            .selected(Some(Some(next)))
                            .shown_text(next_shown)
                            .disabled(!is_paragraph)
                            .accessibility_label("下一段用的样式")
                            .on_change(cx.listener(|this, next: &Option<StyleId>, window, cx| {
                                let next = next.clone();
                                this.change(|style| style.next = next, window, cx)
                            })),
                    )),
            )
            .child(
                h_flex()
                    .gap_4()
                    .justify_between()
                    .children(is_paragraph.then(|| {
                        Segmented::new("style-page")
                            .trough()
                            .small()
                            .child("字体")
                            .child("段落")
                            .selected_index(usize::from(page == Page::Paragraph))
                            .on_click(cx.listener(|this, at: &usize, _, cx| {
                                this.page = [Page::Font, Page::Paragraph][*at];
                                cx.notify();
                            }))
                    }))
                    .child(quick),
            )
            .child(div().min_h(px(PAGE)).map(|holder| match page {
                Page::Font => holder.child(self.font.clone()),
                Page::Paragraph => holder.child(self.paragraph.clone()),
            }))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("style-sample")
                            .h(px(96.))
                            .w_full()
                            .rounded_md()
                            .overflow_hidden()
                            .border_1()
                            .border_color(border)
                            .children(sample),
                    )
                    .child(
                        div()
                            .id("style-says")
                            .text_xs()
                            .text_color(muted)
                            .line_clamp(2)
                            .min_h(rems(2.))
                            .child(said),
                    ),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .id("style-error")
                        .role(Role::Alert)
                        .test_support()
                        .text_sm()
                        .text_color(danger)
                        .child(error),
                )
            })
    }
}

/// Keeps the style if it can be used. Returns whether the dialog may close.
fn apply(form: &Entity<StyleForm>, window: &mut Window, cx: &mut App) -> bool {
    let Some(style) = form.update(cx, |form, cx| form.checked(window, cx)) else {
        return false;
    };
    let (workspace, editor, is_new, color) = {
        let form = form.read(cx);
        let color = style.run.color.map(colours::to_hex);
        let color = color.filter(|_| style.run.color != form.style.run.color);
        (
            form.workspace.clone(),
            form.editor.clone(),
            form.is_new,
            color,
        )
    };
    if let Some(color) = color {
        let _ = workspace.update(cx, |workspace, _| {
            ColourMenu::remember(&mut workspace.format.recent_colors, color)
        });
    }
    editor.update(cx, |editor, cx| {
        let is_same = editor.document().styles().get(&style.id) == Some(&style);
        if !is_same {
            editor.put_style(style, is_new, window, cx);
        }
        window.focus(&editor.focus_handle(cx), cx);
    });
    true
}

impl Workspace {
    /// The dialog for a new style that looks as the selection does.
    pub(in crate::workspace) fn new_style(
        &mut self,
        kind: StyleKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let name = new_name(editor.document());
        let style = editor.style_from_selection(kind, name);
        self.edit_style(style, true, window, cx);
    }

    /// The dialog for a style of the document.
    pub(in crate::workspace) fn modify_style(
        &mut self,
        id: &StyleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let style = self.editor.read(cx).document().styles().get(id).cloned();
        if let Some(style) = style {
            self.edit_style(style, false, window, cx);
        }
    }

    fn edit_style(
        &mut self,
        style: Style,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let form = cx.new(|cx| StyleForm::new(style, is_new, self, owner, window, cx));
        Dialog::open(window, cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if apply(&form, window, cx) {
                        window.close_dialog(cx);
                    }
                }
            };
            dialog
                .title(if is_new {
                    "新建样式"
                } else {
                    "修改样式"
                })
                .w(px(560.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    move |_, window, cx| apply(&form, window, cx)
                })
                .footer(
                    DialogFooter::new().cancel("cancel-style").child(
                        Button::new("apply-style")
                            .primary()
                            .label("确定")
                            .on_click(ok),
                    ),
                )
        });
    }
}
