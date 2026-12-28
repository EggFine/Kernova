//! 开始: 剪贴板, 字体, 段落, 样式 and 编辑, as Word lays them out, with the
//! font and size lists and the colour palettes they need.

use super::{EditorCommand, Small, group};
use crate::colours;
use crate::workspace::style_names::style_title;
use crate::workspace::{Find, Replace, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::*;
use kernova_document::{
    Alignment, Color, Document, LineSpacing, ListKind, RunProps, Style, StyleId, StyleKind,
};
use kernova_editor::actions as editor_actions;
use kernova_editor::fonts::{self, FontBook};
use kernova_editor::layout::to_hsla;
use kernova_editor::legible::legible;
use kernova_editor::{CaseChange, Formatting};
use neo_look::Hex;
use neo_ui::ribbon::{
    RibbonButton, RibbonGallery, RibbonGalleryItem, RibbonGroup, RibbonSplitButton, ribbon_row,
    ribbon_rows,
};
use neo_ui::{
    Button, ColourSwatches, DropdownMenu as _, MenuItem, Popover, Select, SelectOption, SelectSize,
    Tooltip,
};
use std::rc::Rc;

/// Chinese font sizes, as Chinese Word lists them first, in points.
pub(in crate::workspace) const NAMED_SIZES: &[(&str, f32)] = &[
    ("初号", 42.0),
    ("小初", 36.0),
    ("一号", 26.0),
    ("小一", 24.0),
    ("二号", 22.0),
    ("小二", 18.0),
    ("三号", 16.0),
    ("小三", 15.0),
    ("四号", 14.0),
    ("小四", 12.0),
    ("五号", 10.5),
    ("小五", 9.0),
    ("六号", 7.5),
    ("小六", 6.5),
    ("七号", 5.5),
    ("八号", 5.0),
];
pub(in crate::workspace) const POINT_SIZES: &[f32] = &[
    5.0, 5.5, 6.5, 7.5, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0,
    28.0, 36.0, 48.0, 72.0,
];

/// Word's highlight colors.
const HIGHLIGHT_COLORS: &[(&str, Color)] = &[
    ("黄色", Color::rgb(0xFF, 0xFF, 0x00)),
    ("鲜绿", Color::rgb(0x00, 0xFF, 0x00)),
    ("青绿", Color::rgb(0x00, 0xFF, 0xFF)),
    ("粉红", Color::rgb(0xFF, 0x00, 0xFF)),
    ("蓝色", Color::rgb(0x00, 0x00, 0xFF)),
    ("红色", Color::rgb(0xFF, 0x00, 0x00)),
    ("深蓝", Color::rgb(0x00, 0x00, 0x80)),
    ("青色", Color::rgb(0x00, 0x80, 0x80)),
    ("绿色", Color::rgb(0x00, 0x80, 0x00)),
    ("紫罗兰", Color::rgb(0x80, 0x00, 0x80)),
    ("深红", Color::rgb(0x80, 0x00, 0x00)),
    ("深黄", Color::rgb(0x80, 0x80, 0x00)),
    ("灰色 50%", Color::rgb(0x80, 0x80, 0x80)),
    ("灰色 25%", Color::rgb(0xC0, 0xC0, 0xC0)),
    ("黑色", Color::rgb(0x00, 0x00, 0x00)),
];

/// How many styles the gallery's row shows; the rest are under 其他.
const STYLES_SHOWN: usize = 3;

/// The fonts the font lists offer, all of them or only the Chinese ones:
/// each its family, shown by its name (宋体 for SimSun). A search finds a
/// font by its family's name too, as Word's list does: "SimSun" finds 宋体.
pub(crate) fn font_options(fonts: &FontBook, chinese: bool) -> Rc<[SelectOption<SharedString>]> {
    fonts
        .families()
        .into_iter()
        .filter(|family| !chinese || fonts::is_chinese_family(family))
        .map(|family| {
            let title = fonts::display_name(&family).to_owned();
            let aliases = std::iter::once(family.clone())
                .chain(fonts::alias(&family).map(SharedString::from));
            SelectOption::new(family.clone(), title.clone())
                .search_aliases(aliases)
                .preview(move |_, _| {
                    div()
                        .font_family(family.clone())
                        .truncate()
                        .child(title.clone())
                })
        })
        .collect()
}

/// The sizes the size lists offer, Chinese Word's named ones then points,
/// each by its place in the list: 12 points is in it twice, as 小四 and 12.
pub(in crate::workspace) fn size_options() -> Rc<[SelectOption<usize>]> {
    NAMED_SIZES
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .chain(POINT_SIZES.iter().map(|points| size_label(*points)))
        .enumerate()
        .map(|(at, title)| SelectOption::new(at, title))
        .collect()
}

/// The points of the size lists' choice at `at`.
pub(in crate::workspace) fn size_points(at: usize) -> Option<f32> {
    match NAMED_SIZES.get(at) {
        Some((_, points)) => Some(*points),
        None => POINT_SIZES.get(at - NAMED_SIZES.len()).copied(),
    }
}

/// The size lists' choice for `points`: `kept` while it is that size, so
/// that a size picked by its number stays shown as one, else the first of
/// that size.
pub(in crate::workspace) fn size_choice(points: f32, kept: Option<usize>) -> Option<usize> {
    kept.filter(|&at| size_points(at) == Some(points))
        .or_else(|| {
            (0..NAMED_SIZES.len() + POINT_SIZES.len()).find(|&at| size_points(at) == Some(points))
        })
}

/// Which color palette is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum Palette {
    TextColor,
    Highlight,
}

