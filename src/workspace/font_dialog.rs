//! The 字体 dialog (Ctrl+D, and the 字体 group's launcher): the Chinese and
//! the Western font, the font style, the size, the colour, underline and the
//! effects, with a preview, as Word's dialog of that name has them.
//!
//! As with the 段落 dialog, only what is changed in it is applied, so text
//! selected together keeps what differs within it.

use super::ribbon::{font_options, size_choice, size_label, size_options, size_points};
use super::{EditFont, Workspace};
use crate::colours;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_document::{Color, Palette, RunProps, ThemeFonts, VerticalAlign};
use kernova_editor::Formatting;
use kernova_editor::fonts::{FontBook, display_name};
use kernova_editor::layout::{DEFAULT_FONT_SIZE_PT, to_hsla};
use neo_look::Hex;
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, Popover, Segmented, Select, SelectOption, SelectSize,
};
use std::rc::Rc;

/// Word's 字形: the four combinations of bold and italic.
const FONT_STYLES: [(&str, bool, bool); 4] = [
    ("常规", false, false),
    ("倾斜", false, true),
    ("加粗", true, false),
    ("加粗 倾斜", true, true),
];

/// The text formatting the dialog edits: what it was opened with, or what
/// it shows now.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Font {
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
    /// The formatting of a style's text, all of it said.
    pub(super) fn of(run: &RunProps, fonts: &FontBook, theme: &ThemeFonts) -> Self {
        let named = |font: &Option<String>| {
            let font = font.as_deref();
            font.map(|font| theme.resolve(font).to_owned())
        };
        Font {
            east_asian: fonts.document_family(named(&run.font_family_east_asia).as_deref(), true),
            latin: fonts.document_family(named(&run.font_family).as_deref(), false),
            bold: run.bold == Some(true),
            italic: run.italic == Some(true),
            size: run.font_size.unwrap_or(DEFAULT_FONT_SIZE_PT),
            color: run.color,
            underline: run.underline == Some(true),
            strikethrough: run.strikethrough == Some(true),
            vertical: (run.vertical_align).filter(|align| *align != VerticalAlign::Baseline),
        }
    }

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
pub(super) struct Change {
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

    pub(super) fn apply(&self, props: &mut RunProps) {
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

/// The dialog's state while it is open, and the 字体 page of a style's
/// dialog.
pub(super) struct FontForm {
    /// Whether it shows a sample of the font, which a style's dialog does
    /// itself.
    has_preview: bool,
    fonts: FontBook,
    before: Font,
    now: Font,
    east_asian_options: Rc<[SelectOption<SharedString>]>,
    latin_options: Rc<[SelectOption<SharedString>]>,
    size_options: Rc<[SelectOption<usize>]>,
    /// The size list's choice: 小四 and 12 are both 12 points.
    size_chosen: Option<usize>,
    /// The document's colours, for the colour menu.
    palette: Palette,
    recent_colors: Vec<Hex>,
    color_open: bool,
}

impl FontForm {
    pub(super) fn new(
        font: Font,
        fonts: &FontBook,
        palette: Palette,
        recent_colors: Vec<Hex>,
    ) -> Self {
        FontForm {
            has_preview: true,
            fonts: fonts.clone(),
            before: font.clone(),
            size_chosen: size_choice(font.size, None),
            now: font,
            east_asian_options: font_options(fonts, true),
            latin_options: font_options(fonts, false),
            size_options: size_options(),
            palette,
            recent_colors,
            color_open: false,
        }
    }

    pub(super) fn without_preview(mut self) -> Self {
        self.has_preview = false;
        self
    }

    pub(super) fn change(&self) -> Change {
        Change::between(&self.before, &self.now)
    }

    /// The colour chosen, which opens the menu the ribbon has.
    fn color_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.now.color;
        let name = now.map_or("自动".into(), colours::name);
        let palette = self.palette;
        let shown = cx.entity().downgrade();
        let menu = colours::menu(
            "font-dialog-color-menu",
            "字体颜色",
            self.palette,
            now,
            &self.recent_colors,
        )
        .automatic("自动")
        .on_pick(move |pick, _, cx| {
            let color = colours::picked(&palette, pick);
            let _ = shown.update(cx, |this, cx| {
                this.now.color = color;
                this.color_open = false;
                cx.notify();
            });
        });
        let field = Button::new("font-color")
            .outline()
            .small()
            .w_full()
            .accessibility_label(format!("字体颜色，{name}"))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(colours::swatch(
                        now.unwrap_or(Color::BLACK),
                        cx.theme().border,
                    ))
                    .child(div().flex_1().min_w_0().truncate().text_left().child(name))
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(rems(0.875))
                            .flex_none()
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        Popover::new("font-color-popover")
            .open(self.color_open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.color_open = *open;
                cx.notify();
            }))
            .trigger(field.selected(self.color_open))
            .p_2()
            .child(menu)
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
            .child(piece(
                "微软卓越",
                &self.fonts.east_asian(Some(&font.east_asian)),
            ))
            .child(piece("AaBbCc", &self.fonts.latin(Some(&font.latin))))
    }
}

