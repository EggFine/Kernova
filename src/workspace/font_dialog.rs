//! The 字体 dialog (Ctrl+D, and the 字体 group's launcher): the Chinese and
//! the Western font, the font style, the size, the colour, underline and the
//! effects, with a preview, as Word's dialog of that name has them.
//!
//! As with the 段落 dialog, only what is changed in it is applied, so text
//! selected together keeps what differs within it.

use super::ribbon::{FontChoice, SizeChoice, TEXT_COLORS, font_choices, size_choices, size_label};
use super::{EditFont, Workspace};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Color, RunProps, VerticalAlign};
use kernova_editor::layout::to_hsla;
use kernova_editor::{Editor, Formatting};
use neo_ui::{Button, Checkbox, Segmented};

/// Word's 字形: the four combinations of bold and italic.
const FONT_STYLES: [(&str, bool, bool); 4] = [
    ("常规", false, false),
    ("倾斜", false, true),
    ("加粗", true, false),
    ("加粗 倾斜", true, true),
];

/// The colour list's value for the style's own colour, Word's 自动.
const AUTOMATIC: &str = "auto";

#[derive(Clone)]
struct ColorChoice {
    title: SharedString,
    value: SharedString,
}

impl SelectItem for ColorChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

fn color_value(color: Option<Color>) -> SharedString {
    color.map_or_else(
        || AUTOMATIC.into(),
        |color| format!("#{}", color.to_hex()).into(),
    )
}

/// The text formatting the dialog edits: what it was opened with, or what
/// it shows now.
#[derive(Clone, Debug, PartialEq)]
struct Font {
    east_asian: SharedString,
    latin: SharedString,
    bold: bool,
    italic: bool,
    size: f32,
    color: Option<Color>,
    underline: bool,
    strikethrough: bool,
    vertical: Option<VerticalAlign>,
}

impl Font {
    fn from_formatting(
        formatting: &Formatting,
        east_asian: SharedString,
        latin: SharedString,
    ) -> Self {
        Font {
            east_asian,
            latin,
            bold: formatting.bold,
            italic: formatting.italic,
            size: formatting.font_size,
            color: formatting.color,
            underline: formatting.underline,
            strikethrough: formatting.strikethrough,
            vertical: if formatting.superscript {
                Some(VerticalAlign::Superscript)
            } else if formatting.subscript {
                Some(VerticalAlign::Subscript)
            } else {
                None
            },
        }
    }
}

/// What the dialog changes: each field the person changed, and only those.
#[derive(Clone, Debug, Default, PartialEq)]
struct Change {
    east_asian: Option<String>,
    latin: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    size: Option<f32>,
    color: Option<Option<Color>>,
    underline: Option<bool>,
    strikethrough: Option<bool>,
    vertical: Option<Option<VerticalAlign>>,
}

impl Change {
    fn between(before: &Font, after: &Font) -> Self {
        let changed = |a: bool, b: bool| (a != b).then_some(b);
        Change {
            east_asian: (before.east_asian != after.east_asian)
                .then(|| after.east_asian.to_string()),
            latin: (before.latin != after.latin).then(|| after.latin.to_string()),
            bold: changed(before.bold, after.bold),
            italic: changed(before.italic, after.italic),
            size: (before.size != after.size).then_some(after.size),
            color: (before.color != after.color).then_some(after.color),
            underline: changed(before.underline, after.underline),
            strikethrough: changed(before.strikethrough, after.strikethrough),
            vertical: (before.vertical != after.vertical).then_some(after.vertical),
        }
    }

    fn is_empty(&self) -> bool {
        *self == Change::default()
    }

    fn apply(&self, props: &mut RunProps) {
        if let Some(family) = &self.east_asian {
            props.font_family_east_asia = Some(family.clone());
        }
        if let Some(family) = &self.latin {
            props.font_family = Some(family.clone());
        }
        if let Some(bold) = self.bold {
            props.bold = Some(bold);
        }
        if let Some(italic) = self.italic {
            props.italic = Some(italic);
        }
        if let Some(size) = self.size {
            props.font_size = Some(size);
        }
        if let Some(color) = self.color {
            props.color = color;
        }
        if let Some(underline) = self.underline {
            props.underline = Some(underline);
        }
        if let Some(strikethrough) = self.strikethrough {
            props.strikethrough = Some(strikethrough);
        }
        if let Some(vertical) = self.vertical {
            props.vertical_align = vertical;
        }
    }
}

/// The dialog's state while it is open.
struct FontForm {
    before: Font,
    now: Font,
    east_asian: Entity<SelectState<SearchableVec<FontChoice>>>,
    latin: Entity<SelectState<SearchableVec<FontChoice>>>,
    size: Entity<SelectState<Vec<SizeChoice>>>,
    color: Entity<SelectState<Vec<ColorChoice>>>,
    _subscriptions: Vec<Subscription>,
}