/// The font and size lists, kept in step with the formatting at the
/// cursor, and which palette or picker is open.
pub(in crate::workspace) struct FormatControls {
    font_options: Rc<[SelectOption<SharedString>]>,
    size_options: Rc<[SelectOption<usize>]>,
    pub(in crate::workspace) fonts: FontBook,
    open_palette: Option<Palette>,
    /// The colours the highlight's and the font colour's buttons apply:
    /// those used last, Word's yellow and red to begin with.
    last_highlight: Option<Color>,
    last_text_color: Option<Color>,
    /// The font colours used lately, the latest first.
    pub(in crate::workspace) recent_colors: Vec<Hex>,
    /// Whether the insert-table grid is open, and the rows and columns of
    /// the table it would insert.
    pub(super) table_picker_open: bool,
    pub(super) table_size: (usize, usize),
    /// The font family and size at the cursor, shown by name when they are
    /// not in their lists, and the size list's choice for that size.
    family_shown: SharedString,
    size_shown: f32,
    size_chosen: Option<usize>,
    /// Whether text is selected. The lists then show the formatting at the
    /// cursor without choosing it, so that picking that same font or size
    /// still applies it to the whole selection, which may hold others.
    selecting: bool,
}

impl FormatControls {
    /// Offers these fonts in place of the system's, for a test that needs
    /// fonts this machine may not have.
    #[cfg(test)]
    pub(in crate::workspace) fn use_fonts(&mut self, fonts: FontBook) {
        self.font_options = font_options(&fonts, false);
        self.fonts = fonts;
    }

    pub(in crate::workspace) fn new(window: &Window) -> Self {
        let fonts = FontBook::new(window.text_system().all_font_names());
        FormatControls {
            font_options: font_options(&fonts, false),
            size_options: size_options(),
            fonts,
            open_palette: None,
            last_highlight: Some(Color::rgb(0xFF, 0xFF, 0x00)),
            last_text_color: Some(Color::rgb(0xFF, 0x00, 0x00)),
            recent_colors: Vec::new(),
            table_picker_open: false,
            table_size: (0, 0),
            family_shown: SharedString::default(),
            size_shown: 0.0,
            size_chosen: None,
            selecting: false,
        }
    }
}

/// The paragraph styles the gallery shows, as Word's does: the quick styles,
/// in the order that is recommended, and `current`, the one in use, whatever
/// it is. The headings are all there, one after another, also those a file
/// says to show only once the one before is used.
fn style_choices(doc: &Document, current: &StyleId) -> Vec<(StyleId, SharedString)> {
    let is_shown = |style: &&Style| {
        let listing = style.listing();
        let is_shown = listing.quick && (!listing.hidden || style.outline_level.is_some());
        style.kind == StyleKind::Paragraph && (is_shown || style.id == *current)
    };
    let mut choices: Vec<(bool, u8, SharedString, StyleId)> = (doc.styles().iter())
        .filter(is_shown)
        .map(|style| {
            let is_first = style.id == StyleId::NORMAL;
            let priority = style.listing().priority;
            (!is_first, priority, style_title(style), style.id.clone())
        })
        .collect();
    choices.sort();
    let choices = choices.into_iter();
    choices.map(|(.., title, id)| (id, title)).collect()
}

/// How wide the sample of a style may be in its tile of the gallery: the
/// tile without the space at its sides.
fn sample_width(window: &Window) -> Pixels {
    (neo_look::RIBBON_TILE.to_pixels(window.rem_size()) - px(10.)).max(px(20.))
}

/// The sample of a style that fits a tile, and its size: all of it a little
/// smaller if that is enough, or else as many whole letters as fit.
fn fitting_sample(font: &Font, size: Pixels, window: &Window) -> (SharedString, Pixels) {
    const SAMPLE: &str = "AaBbCcDd";
    /// How much smaller letters may be without the styles looking the same.
    const LEAST: f32 = 0.8;
    let room = sample_width(window);
    let width = |text: &str| {
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text.to_owned().into(), size, &[run], None);
        line.width()
    };
    let whole = width(SAMPLE);
    if whole <= room {
        return (SAMPLE.into(), size);
    }
    if whole * LEAST <= room {
        return (SAMPLE.into(), (size * (room / whole)).floor());
    }
    let shorter = (1..SAMPLE.len()).rev().map(|len| &SAMPLE[..len]);
    let fits = shorter.into_iter().find(|text| width(text) <= room);
    (fits.unwrap_or("A").into(), size)
}

pub(in crate::workspace) fn size_label(points: f32) -> String {
    if points.fract() == 0.0 {
        format!("{points:.0}")
    } else {
        format!("{points}")
    }
}