impl Render for FontForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = FONT_STYLES
            .iter()
            .position(|(_, bold, italic)| *bold == self.now.bold && *italic == self.now.italic)
            .unwrap_or(0);
        let vertical = self.now.vertical;
        let common = self.now.east_asian == self.now.latin
            && self.fonts.substitute(&self.now.east_asian, true)
                == self.fonts.substitute(&self.now.latin, false);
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
                            Select::new("font-east-asian", self.east_asian_options.clone())
                                .size(SelectSize::Small)
                                .searchable(true)
                                .selected(Some(self.now.east_asian.clone()))
                                .shown_text(display_name(&self.now.east_asian).to_owned())
                                .accessibility_label("中文字体")
                                .on_change(cx.listener(|this, family: &SharedString, _, cx| {
                                    this.now.east_asian = family.clone();
                                    cx.notify();
                                }))
                                .into_any_element(),
                        )),
                    )
                    .child(
                        div().w(px(150.)).child(column(
                            "字号",
                            Select::new("font-dialog-size", self.size_options.clone())
                                .size(SelectSize::Small)
                                .selected(self.size_chosen)
                                .shown_text(size_label(self.now.size))
                                .accessibility_label("字号")
                                .on_change(cx.listener(|this, at: &usize, _, cx| {
                                    if let Some(points) = size_points(*at) {
                                        this.size_chosen = Some(*at);
                                        this.now.size = points;
                                        cx.notify();
                                    }
                                }))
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
                            Select::new("font-latin", self.latin_options.clone())
                                .size(SelectSize::Small)
                                .searchable(true)
                                .selected(Some(self.now.latin.clone()))
                                .shown_text(display_name(&self.now.latin).to_owned())
                                .accessibility_label("西文字体")
                                .on_change(cx.listener(|this, family: &SharedString, _, cx| {
                                    this.now.latin = family.clone();
                                    cx.notify();
                                }))
                                .into_any_element(),
                        )),
                    )
                    .child(
                        div()
                            .w(px(150.))
                            .child(column("字体颜色", self.color_field(cx).into_any_element())),
                    ),
            )
            .child(column(
                "字形",
                Segmented::new("font-style")
                    .joined()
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
            .children(
                [(&self.now.east_asian, true), (&self.now.latin, false)]
                    .into_iter()
                    .filter_map(|(name, east)| {
                        if !east && common {
                            return None;
                        }
                        let fallback = self.fonts.substitute(name, east)?;
                        let label = if common {
                            ""
                        } else if east {
                            "中文"
                        } else {
                            "西文"
                        };
                        Some(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "未安装{}字体“{}”，用“{}”显示。",
                                    label,
                                    display_name(name),
                                    display_name(&fallback)
                                )),
                        )
                    }),
            )
            .when(self.has_preview, |form| {
                form.child(column("预览", self.preview(cx).into_any_element()))
            })
    }
}

/// Applies what the form changed to the selection, or to the text typed
/// next at a cursor.
fn apply(
    form: &Entity<FontForm>,
    workspace: &WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut App,
) {
    let change = form.read(cx).change();
    if change.is_empty() {
        return;
    }
    let _ = workspace.update(cx, |workspace, cx| {
        if let Some(Some(color)) = change.color {
            colours::remember(&mut workspace.format.recent_colors, color);
        }
        workspace.editor.update(cx, |editor, cx| {
            editor.format_selection(window, cx, |props| change.apply(props));
            window.focus(&editor.focus_handle(cx), cx);
        });
    });
}

impl Workspace {
    pub(super) fn edit_font(&mut self, _: &EditFont, window: &mut Window, cx: &mut Context<Self>) {
        let formatting = self.editor.read(cx).formatting();
        let fonts = self.format.fonts.clone();
        let east_asian = fonts.document_family(formatting.font_family_east_asia.as_deref(), true);
        let latin = fonts.document_family(formatting.font_family.as_deref(), false);
        let font = Font::from_formatting(&formatting, east_asian, latin);
        let palette = self.editor.read(cx).document().theme().palette();
        let recent = self.format.recent_colors.clone();
        let form = cx.new(|_| FontForm::new(font, &fonts, palette, recent));
        let workspace = cx.entity().downgrade();
        Dialog::open(window, cx, move |dialog, _, _| {
            let ok = {
                let form = form.clone();
                let workspace = workspace.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    apply(&form, &workspace, window, cx);
                    window.close_dialog(cx);
                }
            };
            dialog
                .title("字体")
                .w(px(520.))
                .child(form.clone())
                .on_ok({
                    let form = form.clone();
                    let workspace = workspace.clone();
                    move |_, window, cx| {
                        apply(&form, &workspace, window, cx);
                        true
                    }
                })
                .footer(
                    DialogFooter::new().cancel("cancel-font").child(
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
    fn changing_size_preserves_both_missing_word_fonts() {
        let fonts = FontBook::new(["KaiTi".to_owned(), "Liberation Serif".to_owned()]);
        let mut run = RunProps {
            font_family_east_asia: Some("楷体_GB2312".into()),
            font_family: Some("Times New Roman".into()),
            ..RunProps::default()
        };
        let before = Font::of(&run, &fonts, &ThemeFonts::default());
        assert_eq!(before.east_asian.as_ref(), "楷体_GB2312");
        assert_eq!(before.latin.as_ref(), "Times New Roman");
        let mut after = before.clone();
        after.size = 22.;
        Change::between(&before, &after).apply(&mut run);
        assert_eq!(run.font_size, Some(22.));
        assert_eq!(run.font_family_east_asia.as_deref(), Some("楷体_GB2312"));
        assert_eq!(run.font_family.as_deref(), Some("Times New Roman"));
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
        after.color = None;
        let mut props = RunProps {
            color: Some(Color::rgb(0xFF, 0, 0)),
            ..RunProps::default()
        };
        Change::between(&before, &after).apply(&mut props);
        assert_eq!(props.color, None);
    }
}