impl FontForm {
    fn new(
        font: Font,
        fonts: &kernova_editor::fonts::FontBook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let east_asian = cx.new(|cx| {
            let mut state = SelectState::new(
                SearchableVec::new(font_choices(fonts, true)),
                None,
                window,
                cx,
            )
            .searchable(true);
            state.set_selected_value(&font.east_asian, window, cx);
            state
        });
        let latin = cx.new(|cx| {
            let mut state = SelectState::new(
                SearchableVec::new(font_choices(fonts, false)),
                None,
                window,
                cx,
            )
            .searchable(true);
            state.set_selected_value(&font.latin, window, cx);
            state
        });
        let size = cx.new(|cx| {
            let mut state = SelectState::new(size_choices(), None, window, cx);
            state.set_selected_value(&font.size, window, cx);
            state
        });
        let colors: Vec<ColorChoice> = std::iter::once(ColorChoice {
            title: "自动".into(),
            value: AUTOMATIC.into(),
        })
        .chain(TEXT_COLORS.iter().map(|(name, color)| ColorChoice {
            title: (*name).into(),
            value: color_value(Some(*color)),
        }))
        .collect();
        let color = cx.new(|cx| {
            let mut state = SelectState::new(colors, None, window, cx);
            state.set_selected_value(&color_value(font.color), window, cx);
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &east_asian,
                window,
                |this, _, event: &SelectEvent<SearchableVec<FontChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(family)) = event {
                        this.now.east_asian = family.clone();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &latin,
                window,
                |this, _, event: &SelectEvent<SearchableVec<FontChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(family)) = event {
                        this.now.latin = family.clone();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &size,
                window,
                |this, _, event: &SelectEvent<Vec<SizeChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(points)) = event {
                        this.now.size = *points;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &color,
                window,
                |this, _, event: &SelectEvent<Vec<ColorChoice>>, _, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.now.color = Color::from_hex(value);
                        cx.notify();
                    }
                },
            ),
        ];
        FontForm {
            before: font.clone(),
            now: font,
            east_asian,
            latin,
            size,
            color,
            _subscriptions: subscriptions,
        }
    }

    fn change(&self) -> Change {
        Change::between(&self.before, &self.now)
    }

    /// The sample text, in the font chosen: Word's preview shows Chinese and
    /// Latin text together.
    fn preview(&self, cx: &App) -> impl IntoElement {
        let font = &self.now;
        let size = (font.size * 96.0 / 72.0).min(36.0);
        let shown = if font.vertical.is_some() {
            size * 0.65
        } else {
            size
        };
        let raise = match font.vertical {
            Some(VerticalAlign::Superscript) => -size * 0.35,
            Some(VerticalAlign::Subscript) => size * 0.15,
            _ => 0.0,
        };
        let piece = |text: &'static str, family: &SharedString| {
            div()
                .relative()
                .top(px(raise))
                .font_family(family.clone())
                .text_size(px(shown))
                .when(font.bold, |text| text.font_weight(FontWeight::BOLD))
                .when(font.italic, |text| text.italic())
                .when(font.underline, |text| text.underline())
                .when(font.strikethrough, |text| text.line_through())
                .child(text)
        };
        h_flex()
            .id("font-preview")
            .h(px(72.))
            .w_full()
            .items_center()
            .justify_center()
            .gap_2()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            // The page, white as in Word, whatever the theme.
            .bg(to_hsla(Color::rgb(0xFF, 0xFF, 0xFF)))
            .text_color(to_hsla(font.color.unwrap_or(Color::BLACK)))
            .child(piece("微软卓越", &font.east_asian))
            .child(piece("AaBbCc", &font.latin))
    }
}