impl Workspace {
    /// Shows the formatting at the cursor in the font and size lists.
    pub(in crate::workspace) fn sync_format_controls(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let formatting = editor.formatting();
        let selecting = !editor.selection().is_collapsed();
        let format = &mut self.format;
        format.selecting = selecting;
        let requested = if formatting.east_asian {
            formatting.font_family_east_asia.as_deref()
        } else {
            formatting.font_family.as_deref()
        };
        format.family_shown = format
            .fonts
            .document_family(requested, formatting.east_asian);
        format.size_shown = formatting.font_size;
        format.size_chosen = size_choice(formatting.font_size, format.size_chosen);
    }

    fn choose_font(&mut self, family: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let family = family.to_string();
        // As in Word: a Chinese font applies to Chinese and Latin text, any
        // other font to Latin text only.
        let chinese = fonts::is_chinese_family(&family);
        self.format_text(window, cx, move |props| {
            props.font_family = Some(family.clone());
            if chinese {
                props.font_family_east_asia = Some(family.clone());
            }
        });
    }

    fn choose_size(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(points) = size_points(at) else {
            return;
        };
        self.format.size_chosen = Some(at);
        self.format_text(window, cx, move |props| props.font_size = Some(points));
        cx.notify();
    }

    fn format_text(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(&mut RunProps),
    ) {
        self.editor
            .update(cx, |editor, cx| editor.format_selection(window, cx, f));
        self.focus_editor(window, cx);
    }

    fn apply_color(
        &mut self,
        palette: Palette,
        color: Option<Color>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format.open_palette = None;
        // The button's body applies the colour used last, as in Word.
        match palette {
            Palette::TextColor => {
                self.format.last_text_color = color;
                if let Some(color) = color {
                    colours::remember(&mut self.format.recent_colors, color);
                }
            }
            Palette::Highlight => self.format.last_highlight = color,
        }
        self.format_text(window, cx, move |props| match palette {
            Palette::TextColor => props.color = color,
            Palette::Highlight => props.highlight = color,
        });
        cx.notify();
    }

    // ----- The tab ---------------------------------------------------------

    pub(super) fn home_groups(
        &mut self,
        formatting: &Formatting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        vec![
            self.clipboard_group(cx),
            self.font_group(formatting, cx),
            self.paragraph_group(formatting, cx),
            self.styles_group(formatting, window, cx),
            self.editing_group(cx),
        ]
    }

