//! 开始: 剪贴板, 字体, 段落, 样式 and 编辑, as Word lays them out, with the
//! font and size lists and the colour palettes they need.

use super::{EditorCommand, Small, group};
use crate::workspace::{Find, Replace, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_document::{
    Alignment, Color, Document, LineSpacing, ListKind, RunProps, Style, StyleId, StyleKind,
};
use kernova_editor::Formatting;
use kernova_editor::actions as editor_actions;
use kernova_editor::fonts::{self, FontBook};
use kernova_editor::layout::to_hsla;
use neo_look::CONTROL_XS;
use neo_ui::Button;
use neo_ui::ribbon::{
    RibbonButton, RibbonGallery, RibbonGalleryItem, RibbonGroup, ribbon_row, ribbon_rows,
};

/// Chinese font sizes, as Chinese Word lists them first, in points.
const NAMED_SIZES: &[(&str, f32)] = &[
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
const POINT_SIZES: &[f32] = &[
    5.0, 5.5, 6.5, 7.5, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0,
    28.0, 36.0, 48.0, 72.0,
];

/// Word's standard text colors. They are document colors, not interface
/// colors, so they stay the same in every theme.
const TEXT_COLORS: &[(&str, Color)] = &[
    ("深红", Color::rgb(0xC0, 0x00, 0x00)),
    ("红色", Color::rgb(0xFF, 0x00, 0x00)),
    ("橙色", Color::rgb(0xFF, 0xC0, 0x00)),
    ("黄色", Color::rgb(0xFF, 0xFF, 0x00)),
    ("浅绿", Color::rgb(0x92, 0xD0, 0x50)),
    ("绿色", Color::rgb(0x00, 0xB0, 0x50)),
    ("浅蓝", Color::rgb(0x00, 0xB0, 0xF0)),
    ("蓝色", Color::rgb(0x00, 0x70, 0xC0)),
    ("深蓝", Color::rgb(0x00, 0x20, 0x60)),
    ("紫色", Color::rgb(0x70, 0x30, 0xA0)),
    ("黑色", Color::rgb(0x00, 0x00, 0x00)),
    ("深灰", Color::rgb(0x40, 0x40, 0x40)),
    ("灰色", Color::rgb(0x80, 0x80, 0x80)),
    ("浅灰", Color::rgb(0xBF, 0xBF, 0xBF)),
    ("白色", Color::rgb(0xFF, 0xFF, 0xFF)),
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

/// Built-in paragraph styles, in the order the style gallery shows them.
const STYLE_ORDER: &[&str] = &[
    "Normal",
    "Title",
    "Heading1",
    "Heading2",
    "Heading3",
    "Heading4",
    "Heading5",
    "Heading6",
    "Quote",
    "CodeBlock",
];

/// How many styles the gallery's row shows; the rest are under 其他.
const STYLES_SHOWN: usize = 4;

#[derive(Clone)]
pub(in crate::workspace) struct FontChoice {
    title: SharedString,
    family: SharedString,
}

impl SelectItem for FontChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &SharedString {
        &self.family
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.title.to_lowercase().contains(&query) || self.family.to_lowercase().contains(&query)
    }
}

#[derive(Clone)]
pub(in crate::workspace) struct SizeChoice {
    title: SharedString,
    points: f32,
}

impl SelectItem for SizeChoice {
    type Value = f32;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &f32 {
        &self.points
    }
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
    font: Entity<SelectState<SearchableVec<FontChoice>>>,
    size: Entity<SelectState<Vec<SizeChoice>>>,
    fonts: FontBook,
    open_palette: Option<Palette>,
    /// Whether the insert-table grid is open, and the rows and columns of
    /// the table it would insert.
    pub(super) table_picker_open: bool,
    pub(super) table_size: (usize, usize),
    /// The font family and size shown when they are not in their lists.
    family_shown: SharedString,
    size_shown: f32,
    _subscriptions: Vec<Subscription>,
}

impl FormatControls {
    pub(in crate::workspace) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let fonts = FontBook::new(window.text_system().all_font_names());
        let font_choices: Vec<FontChoice> = fonts
            .families()
            .into_iter()
            .map(|family| FontChoice {
                title: fonts::display_name(&family).to_owned().into(),
                family,
            })
            .collect();
        let size_choices: Vec<SizeChoice> = NAMED_SIZES
            .iter()
            .map(|(name, points)| SizeChoice {
                title: (*name).into(),
                points: *points,
            })
            .chain(POINT_SIZES.iter().map(|points| SizeChoice {
                title: size_label(*points).into(),
                points: *points,
            }))
            .collect();
        let font = cx.new(|cx| {
            SelectState::new(SearchableVec::new(font_choices), None, window, cx).searchable(true)
        });
        let size = cx.new(|cx| SelectState::new(size_choices, None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&font, window, Workspace::on_font_chosen),
            cx.subscribe_in(&size, window, Workspace::on_size_chosen),
        ];
        FormatControls {
            font,
            size,
            fonts,
            open_palette: None,
            table_picker_open: false,
            table_size: (0, 0),
            family_shown: SharedString::default(),
            size_shown: 0.0,
            _subscriptions: subscriptions,
        }
    }
}

/// The paragraph styles a person can choose: the built-in ones in their
/// usual order, then the document's own by name.
fn style_choices(doc: &Document) -> Vec<(StyleId, SharedString)> {
    let styles = doc.styles();
    let choice = |style: &Style| (style.id.clone(), style_title(style));
    let mut choices: Vec<(StyleId, SharedString)> = STYLE_ORDER
        .iter()
        .filter_map(|id| styles.get(&StyleId::new(*id)))
        .filter(|style| style.kind == StyleKind::Paragraph)
        .map(choice)
        .collect();
    let mut others: Vec<(StyleId, SharedString)> = styles
        .iter()
        .filter(|style| {
            style.kind == StyleKind::Paragraph
                && style.id != StyleId::HORIZONTAL_RULE
                && !STYLE_ORDER.contains(&style.id.as_str())
        })
        .map(choice)
        .collect();
    others.sort_by(|a, b| a.1.cmp(&b.1));
    choices.extend(others);
    choices
}

fn style_title(style: &Style) -> SharedString {
    match style.id.as_str() {
        "Normal" => "正文".into(),
        "Title" => "标题".into(),
        "Quote" => "引用".into(),
        "CodeBlock" => "代码".into(),
        id => match id.strip_prefix("Heading") {
            Some(level) if level.len() == 1 => format!("标题 {level}").into(),
            _ => style.name.clone().into(),
        },
    }
}

fn size_label(points: f32) -> String {
    if points.fract() == 0.0 {
        format!("{points:.0}")
    } else {
        format!("{points}")
    }
}

impl Workspace {
    /// Shows the formatting at the cursor in the font and size lists.
    pub(in crate::workspace) fn sync_format_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let formatting = self.editor.read(cx).formatting();
        let format = &mut self.format;
        let family = if formatting.east_asian {
            format
                .fonts
                .east_asian(formatting.font_family_east_asia.as_deref())
        } else {
            format.fonts.latin(formatting.font_family.as_deref())
        };
        format.family_shown = family.clone();
        format.font.update(cx, |state, cx| {
            if state.selected_value() != Some(&family) {
                state.set_selected_value(&family, window, cx);
            }
        });

        let size = formatting.font_size;
        format.size_shown = size;
        format.size.update(cx, |state, cx| {
            // A size picked by its number stays shown as one.
            if state.selected_value() != Some(&size) {
                state.set_selected_value(&size, window, cx);
            }
        });
    }

    fn on_font_chosen(
        &mut self,
        _: &Entity<SelectState<SearchableVec<FontChoice>>>,
        event: &SelectEvent<SearchableVec<FontChoice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(family)) = event else {
            return;
        };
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

    fn on_size_chosen(
        &mut self,
        _: &Entity<SelectState<Vec<SizeChoice>>>,
        event: &SelectEvent<Vec<SizeChoice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(points)) = event else {
            return;
        };
        let points = *points;
        self.format_text(window, cx, move |props| props.font_size = Some(points));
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
        let paste: EditorCommand = |e, w, cx| e.paste_action(w, cx);
        let cut: EditorCommand = |e, w, cx| e.cut_action(w, cx);
        let copy: EditorCommand = |e, w, cx| e.copy_action(w, cx);
        group("clipboard", "剪贴板", IconName::Clipboard)
            .fold_order(4)
            .child(self.large_button(
                Small {
                    id: "paste",
                    icon: IconName::ClipboardPaste,
                    label: "粘贴",
                    tooltip: "粘贴 (Ctrl+V)",
                },
                paste,
                cx,
            ))
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(self.small_button(
                        Small {
                            id: "cut",
                            icon: IconName::Scissors,
                            label: "剪切",
                            tooltip: "剪切 (Ctrl+X)",
                        },
                        false,
                        cut,
                        cx,
                    )))
                    .child(ribbon_row().child(self.small_button(
                        Small {
                            id: "copy",
                            icon: IconName::Copy,
                            label: "复制",
                            tooltip: "复制 (Ctrl+C)",
                        },
                        false,
                        copy,
                        cx,
                    ))),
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
        group("font", "字体", IconName::Type).fold_order(2).child(
            ribbon_rows()
                .child(
                    ribbon_row()
                        // A select fills its parent, so each sits in a box of its width.
                        .child(
                            div().flex_none().w(rems(8.)).child(
                                neo_ui::select_small(&self.format.font, cx)
                                    .id("font-family")
                                    .h(CONTROL_XS)
                                    .menu_width(rems(15.))
                                    .placeholder(
                                        fonts::display_name(&self.format.family_shown).to_owned(),
                                    )
                                    .search_placeholder("搜索字体")
                                    .accessibility_label("字体"),
                            ),
                        )
                        .child(
                            div().flex_none().w(rems(4.75)).child(
                                neo_ui::select_small(&self.format.size, cx)
                                    .id("font-size")
                                    .h(CONTROL_XS)
                                    .placeholder(size_label(self.format.size_shown))
                                    .accessibility_label("字号"),
                            ),
                        ),
                )
                .child(
                    ribbon_row()
                        .child(self.small_button(
                            Small {
                                id: "bold",
                                icon: IconName::Bold,
                                label: "加粗",
                                tooltip: "加粗 (Ctrl+B)",
                            },
                            formatting.bold,
                            bold,
                            cx,
                        ))
                        .child(self.small_button(
                            Small {
                                id: "italic",
                                icon: IconName::Italic,
                                label: "倾斜",
                                tooltip: "倾斜 (Ctrl+I)",
                            },
                            formatting.italic,
                            italic,
                            cx,
                        ))
                        .child(self.small_button(
                            Small {
                                id: "underline",
                                icon: IconName::Underline,
                                label: "下划线",
                                tooltip: "下划线 (Ctrl+U)",
                            },
                            formatting.underline,
                            underline,
                            cx,
                        ))
                        .child(self.small_button(
                            Small {
                                id: "strike",
                                icon: IconName::Strikethrough,
                                label: "删除线",
                                tooltip: "删除线 (Ctrl+Shift+X)",
                            },
                            formatting.strikethrough,
                            strike,
                            cx,
                        ))
                        .child(self.palette(Palette::Highlight, cx))
                        .child(self.palette(Palette::TextColor, cx)),
                ),
        )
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
        let left: EditorCommand = |e, w, cx| e.align_left(&editor_actions::AlignLeft, w, cx);
        let center: EditorCommand = |e, w, cx| e.align_center(&editor_actions::AlignCenter, w, cx);
        let right: EditorCommand = |e, w, cx| e.align_right(&editor_actions::AlignRight, w, cx);
        let justify: EditorCommand =
            |e, w, cx| e.align_justify(&editor_actions::AlignJustify, w, cx);
        let aligned = |alignment: Alignment| formatting.alignment == alignment;
        group("paragraph", "段落", IconName::Pilcrow)
            .fold_order(3)
            .launcher(
                "段落设置",
                cx.listener(|this, _, window, cx| {
                    this.edit_paragraph(&super::super::EditParagraph, window, cx)
                }),
            )
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row()
                            .child(self.small_button(
                                Small {
                                    id: "bullets",
                                    icon: IconName::List,
                                    label: "项目符号",
                                    tooltip: "项目符号 (Ctrl+Shift+L)",
                                },
                                formatting.list == Some(ListKind::Bullet),
                                bullets,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "numbers",
                                    icon: IconName::ListOrdered,
                                    label: "编号",
                                    tooltip: "编号",
                                },
                                formatting.list == Some(ListKind::Ordered),
                                numbers,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "decrease-indent",
                                    icon: IconName::ListIndentDecrease,
                                    label: "减少缩进量",
                                    tooltip: "减少缩进量 (Ctrl+Shift+M)",
                                },
                                false,
                                decrease,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "increase-indent",
                                    icon: IconName::ListIndentIncrease,
                                    label: "增加缩进量",
                                    tooltip: "增加缩进量 (Ctrl+M)",
                                },
                                false,
                                increase,
                                cx,
                            )),
                    )
                    .child(
                        ribbon_row()
                            .child(self.small_button(
                                Small {
                                    id: "align-left",
                                    icon: IconName::TextAlignStart,
                                    label: "左对齐",
                                    tooltip: "左对齐 (Ctrl+L)",
                                },
                                aligned(Alignment::Left),
                                left,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "align-center",
                                    icon: IconName::TextAlignCenter,
                                    label: "居中",
                                    tooltip: "居中 (Ctrl+E)",
                                },
                                aligned(Alignment::Center),
                                center,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "align-right",
                                    icon: IconName::TextAlignEnd,
                                    label: "右对齐",
                                    tooltip: "右对齐 (Ctrl+R)",
                                },
                                aligned(Alignment::Right),
                                right,
                                cx,
                            ))
                            .child(self.small_button(
                                Small {
                                    id: "align-justify",
                                    icon: IconName::TextAlignJustify,
                                    label: "两端对齐",
                                    tooltip: "两端对齐 (Ctrl+J)",
                                },
                                aligned(Alignment::Justify),
                                justify,
                                cx,
                            ))
                            .child(self.line_spacing_menu(formatting, cx)),
                    ),
            )
    }

    fn styles_group(
        &self,
        formatting: &Formatting,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> RibbonGroup {
        let editor = self.editor.read(cx);
        let choices = style_choices(editor.document());
        let current = formatting.style.clone();
        group("styles", "样式", IconName::Palette)
            .fold_order(1)
            .child(
                RibbonGallery::new("styles", "样式")
                    .visible(STYLES_SHOWN)
                    .items(choices.iter().map(|(id, title)| {
                        RibbonGalleryItem::new(
                            SharedString::from(id.as_str().to_owned()),
                            title.clone(),
                        )
                    }))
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
        group("editing", "编辑", IconName::Search)
            .fold_order(0)
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row()
                            .child(self.labelled_button(
                                Small {
                                    id: "find-command",
                                    icon: IconName::Search,
                                    label: "查找",
                                    tooltip: "查找 (Ctrl+F)",
                                },
                                cx,
                                |this, window, cx| this.find(&Find, window, cx),
                            ))
                            .child(self.labelled_button(
                                Small {
                                    id: "replace-command",
                                    icon: IconName::Replace,
                                    label: "替换",
                                    tooltip: "替换 (Ctrl+H)",
                                },
                                cx,
                                |this, window, cx| this.replace(&Replace, window, cx),
                            )),
                    )
                    .child(
                        ribbon_row().child(
                            Button::new("select-menu")
                                .ghost()
                                .xsmall()
                                .icon(IconName::SquareDashedMousePointer)
                                .label("选择")
                                .child(
                                    gpui_kit::component::Icon::new(IconName::ChevronDown)
                                        .size(rems(0.75)),
                                )
                                .dropdown_menu(move |menu, _, _| {
                                    let editor = editor.clone();
                                    menu.item(PopupMenuItem::new("全选 (Ctrl+A)").on_click(
                                        move |_, window, cx| {
                                            editor.update(cx, |editor, cx| {
                                                editor.select_all_action(window, cx);
                                                window.focus(&editor.focus_handle(cx), cx);
                                            });
                                        },
                                    ))
                                }),
                        ),
                    ),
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
            .xsmall()
            .icon(IconName::ListChevronsUpDown)
            .accessibility_label("行距")
            .tooltip("行距")
            .dropdown_menu(move |menu, _, _| {
                let menu = CHOICES.iter().fold(menu, |menu, (label, multiple)| {
                    let editor = editor.clone();
                    let spacing = LineSpacing::Multiple(*multiple);
                    menu.item(
                        PopupMenuItem::new(*label)
                            .checked(current == spacing)
                            .on_click(move |_, window, cx| {
                                editor.update(cx, |editor, cx| {
                                    editor.set_line_spacing(spacing, window, cx);
                                    window.focus(&editor.focus_handle(cx), cx);
                                });
                            }),
                    )
                });
                let workspace = workspace.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("行距选项…").on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.edit_paragraph(&super::super::EditParagraph, window, cx)
                            });
                        }),
                    )
            })
    }

    /// The text color or highlight button and its palette.
    fn palette(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, icon, label, clear, colors) = match palette {
            Palette::TextColor => (
                "text-color",
                IconName::Baseline,
                "字体颜色",
                "自动",
                TEXT_COLORS,
            ),
            Palette::Highlight => (
                "highlight",
                IconName::Highlighter,
                "文本突出显示颜色",
                "无颜色",
                HIGHLIGHT_COLORS,
            ),
        };
        let open = self.format.open_palette == Some(palette);
        let theme = cx.theme();
        let swatches = colors.iter().enumerate().map(|(ix, (name, color))| {
            let color = *color;
            Button::new(ElementId::NamedInteger(id.into(), ix as u64))
                .ghost()
                .xsmall()
                .tooltip(*name)
                .accessibility_label(*name)
                .child(
                    div()
                        .size_4()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.border)
                        .bg(to_hsla(color)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_color(palette, Some(color), window, cx)
                }))
        });
        Popover::new(id)
            .open(open)
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.format.open_palette = open.then_some(palette);
                cx.notify();
            }))
            .trigger(
                Button::new(SharedString::from(format!("{id}-button")))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .accessibility_label(label)
                    .tooltip(format!("{label}…"))
                    .selected(open),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("{id}-clear")))
                            .ghost()
                            .small()
                            .w_full()
                            .label(clear)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_color(palette, None, window, cx)
                            })),
                    )
                    .child(h_flex().flex_wrap().w(rems(9.5)).children(swatches)),
            )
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