impl Render for FontForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = FONT_STYLES
            .iter()
            .position(|(_, bold, italic)| *bold == self.now.bold && *italic == self.now.italic)
            .unwrap_or(0);
        let vertical = self.now.vertical;
        // Laid out as Word's dialog is: the fonts beside the size and the
        // colour, then the font style, the effects in a row and the preview.
        let column = |label: &'static str, control: AnyElement| {
            v_flex()
                .gap_1()
                .child(div().text_sm().child(label))
                .child(control)
        };
        let effect = |id: &'static str, label: &'static str, checked: bool| {
            Checkbox::new(id).label(label).checked(checked)
        };
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div().flex_1().child(column(
                            "中文字体",
                            neo_ui::select_small(&self.east_asian, cx)
                                .search_placeholder("搜索字体")
                                .accessibility_label("中文字体")
                                .into_any_element(),
                        )),
                    )
                    .child(
                        div().w(px(150.)).child(column(
                            "字号",
                            neo_ui::select_small(&self.size, cx)
                                .placeholder(size_label(self.now.size))
                                .accessibility_label("字号")
                                .into_any_element(),
                        )),
                    ),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(
                        div().flex_1().child(column(
                            "西文字体",
                            neo_ui::select_small(&self.latin, cx)
                                .search_placeholder("搜索字体")
                                .accessibility_label("西文字体")
                                .into_any_element(),
                        )),
                    )
                    .child(
                        div().w(px(150.)).child(column(
                            "字体颜色",
                            neo_ui::select_small(&self.color, cx)
                                .accessibility_label("字体颜色")
                                .into_any_element(),
                        )),
                    ),
            )
            .child(column(
                "字形",
                Segmented::new("font-style")
                    .small()
                    .child(FONT_STYLES[0].0)
                    .child(FONT_STYLES[1].0)
                    .child(FONT_STYLES[2].0)
                    .child(FONT_STYLES[3].0)
                    .selected_index(style)
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        let (_, bold, italic) = FONT_STYLES[*ix];
                        this.now.bold = bold;
                        this.now.italic = italic;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(column(
                "效果",
                h_flex()
                    .gap_5()
                    .child(
                        effect("font-underline", "下划线", self.now.underline).on_click(
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.now.underline = *checked;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        effect("font-strikethrough", "删除线", self.now.strikethrough).on_click(
                            cx.listener(|this, checked: &bool, _, cx| {
                                this.now.strikethrough = *checked;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        effect(
                            "font-superscript",
                            "上标",
                            vertical == Some(VerticalAlign::Superscript),
                        )
                        .on_click(cx.listener(
                            |this, checked: &bool, _, cx| {
                                this.now.vertical = checked.then_some(VerticalAlign::Superscript);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        effect(
                            "font-subscript",
                            "下标",
                            vertical == Some(VerticalAlign::Subscript),
                        )
                        .on_click(cx.listener(
                            |this, checked: &bool, _, cx| {
                                this.now.vertical = checked.then_some(VerticalAlign::Subscript);
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element(),
            ))
            .child(column("预览", self.preview(cx).into_any_element()))
    }
}

/// Applies what the form changed to the selection, or to the text typed
/// next at a cursor.
fn apply(form: &Entity<FontForm>, editor: &WeakEntity<Editor>, window: &mut Window, cx: &mut App) {
    let change = form.read(cx).change();
    if !change.is_empty() {
        let _ = editor.update(cx, |editor, cx| {
            editor.format_selection(window, cx, |props| change.apply(props));
            window.focus(&editor.focus_handle(cx), cx);
        });
    }
}

impl Workspace {
    pub(super) fn edit_font(&mut self, _: &EditFont, window: &mut Window, cx: &mut Context<Self>) {
        let formatting = self.editor.read(cx).formatting();
        let fonts = self.format.fonts.clone();
        let east_asian = fonts.east_asian(formatting.font_family_east_asia.as_deref());
        let latin = fonts.latin(formatting.font_family.as_deref());
        let font = Font::from_formatting(&formatting, east_asian, latin);
        let form = cx.new(|cx| FontForm::new(font, &fonts, window, cx));
        let editor = self.editor.downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                let editor = editor.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    apply(&form, &editor, window, cx);
                    window.close_dialog(cx);
                }
            };
            dialog
                .title("字体")
                .w(px(520.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let editor = editor.clone();
                    move |_, window, cx| {
                        apply(&form, &editor, window, cx);
                        true
                    }
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-font")
                                .outline()
                                .label("取消")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("apply-font")
                                .primary()
                                .label("确定")
                                .on_click(ok),
                        ),
                )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        Font {
            east_asian: "宋体".into(),
            latin: "Times New Roman".into(),
            bold: false,
            italic: true,
            size: 10.5,
            color: None,
            underline: false,
            strikethrough: false,
            vertical: None,
        }
    }

    #[::core::prelude::v1::test]
    fn only_what_changed_is_applied() {
        let before = font();
        assert!(Change::between(&before, &before).is_empty());
        let mut after = before.clone();
        after.bold = true;
        after.vertical = Some(VerticalAlign::Superscript);
        let change = Change::between(&before, &after);
        let mut props = RunProps {
            italic: Some(false),
            font_size: Some(20.0),
            ..RunProps::default()
        };
        change.apply(&mut props);
        assert_eq!(props.bold, Some(true));
        assert_eq!(props.vertical_align, Some(VerticalAlign::Superscript));
        // What was not touched in the dialog keeps the text's own.
        assert_eq!(props.italic, Some(false));
        assert_eq!(props.font_size, Some(20.0));
        assert_eq!(props.font_family, None);
    }

    #[::core::prelude::v1::test]
    fn a_colour_goes_back_to_automatic() {
        let mut before = font();
        before.color = Some(Color::rgb(0xFF, 0, 0));
        let mut after = before.clone();
        after.color = Color::from_hex(AUTOMATIC);
        let mut props = RunProps {
            color: Some(Color::rgb(0xFF, 0, 0)),
            ..RunProps::default()
        };
        Change::between(&before, &after).apply(&mut props);
        assert_eq!(props.color, None);
    }
}