    fn clipboard_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let cut: EditorCommand = |e, w, cx| e.cut_action(w, cx);
        let copy: EditorCommand = |e, w, cx| e.copy_action(w, cx);
        let editor = self.editor.clone();
        let painting = self.editor.read(cx).format_painter().is_some();
        let paste = RibbonSplitButton::new("paste", IconName::ClipboardPaste, "粘贴")
            .large()
            .tooltip("粘贴 (Ctrl+V)")
            .arrow_label("粘贴选项")
            .on_click(self.editor_listener(|e, w, cx| e.paste_action(w, cx), cx))
            .menu(move |menu, _, _| {
                let item = |label: &'static str, command: EditorCommand| {
                    let editor = editor.clone();
                    MenuItem::new(label).on_click(move |_, window, cx| {
                        editor.update(cx, |editor, cx| {
                            command(editor, window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        })
                    })
                };
                menu.item(item("保留源格式 (Ctrl+V)", |e, w, cx| {
                    e.paste_action(w, cx)
                }))
                .item(item("只保留文本 (Ctrl+Shift+V)", |e, w, cx| {
                    e.paste_text_only(&editor_actions::PasteTextOnly, w, cx)
                }))
            });
        let painter = Button::new("format-painter")
            .ghost()
            .compact()
            .icon(IconName::Paintbrush)
            .label("格式刷")
            .tooltip("格式刷：单击用一次，双击一直用到按 Esc (Ctrl+Alt+C / Ctrl+Alt+V)")
            .selected(painting)
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                let sticky = event.click_count() >= 2;
                this.editor.update(cx, |editor, cx| {
                    if !sticky && editor.format_painter().is_some() {
                        editor.stop_format_painter(cx);
                    } else {
                        editor.start_format_painter(sticky, cx);
                    }
                });
                this.focus_editor(window, cx);
            }));
        group("clipboard", "剪贴板", IconName::Clipboard)
            .fold_order(4)
            .child(paste)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(self.labelled_editor_button(
                        Small {
                            id: "cut",
                            icon: IconName::Scissors,
                            label: "剪切",
                            tooltip: "剪切 (Ctrl+X)",
                        },
                        cut,
                        cx,
                    )))
                    .child(ribbon_row().child(self.labelled_editor_button(
                        Small {
                            id: "copy",
                            icon: IconName::Copy,
                            label: "复制",
                            tooltip: "复制 (Ctrl+C)",
                        },
                        copy,
                        cx,
                    )))
                    .child(ribbon_row().child(painter)),
            )
    }

    fn font_group(&self, formatting: &Formatting, cx: &mut Context<Self>) -> RibbonGroup {
        let bold: EditorCommand = |e, w, cx| e.toggle_bold(&editor_actions::ToggleBold, w, cx);
        let italic: EditorCommand =
            |e, w, cx| e.toggle_italic(&editor_actions::ToggleItalic, w, cx);
        let underline: EditorCommand =
            |e, w, cx| e.toggle_underline(&editor_actions::ToggleUnderline, w, cx);
        let strike: EditorCommand =
            |e, w, cx| e.toggle_strikethrough(&editor_actions::ToggleStrikethrough, w, cx);
        let subscript: EditorCommand =
            |e, w, cx| e.toggle_subscript(&editor_actions::ToggleSubscript, w, cx);
        let superscript: EditorCommand =
            |e, w, cx| e.toggle_superscript(&editor_actions::ToggleSuperscript, w, cx);
        let grow: EditorCommand = |e, w, cx| e.grow_font(&editor_actions::GrowFont, w, cx);
        let shrink: EditorCommand = |e, w, cx| e.shrink_font(&editor_actions::ShrinkFont, w, cx);
        let clear: EditorCommand = |e, w, cx| e.clear_all_formatting(w, cx);
        let name = fonts::display_name(&self.format.family_shown);
        let tip = self
            .format
            .fonts
            .substitute(&self.format.family_shown, formatting.east_asian)
            .map_or_else(
                || name.to_owned(),
                |actual| format!("未安装{name}，当前用{}显示", fonts::display_name(&actual)),
            );
        let first_row = ribbon_row()
            // A select fills its parent, so each sits in a box of its width.
            .child(
                div()
                    .id("font-name-hint")
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .flex_none()
                    .w(rems(8.5))
                    .child(
                        Select::new("font-family", self.format.font_options.clone())
                            .size(SelectSize::Compact)
                            .searchable(true)
                            .menu_width(rems(15.))
                            .selected(
                                (!self.format.selecting).then(|| self.format.family_shown.clone()),
                            )
                            .shown_text(fonts::display_name(&self.format.family_shown).to_owned())
                            .accessibility_label("字体")
                            .on_change(cx.listener(|this, family: &SharedString, window, cx| {
                                this.choose_font(family, window, cx)
                            })),
                    ),
            )
            .child(
                div().flex_none().w(rems(4.5)).child(
                    Select::new("font-size", self.format.size_options.clone())
                        .size(SelectSize::Compact)
                        .selected(self.format.size_chosen.filter(|_| !self.format.selecting))
                        .shown_text(
                            self.format
                                .size_chosen
                                .and_then(|at| self.format.size_options.get(at))
                                .map_or_else(
                                    || size_label(self.format.size_shown).into(),
                                    |option| option.label().clone(),
                                ),
                        )
                        .accessibility_label("字号")
                        .on_change(cx.listener(|this, at: &usize, window, cx| {
                            this.choose_size(*at, window, cx)
                        })),
                ),
            )
            .child(self.small_button(
                Small {
                    id: "grow-font",
                    icon: IconName::AArrowUp,
                    label: "增大字号",
                    tooltip: "增大字号 (Ctrl+Shift+>)",
                },
                false,
                grow,
                cx,
            ))
            .child(self.small_button(
                Small {
                    id: "shrink-font",
                    icon: IconName::AArrowDown,
                    label: "减小字号",
                    tooltip: "减小字号 (Ctrl+Shift+<)",
                },
                false,
                shrink,
                cx,
            ))
            .child(self.change_case_menu())
            .child(self.small_button(
                Small {
                    id: "clear-formatting",
                    icon: IconName::RemoveFormatting,
                    label: "清除所有格式",
                    tooltip: "清除所有格式：只留下文字，突出显示和链接保留",
                },
                false,
                clear,
                cx,
            ));
        let toggles: [(Small, bool, EditorCommand); 6] = [
            (
                Small {
                    id: "bold",
                    icon: IconName::Bold,
                    label: "加粗",
                    tooltip: "加粗 (Ctrl+B)",
                },
                formatting.bold,
                bold,
            ),
            (
                Small {
                    id: "italic",
                    icon: IconName::Italic,
                    label: "倾斜",
                    tooltip: "倾斜 (Ctrl+I)",
                },
                formatting.italic,
                italic,
            ),
            (
                Small {
                    id: "underline",
                    icon: IconName::Underline,
                    label: "下划线",
                    tooltip: "下划线 (Ctrl+U)",
                },
                formatting.underline,
                underline,
            ),
            (
                Small {
                    id: "strike",
                    icon: IconName::Strikethrough,
                    label: "删除线",
                    tooltip: "删除线 (Ctrl+Shift+X)",
                },
                formatting.strikethrough,
                strike,
            ),
            (
                Small {
                    id: "subscript",
                    icon: IconName::Subscript,
                    label: "下标",
                    tooltip: "下标 (Ctrl+Shift+-)",
                },
                formatting.subscript,
                subscript,
            ),
            (
                Small {
                    id: "superscript",
                    icon: IconName::Superscript,
                    label: "上标",
                    tooltip: "上标 (Ctrl+Shift+=)",
                },
                formatting.superscript,
                superscript,
            ),
        ];
        let mut second_row = ribbon_row();
        for (small, on, command) in toggles {
            second_row = second_row.child(self.small_button(small, on, command, cx));
        }
        let second_row = second_row
            .child(self.highlight_button(formatting.highlight, cx))
            .child(self.text_color_button(formatting.color, cx));
        group("font", "字体", IconName::Type)
            .fold_order(2)
            .launcher(
                "字体 (Ctrl+D)",
                cx.listener(|this, _, window, cx| {
                    this.edit_font(&super::super::EditFont, window, cx)
                }),
            )
            .child(
                ribbon_rows()
                    .child(first_row)
                    .child(second_row)
                    .child(self.typography_row()),
            )
    }

    /// 更改大小写, with Word's choices.
    fn change_case_menu(&self) -> impl IntoElement {
        let editor = self.editor.clone();
        Button::new("change-case")
            .ghost()
            .compact()
            .icon(IconName::CaseSensitive)
            .accessibility_label("更改大小写")
            .tooltip("更改大小写 (Shift+F3)")
            .dropdown_menu(move |menu, _, _| {
                CaseChange::ALL.iter().fold(menu, |menu, change| {
                    let editor = editor.clone();
                    let change = *change;
                    menu.item(
                        MenuItem::new(change.label()).on_click(move |_, window, cx| {
                            editor.update(cx, |editor, cx| {
                                editor.change_case(change, window, cx);
                                window.focus(&editor.focus_handle(cx), cx);
                            })
                        }),
                    )
                })
            })
    }

    fn paragraph_group(&self, formatting: &Formatting, cx: &mut Context<Self>) -> RibbonGroup {
        let bullets: EditorCommand =
            |e, w, cx| e.toggle_bullet_list(&editor_actions::ToggleBulletList, w, cx);
        let numbers: EditorCommand =
            |e, w, cx| e.toggle_numbered_list(&editor_actions::ToggleNumberedList, w, cx);
        let decrease: EditorCommand =
            |e, w, cx| e.decrease_indent(&editor_actions::DecreaseIndent, w, cx);
        let increase: EditorCommand =
            |e, w, cx| e.increase_indent(&editor_actions::IncreaseIndent, w, cx);
        let marks: EditorCommand =
            |e, w, cx| e.toggle_formatting_marks(&editor_actions::ToggleFormattingMarks, w, cx);
        let left: EditorCommand = |e, w, cx| e.align_left(&editor_actions::AlignLeft, w, cx);
        let center: EditorCommand = |e, w, cx| e.align_center(&editor_actions::AlignCenter, w, cx);
        let right: EditorCommand = |e, w, cx| e.align_right(&editor_actions::AlignRight, w, cx);
        let justify: EditorCommand =
            |e, w, cx| e.align_justify(&editor_actions::AlignJustify, w, cx);
        let aligned = |alignment: Alignment| formatting.alignment == alignment;
        let showing_marks = self.editor.read(cx).shows_formatting_marks();
        let first: [(Small, bool, EditorCommand); 5] = [
            (
                Small {
                    id: "bullets",
                    icon: IconName::List,
                    label: "项目符号",
                    tooltip: "项目符号 (Ctrl+Shift+L)",
                },
                formatting.list == Some(ListKind::Bullet),
                bullets,
            ),
            (
                Small {
                    id: "numbers",
                    icon: IconName::ListOrdered,
                    label: "编号",
                    tooltip: "编号",
                },
                formatting.list == Some(ListKind::Ordered),
                numbers,
            ),
            (
                Small {
                    id: "decrease-indent",
                    icon: IconName::ListIndentDecrease,
                    label: "减少缩进量",
                    tooltip: "减少缩进量 (Ctrl+Shift+M)",
                },
                false,
                decrease,
            ),
            (
                Small {
                    id: "increase-indent",
                    icon: IconName::ListIndentIncrease,
                    label: "增加缩进量",
                    tooltip: "增加缩进量 (Ctrl+M)",
                },
                false,
                increase,
            ),
            (
                Small {
                    id: "formatting-marks",
                    icon: IconName::Pilcrow,
                    label: "全部显示",
                    tooltip: "全部显示 (Ctrl+*)：显示段落标记和其他编辑标记",
                },
                showing_marks,
                marks,
            ),
        ];
        let second: [(Small, bool, EditorCommand); 4] = [
            (
                Small {
                    id: "align-left",
                    icon: IconName::TextAlignStart,
                    label: "左对齐",
                    tooltip: "左对齐 (Ctrl+L)",
                },
                aligned(Alignment::Left),
                left,
            ),
            (
                Small {
                    id: "align-center",
                    icon: IconName::TextAlignCenter,
                    label: "居中",
                    tooltip: "居中 (Ctrl+E)",
                },
                aligned(Alignment::Center),
                center,
            ),
            (
                Small {
                    id: "align-right",
                    icon: IconName::TextAlignEnd,
                    label: "右对齐",
                    tooltip: "右对齐 (Ctrl+R)",
                },
                aligned(Alignment::Right),
                right,
            ),
            (
                Small {
                    id: "align-justify",
                    icon: IconName::TextAlignJustify,
                    label: "两端对齐",
                    tooltip: "两端对齐 (Ctrl+J)",
                },
                aligned(Alignment::Justify),
                justify,
            ),
        ];
        let mut first_row = ribbon_row();
        for (small, on, command) in first {
            first_row = first_row.child(self.small_button(small, on, command, cx));
        }
        let mut second_row = ribbon_row();
        for (small, on, command) in second {
            second_row = second_row.child(self.small_button(small, on, command, cx));
        }
        let second_row = second_row.child(self.line_spacing_menu(formatting, cx));
        group("paragraph", "段落", IconName::Pilcrow)
            .fold_order(3)
            .launcher(
                "段落设置",
                cx.listener(|this, _, window, cx| {
                    this.edit_paragraph(&super::super::EditParagraph, window, cx)
                }),
            )
            .child(ribbon_rows().child(first_row).child(second_row))
    }

    fn styles_group(
        &self,
        formatting: &Formatting,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> RibbonGroup {
        let editor = self.editor.read(cx);
        let doc = editor.document();
        let theme = cx.theme();
        let foreground = theme.foreground;
        // What the gallery stands on in the ribbon, opened, and chosen.
        let grounds = [theme.background, theme.popover, theme.accent];
        let current = formatting.style.clone();
        let items: Vec<RibbonGalleryItem> = style_choices(doc, &current)
            .into_iter()
            .map(|(id, title)| {
                // Each style shows in its own font, size and colour, as
                // Word's gallery shows them: black in the window's text
                // colour, and any other so that it can be read there.
                let run = doc.styles().resolve_paragraph(&id).run;
                let named = run.font_family.as_deref();
                let named = named.map(|name| doc.theme().fonts.resolve(name));
                let family = self.format.fonts.latin(named);
                let size = run
                    .font_size
                    .unwrap_or(kernova_editor::layout::DEFAULT_FONT_SIZE_PT);
                let pixels = (size * 96.0 / 72.0).min(20.0);
                let color =
                    run.color
                        .filter(|color| *color != Color::BLACK)
                        .map_or(foreground, |color| {
                            grounds
                                .iter()
                                .fold(to_hsla(color), |color, ground| legible(color, *ground))
                        });
                let (bold, italic) = (run.bold == Some(true), run.italic == Some(true));
                let mut font = gpui_kit::font(family);
                if bold {
                    font.weight = FontWeight::BOLD;
                }
                if italic {
                    font.style = FontStyle::Italic;
                }
                let name = title.clone();
                let id = SharedString::from(id.as_str().to_owned());
                RibbonGalleryItem::new(id.clone(), title).preview(move |window, _| {
                    let (sample, size) = fitting_sample(&font, px(pixels), window);
                    let name = name.clone();
                    div()
                        .id(id.clone())
                        .size_full()
                        .flex()
                        .items_center()
                        .font(font.clone())
                        .text_size(size)
                        .line_height(relative(1.2))
                        .text_color(color)
                        .whitespace_nowrap()
                        .child(sample)
                        // The name under it may not fit.
                        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                        .into_any_element()
                })
            })
            .collect();
        group("styles", "样式", IconName::Palette)
            .fold_order(1)
            .launcher(
                "样式窗格 (Ctrl+Alt+Shift+S)",
                cx.listener(|this, _, window, cx| {
                    this.show_styles(!this.shows_styles(), window, cx)
                }),
            )
            .child(
                RibbonGallery::new("styles", "样式")
                    .visible(STYLES_SHOWN)
                    .items(items)
                    .selected(Some(SharedString::from(current.as_str().to_owned())))
                    .on_select(cx.listener(|this, id: &SharedString, window, cx| {
                        let style = StyleId::new(id.as_ref());
                        this.editor
                            .update(cx, |editor, cx| editor.apply_style(style, window, cx));
                        this.focus_editor(window, cx);
                    })),
            )
    }

    fn editing_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let editor = self.editor.clone();
        let select = Button::new("select-menu")
            .ghost()
            .compact()
            .icon(IconName::SquareDashedMousePointer)
            .label("选择")
            .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size(rems(0.75)))
            .dropdown_menu(move |menu, _, _| {
                let editor = editor.clone();
                menu.item(
                    MenuItem::new("全选 (Ctrl+A)").on_click(move |_, window, cx| {
                        editor.update(cx, |editor, cx| {
                            editor.select_all_action(window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        });
                    }),
                )
            });
        group("editing", "编辑", IconName::Search)
            .fold_order(0)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(self.labelled_button(
                        Small {
                            id: "find-command",
                            icon: IconName::Search,
                            label: "查找",
                            tooltip: "查找 (Ctrl+F)",
                        },
                        cx,
                        |this, window, cx| this.find(&Find, window, cx),
                    )))
                    .child(ribbon_row().child(self.labelled_button(
                        Small {
                            id: "replace-command",
                            icon: IconName::Replace,
                            label: "替换",
                            tooltip: "替换 (Ctrl+H)",
                        },
                        cx,
                        |this, window, cx| this.replace(&Replace, window, cx),
                    )))
                    .child(ribbon_row().child(select)),
            )
    }

    /// Line spacing, with Word's usual choices, and the 段落 dialog.
    fn line_spacing_menu(
        &self,
        formatting: &Formatting,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        const CHOICES: [(&str, f32); 6] = [
            ("1.0", 1.0),
            ("1.15", 1.15),
            ("1.5", 1.5),
            ("2.0", 2.0),
            ("2.5", 2.5),
            ("3.0", 3.0),
        ];
        let editor = self.editor.clone();
        let workspace = cx.entity().downgrade();
        let current = formatting.line_spacing;
        Button::new("line-spacing")
            .ghost()
            .compact()
            .icon(IconName::ListChevronsUpDown)
            .accessibility_label("行距")
            .tooltip("行距")
            .dropdown_menu(move |menu, _, _| {
                let menu = CHOICES.iter().fold(menu, |menu, (label, multiple)| {
                    let editor = editor.clone();
                    let spacing = LineSpacing::Multiple(*multiple);
                    menu.item(MenuItem::new(*label).checked(current == spacing).on_click(
                        move |_, window, cx| {
                            editor.update(cx, |editor, cx| {
                                editor.set_line_spacing(spacing, window, cx);
                                window.focus(&editor.focus_handle(cx), cx);
                            });
                        },
                    ))
                });
                let workspace = workspace.clone();
                menu.separator()
                    .item(MenuItem::new("行距选项…").on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            this.edit_paragraph(&super::super::EditParagraph, window, cx)
                        });
                    }))
            })
    }

    /// The font colour's split button: its body applies the colour used
    /// last, its arrow opens Word's menu of the theme's colours, the
    /// standard ones and those used lately.
    fn text_color_button(&self, now: Option<Color>, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, last) = (Palette::TextColor, self.format.last_text_color);
        let colors = self.editor.read(cx).document().theme().palette();
        let shown = cx.entity().downgrade();
        let menu = colours::menu(
            "text-color-menu",
            "字体颜色",
            colors,
            now,
            &self.format.recent_colors,
        )
        .automatic("自动")
        .on_pick(move |pick, window, cx| {
            let color = colours::picked(&colors, pick);
            let _ = shown.update(cx, |this, cx| {
                this.apply_color(palette, color, window, cx);
            });
        });
        let last_name = last.map_or("自动".into(), colours::name);
        let button = RibbonSplitButton::new("text-color", IconName::Baseline, "字体颜色")
            .tooltip(format!("字体颜色：{last_name}"))
            .arrow_label("字体颜色选项…");
        self.color_button(button, palette, last, menu.into_any_element(), cx)
    }

    /// The highlight's split button, with Word's fifteen colours for it.
    fn highlight_button(&self, now: Option<Color>, cx: &mut Context<Self>) -> impl IntoElement {
        let (palette, last) = (Palette::Highlight, self.format.last_highlight);
        let named = |hex: Hex| {
            let mut colors = HIGHLIGHT_COLORS.iter();
            let known = colors.find(|(_, color)| colours::to_hex(*color) == hex);
            known.map(|(name, color)| (SharedString::from(*name), *color))
        };
        let label = "文本突出显示颜色";
        let shown = cx.entity().downgrade();
        let swatches = ColourSwatches::new(
            "highlight-colors",
            HIGHLIGHT_COLORS
                .iter()
                .map(|(_, color)| colours::to_hex(*color)),
            5,
        )
        .selected(now.map(colours::to_hex))
        .named(move |hex| named(hex).map(|(name, _)| name).unwrap_or_default())
        .accessibility_label(label)
        .on_pick(move |hex, window, cx| {
            let color = named(hex).map(|(_, color)| color);
            let _ = shown.update(cx, |this, cx| {
                this.apply_color(palette, color, window, cx);
            });
        });
        let menu = v_flex().gap_1().child(swatches).child(
            Button::new("highlight-clear")
                .ghost()
                .small()
                .w_full()
                .label("无颜色")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_color(palette, None, window, cx)
                })),
        );
        let last_name = last.and_then(|color| named(colours::to_hex(color)));
        let last_name = last_name.map_or("无颜色".into(), |(name, _)| name);
        let button = RibbonSplitButton::new("highlight", IconName::Highlighter, label)
            .tooltip(format!("{label}：{last_name}"))
            .arrow_label(format!("{label}选项…"));
        self.color_button(button, palette, last, menu.into_any_element(), cx)
    }

    /// A colour's split button with what it does: its body applies `last`,
    /// and its arrow opens `menu`.
    fn color_button(
        &self,
        button: RibbonSplitButton,
        palette: Palette,
        last: Option<Color>,
        menu: AnyElement,
        cx: &mut Context<Self>,
    ) -> RibbonSplitButton {
        let open = self.format.open_palette == Some(palette);
        let on_open_change = cx.listener(move |this, open: &bool, _, cx| {
            this.format.open_palette = open.then_some(palette);
            cx.notify();
        });
        let id = match palette {
            Palette::TextColor => "text-color-popover",
            Palette::Highlight => "highlight-popover",
        };
        button
            .on_click(
                cx.listener(move |this, _, window, cx| this.apply_color(palette, last, window, cx)),
            )
            .with_arrow(move |arrow| {
                Popover::new(id)
                    .open(open)
                    .on_open_change(on_open_change)
                    .trigger(arrow.selected(open))
                    .p_2()
                    .child(menu)
                    .into_any_element()
            })
    }
}

/// A large button whose command is the workspace's.
pub(super) fn workspace_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tooltip: &'static str,
    cx: &mut Context<Workspace>,
    command: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) -> RibbonButton {
    RibbonButton::new(id, icon, label)
        .tooltip(tooltip)
        .on_click(cx.listener(move |this, _, window, cx| command(this, window, cx)))
}

impl Workspace {
    fn typography_row(&self) -> impl IntoElement {
        let editor = self.editor.downgrade();
        let chinese = editor.clone();
        ribbon_row()
            .child(
                Button::new("advanced-size")
                    .ghost()
                    .compact()
                    .icon(IconName::Ratio)
                    .label("字符间距")
                    .tooltip("设置精确字号、缩放、间距和位置")
                    .on_click(move |_, w, cx| {
                        let Some(e) = editor.upgrade() else { return };
                        let ed = e.read(cx);
                        let at = ed.selection().head;
                        let t = ed
                            .document()
                            .paragraph(at.block)
                            .and_then(|p| p.props_at(at.offset).typography)
                            .unwrap_or_default();
                        let values = [
                            ("字号（磅，1–1638）", ed.formatting().font_size.to_string()),
                            ("字符宽度（%，1–600）", t.width.unwrap_or(100).to_string()),
                            (
                                "间距（磅，负数为紧缩）",
                                (t.spacing_twips as f32 / 20.).to_string(),
                            ),
                            (
                                "位置（磅，负数为降低）",
                                (t.rise_half_points as f32 / 2.).to_string(),
                            ),
                        ];
                        crate::entry::open(
                            "字体和字符间距",
                            values,
                            w,
                            cx,
                            move |values, w, cx| {
                                let number = |i: usize, low: f32, high: f32| {
                                    values[i]
                                        .trim()
                                        .parse::<f32>()
                                        .ok()
                                        .filter(|v| (low..=high).contains(v))
                                        .ok_or_else(|| {
                                            format!("第 {} 项应在 {low} 和 {high} 之间。", i + 1)
                                        })
                                };
                                let size = (number(0, 1., 1638.)? * 2.).round() / 2.;
                                let scale = number(1, 1., 600.)?.round() as u16;
                                let spacing = (number(2, -100., 100.)? * 20.).round() as i16;
                                let position = (number(3, -1584., 1584.)? * 2.).round() as i16;
                                e.update(cx, |ed, cx| {
                                    ed.format_selection(w, cx, |props| {
                                        props.font_size = Some(size);
                                        let t = props.typography_mut();
                                        t.width = (scale != 100).then_some(scale);
                                        t.spacing_twips = spacing;
                                        t.rise_half_points = position;
                                        if t == &Default::default() {
                                            props.typography = None
                                        }
                                    })
                                });
                                Ok(())
                            },
                        );
                    }),
            )
            .child(
                Button::new("east-asian-layout")
                    .ghost()
                    .compact()
                    .icon(IconName::TextAlignCenter)
                    .label("拼音指南")
                    .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size(rems(0.75)))
                    .dropdown_menu(move |menu, _, _| {
                        [
                            "为选中文本标注拼音",
                            "手动输入读音…",
                            "去除拼音",
                            "首字下沉两行",
                            "竖排当前段落",
                        ]
                        .into_iter()
                        .enumerate()
                        .fold(menu, |m, (index, label)| {
                            let weak = chinese.clone();
                            m.item(MenuItem::new(label).on_click(move |_, w, cx| {
                                let Some(editor) = weak.upgrade() else { return };
                                if index == 1 {
                                    crate::entry::open(
                                        "拼音指南",
                                        [("选中文字的读音", String::new())],
                                        w,
                                        cx,
                                        move |values, w, cx| {
                                            let ruby = values[0].trim();
                                            if ruby.is_empty() || ruby.chars().count() > 120 {
                                                return Err("请填写 1 到 120 个字符。".into());
                                            }
                                            editor.update(cx, |ed, cx| {
                                                ed.format_selection(w, cx, |p| {
                                                    p.typography_mut().ruby = Some(ruby.to_owned())
                                                })
                                            });
                                            Ok(())
                                        },
                                    );
                                } else {
                                    editor.update(cx, |ed, cx| match index {
                                        0 => ed.annotate_pinyin(w, cx),
                                        2 => ed.format_selection(w, cx, |p| {
                                            if p.typography.is_some() {
                                                p.typography_mut().ruby = None;
                                            }
                                        }),
                                        _ => ed.paragraph_initial(index == 4, w, cx),
                                    });
                                }
                            }))
                        })
                    }),
            )
    }
}
