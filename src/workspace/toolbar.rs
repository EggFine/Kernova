//! The toolbar: the File menu, undo, the paragraph style, the font, size and
//! colors of the text, character formatting, lists, indents, alignment, line
//! spacing, tables, links and pictures, in neo-ui's controls. Search is in the
//! title bar, as in Word.

use super::{NewDocument, OpenDocument, SaveDocument, SaveDocumentAs, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button as KitButton, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use kernova_document::{
    Color, Document, LineSpacing, ListKind, Origin, RunProps, Style, StyleId, StyleKind,
};
use kernova_editor::actions as editor_actions;
use kernova_editor::fonts::{self, FontBook};
use kernova_editor::layout::to_hsla;
use kernova_editor::{Editor, Formatting, TableCommand};
use neo_ui::Button;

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

/// The rows and columns the insert-table grid offers, as Word's does.
const TABLE_GRID: (usize, usize) = (8, 10);

/// Built-in paragraph styles, in the order the style list shows them.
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

#[derive(Clone)]
pub(super) struct StyleChoice {
    title: SharedString,
    id: StyleId,
}

impl SelectItem for StyleChoice {
    type Value = StyleId;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &StyleId {
        &self.id
    }
}

#[derive(Clone)]
pub(super) struct FontChoice {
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
pub(super) struct SizeChoice {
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
pub(super) enum Palette {
    TextColor,
    Highlight,
}

/// The toolbar's dropdowns, kept in step with the formatting at the cursor.
pub(super) struct FormatControls {
    style: Entity<SelectState<Vec<StyleChoice>>>,
    font: Entity<SelectState<SearchableVec<FontChoice>>>,
    size: Entity<SelectState<Vec<SizeChoice>>>,
    fonts: FontBook,
    open_palette: Option<Palette>,
    /// Whether the insert-table grid is open, and the rows and columns of
    /// the table it would insert.
    table_picker_open: bool,
    table_size: (usize, usize),
    /// The styles the style list holds, to rebuild it when they change.
    style_ids: Vec<StyleId>,
    /// The font family and size shown when they are not in their lists.
    family_shown: SharedString,
    size_shown: f32,
    _subscriptions: Vec<Subscription>,
}

impl FormatControls {
    pub(super) fn new(doc: &Document, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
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
        let style = cx.new(|cx| SelectState::new(style_choices(doc), None, window, cx));
        let font = cx.new(|cx| {
            SelectState::new(SearchableVec::new(font_choices), None, window, cx).searchable(true)
        });
        let size = cx.new(|cx| SelectState::new(size_choices, None, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&style, window, Workspace::on_style_chosen),
            cx.subscribe_in(&font, window, Workspace::on_font_chosen),
            cx.subscribe_in(&size, window, Workspace::on_size_chosen),
        ];
        FormatControls {
            style,
            font,
            size,
            fonts,
            open_palette: None,
            table_picker_open: false,
            table_size: (0, 0),
            style_ids: style_ids(doc),
            family_shown: SharedString::default(),
            size_shown: 0.0,
            _subscriptions: subscriptions,
        }
    }
}

fn style_ids(doc: &Document) -> Vec<StyleId> {
    doc.styles()
        .iter()
        .filter(|style| style.kind == StyleKind::Paragraph)
        .map(|style| style.id.clone())
        .collect()
}

/// The paragraph styles a person can choose: the built-in ones in their
/// usual order, then the document's own by name.
fn style_choices(doc: &Document) -> Vec<StyleChoice> {
    let styles = doc.styles();
    let choice = |style: &Style| StyleChoice {
        title: style_title(style),
        id: style.id.clone(),
    };
    let mut choices: Vec<StyleChoice> = STYLE_ORDER
        .iter()
        .filter_map(|id| styles.get(&StyleId::new(*id)))
        .filter(|style| style.kind == StyleKind::Paragraph)
        .map(choice)
        .collect();
    let mut others: Vec<StyleChoice> = styles
        .iter()
        .filter(|style| {
            style.kind == StyleKind::Paragraph
                && style.id != StyleId::HORIZONTAL_RULE
                && !STYLE_ORDER.contains(&style.id.as_str())
        })
        .map(choice)
        .collect();
    others.sort_by(|a, b| a.title.cmp(&b.title));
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
    /// Shows the formatting at the cursor in the dropdowns.
    pub(super) fn sync_format_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let formatting = editor.formatting();
        let doc = editor.document();
        let ids = style_ids(doc);
        let new_styles = (ids != self.format.style_ids).then(|| style_choices(doc));
        let format = &mut self.format;
        if let Some(choices) = new_styles {
            format.style_ids = ids;
            format
                .style
                .update(cx, |state, cx| state.set_items(choices, window, cx));
        }
        let style = formatting.style.clone();
        format.style.update(cx, |state, cx| {
            if state.selected_value() != Some(&style) {
                state.set_selected_value(&style, window, cx);
            }
        });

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

    fn on_style_chosen(
        &mut self,
        _: &Entity<SelectState<Vec<StyleChoice>>>,
        event: &SelectEvent<Vec<StyleChoice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(style)) = event else {
            return;
        };
        let style = style.clone();
        self.editor
            .update(cx, |editor, cx| editor.apply_style(style, window, cx));
        self.focus_editor(window, cx);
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

    // ----- Rendering -------------------------------------------------------

    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let formatting = editor.formatting();
        let can_undo = editor.can_undo();
        let can_redo = editor.can_redo();
        let undo_tooltip = if editor.undo_origin() == Some(Origin::Mcp) {
            "撤销 MCP 所做的修改 (Ctrl+Z)"
        } else {
            "撤销 (Ctrl+Z)"
        };

        h_flex()
            .flex_wrap()
            .px_2()
            .py_1()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(self.file_menu(cx))
            .child(separator(cx))
            .child(
                self.editor_button(
                    IconName::Undo2,
                    "undo",
                    "撤销",
                    undo_tooltip,
                    false,
                    cx,
                    |e, w, cx| e.undo_action(w, cx),
                )
                .disabled(!can_undo),
            )
            .child(
                self.editor_button(
                    IconName::Redo2,
                    "redo",
                    "重做",
                    "重做 (Ctrl+Y)",
                    false,
                    cx,
                    |e, w, cx| e.redo_action(w, cx),
                )
                .disabled(!can_redo),
            )
            .child(separator(cx))
            // A Select fills its parent, so each sits in a box of its width.
            .child(
                div().flex_none().w(px(92.)).child(
                    neo_ui::select_small(&self.format.style, cx)
                        .id("paragraph-style")
                        .menu_width(px(160.))
                        .accessibility_label("段落样式"),
                ),
            )
            .child(
                div().flex_none().w(px(112.)).child(
                    neo_ui::select_small(&self.format.font, cx)
                        .id("font-family")
                        .menu_width(px(240.))
                        .placeholder(fonts::display_name(&self.format.family_shown).to_owned())
                        .search_placeholder("搜索字体")
                        .accessibility_label("字体"),
                ),
            )
            .child(
                div().flex_none().w(px(80.)).child(
                    neo_ui::select_small(&self.format.size, cx)
                        .id("font-size")
                        .placeholder(size_label(self.format.size_shown))
                        .accessibility_label("字号"),
                ),
            )
            .child(separator(cx))
            .child(self.editor_button(
                IconName::Bold,
                "bold",
                "加粗",
                "加粗 (Ctrl+B)",
                formatting.bold,
                cx,
                |e, w, cx| e.toggle_bold(&editor_actions::ToggleBold, w, cx),
            ))
            .child(self.editor_button(
                IconName::Italic,
                "italic",
                "倾斜",
                "倾斜 (Ctrl+I)",
                formatting.italic,
                cx,
                |e, w, cx| e.toggle_italic(&editor_actions::ToggleItalic, w, cx),
            ))
            .child(self.editor_button(
                IconName::Underline,
                "underline",
                "下划线",
                "下划线 (Ctrl+U)",
                formatting.underline,
                cx,
                |e, w, cx| e.toggle_underline(&editor_actions::ToggleUnderline, w, cx),
            ))
            .child(self.editor_button(
                IconName::Strikethrough,
                "strike",
                "删除线",
                "删除线 (Ctrl+Shift+X)",
                formatting.strikethrough,
                cx,
                |e, w, cx| e.toggle_strikethrough(&editor_actions::ToggleStrikethrough, w, cx),
            ))
            .child(self.palette(Palette::TextColor, cx))
            .child(self.palette(Palette::Highlight, cx))
            .child(separator(cx))
            .child(self.editor_button(
                IconName::List,
                "bullets",
                "项目符号",
                "项目符号 (Ctrl+Shift+L)",
                formatting.list == Some(ListKind::Bullet),
                cx,
                |e, w, cx| e.toggle_bullet_list(&editor_actions::ToggleBulletList, w, cx),
            ))
            .child(self.editor_button(
                IconName::ListOrdered,
                "numbers",
                "编号",
                "编号",
                formatting.list == Some(ListKind::Ordered),
                cx,
                |e, w, cx| e.toggle_numbered_list(&editor_actions::ToggleNumberedList, w, cx),
            ))
            .child(self.editor_button(
                IconName::ListIndentDecrease,
                "decrease-indent",
                "减少缩进",
                "减少缩进 (Ctrl+Shift+M)",
                false,
                cx,
                |e, w, cx| e.decrease_indent(&editor_actions::DecreaseIndent, w, cx),
            ))
            .child(self.editor_button(
                IconName::ListIndentIncrease,
                "increase-indent",
                "增加缩进",
                "增加缩进 (Ctrl+M)",
                false,
                cx,
                |e, w, cx| e.increase_indent(&editor_actions::IncreaseIndent, w, cx),
            ))
            .child(separator(cx))
            .child(self.editor_button(
                IconName::TextAlignStart,
                "align-left",
                "左对齐",
                "左对齐 (Ctrl+L)",
                formatting.alignment == kernova_document::Alignment::Left,
                cx,
                |e, w, cx| e.align_left(&editor_actions::AlignLeft, w, cx),
            ))
            .child(self.editor_button(
                IconName::TextAlignCenter,
                "align-center",
                "居中",
                "居中 (Ctrl+E)",
                formatting.alignment == kernova_document::Alignment::Center,
                cx,
                |e, w, cx| e.align_center(&editor_actions::AlignCenter, w, cx),
            ))
            .child(self.editor_button(
                IconName::TextAlignEnd,
                "align-right",
                "右对齐",
                "右对齐 (Ctrl+R)",
                formatting.alignment == kernova_document::Alignment::Right,
                cx,
                |e, w, cx| e.align_right(&editor_actions::AlignRight, w, cx),
            ))
            .child(self.editor_button(
                IconName::TextAlignJustify,
                "align-justify",
                "两端对齐",
                "两端对齐 (Ctrl+J)",
                formatting.alignment == kernova_document::Alignment::Justify,
                cx,
                |e, w, cx| e.align_justify(&editor_actions::AlignJustify, w, cx),
            ))
            .child(self.line_spacing_menu(&formatting, cx))
            .child(separator(cx))
            .child(self.table_picker(&formatting, cx))
            .child(self.table_menu(&formatting))
            .child(
                Button::new("insert-link")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Link)
                    .accessibility_label("插入链接")
                    .tooltip("插入链接 (Ctrl+K)")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.insert_link(&super::InsertLink, window, cx)
                    })),
            )
            .child(
                Button::new("insert-picture")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ImagePlus)
                    .accessibility_label("插入图片")
                    .tooltip("插入图片…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_picture(&super::InsertPicture, window, cx)
                    })),
            )
    }

    /// The insert-table button and its grid: pointing at a square picks a
    /// table that size, clicking inserts it.
    fn table_picker(&self, formatting: &Formatting, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.format.table_picker_open;
        let (rows, columns) = self.format.table_size;
        let theme = cx.theme();
        let squares = (0..TABLE_GRID.0).map(|row| {
            h_flex()
                .gap(px(2.))
                .children((0..TABLE_GRID.1).map(|column| {
                    let size = (row + 1, column + 1);
                    let picked = row < rows && column < columns;
                    KitButton::new(ElementId::NamedInteger(
                        "table-size".into(),
                        (row * TABLE_GRID.1 + column) as u64,
                    ))
                    .ghost()
                    .p_0()
                    .size(px(16.))
                    .child(
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(if picked { theme.primary } else { theme.border })
                            .bg(if picked {
                                theme.primary.opacity(0.25)
                            } else {
                                theme.background
                            }),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered && this.format.table_size != size {
                            this.format.table_size = size;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.format.table_picker_open = false;
                        this.format.table_size = (0, 0);
                        this.editor.update(cx, |editor, cx| {
                            editor.insert_table(size.0, size.1, window, cx)
                        });
                        this.focus_editor(window, cx);
                    }))
                }))
        });
        let title = if rows == 0 {
            "插入表格".to_owned()
        } else {
            format!("{rows} 行 × {columns} 列")
        };
        Popover::new("insert-table")
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.format.table_picker_open = *open;
                this.format.table_size = (0, 0);
                cx.notify();
            }))
            .trigger(
                Button::new("insert-table-button")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Table)
                    .accessibility_label("插入表格")
                    .tooltip(if formatting.table.is_some() {
                        "表格里不能再插入表格"
                    } else {
                        "插入表格…"
                    })
                    .disabled(formatting.table.is_some())
                    .selected(open),
            )
            .child(
                v_flex()
                    .gap(px(2.))
                    .child(div().pb_1().text_sm().child(title))
                    .children(squares),
            )
    }

    /// The File menu: new, open, save and save as, then print and export
    /// as PDF.
    fn file_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = cx.entity().downgrade();
        let busy = self.busy;
        Button::new("file-menu")
            .ghost()
            .xsmall()
            .label("文件")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str,
                            command: fn(&mut Workspace, &mut Window, &mut Context<Workspace>)| {
                    let workspace = workspace.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |this, cx| command(this, window, cx));
                    })
                };
                menu.item(item("新建 (Ctrl+N)", |this, window, cx| {
                    this.new_document(&NewDocument, window, cx)
                }))
                .item(item("打开… (Ctrl+O)", |this, window, cx| {
                    this.open_document(&OpenDocument, window, cx)
                }))
                .item(
                    item("保存 (Ctrl+S)", |this, window, cx| {
                        this.save_document(&SaveDocument, window, cx)
                    })
                    .disabled(busy),
                )
                .item(
                    item("另存为… (Ctrl+Shift+S)", |this, window, cx| {
                        this.save_document_as(&SaveDocumentAs, window, cx)
                    })
                    .disabled(busy),
                )
                .separator()
                .item(item("打印… (Ctrl+P)", |this, window, cx| {
                    this.print(&super::Print, window, cx)
                }))
                .item(item("导出为 PDF…", |this, window, cx| {
                    this.export_pdf(&super::ExportPdf, window, cx)
                }))
            })
    }

    /// The menu of changes to the table the cursor is in, usable only there.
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
            .tooltip("行和段落间距")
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
                        PopupMenuItem::new("段落设置…").on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |this, cx| {
                                this.edit_paragraph(&super::EditParagraph, window, cx)
                            });
                        }),
                    )
            })
    }

    fn table_menu(&self, formatting: &Formatting) -> impl IntoElement {
        let editor = self.editor.clone();
        let place = formatting.table;
        Button::new("table-menu")
            .ghost()
            .xsmall()
            .icon(IconName::TableProperties)
            .accessibility_label("表格")
            .tooltip(if place.is_some() {
                "插入、删除行和列，合并单元格…"
            } else {
                "把光标放在表格里，再插入或删除行和列"
            })
            .disabled(place.is_none())
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, command: TableCommand| {
                    let editor = editor.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        editor.update(cx, |editor, cx| {
                            editor.table_command(command, window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        });
                    })
                };
                let header = place.is_some_and(|place| place.header);
                let borders = place.is_none_or(|place| place.borders);
                let spans = place.is_some_and(|place| place.spans_cells);
                let merged = place.is_some_and(|place| place.merged);
                menu.item(item("在上方插入行", TableCommand::InsertRowAbove))
                    .item(item("在下方插入行", TableCommand::InsertRowBelow))
                    .item(item("在左侧插入列", TableCommand::InsertColumnLeft))
                    .item(item("在右侧插入列", TableCommand::InsertColumnRight))
                    .separator()
                    .item(item("合并单元格", TableCommand::MergeCells).disabled(!spans))
                    .item(item("拆分单元格", TableCommand::SplitCell).disabled(!merged))
                    .separator()
                    .item(item("删除行", TableCommand::DeleteRows))
                    .item(item("删除列", TableCommand::DeleteColumns))
                    .item(item("删除表格", TableCommand::DeleteTable).danger())
                    .separator()
                    .item(item("标题行", TableCommand::ToggleHeaderRows).checked(header))
                    .item(item("边框", TableCommand::ToggleBorders).checked(borders))
            })
    }

    /// An icon button for an editor command. `label` names it for assistive
    /// technology; the tooltip adds its shortcut.
    #[allow(clippy::too_many_arguments)]
    fn editor_button(
        &self,
        icon: IconName,
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        selected: bool,
        cx: &mut Context<Self>,
        command: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + 'static,
    ) -> Button {
        Button::new(id)
            .ghost()
            .xsmall()
            .icon(icon)
            .accessibility_label(label)
            .tooltip(tooltip)
            .selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.editor
                    .update(cx, |editor, cx| command(editor, window, cx));
                this.focus_editor(window, cx);
            }))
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
                "突出显示",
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
                    .child(h_flex().flex_wrap().w(px(150.)).children(swatches)),
            )
    }
}

fn separator(cx: &App) -> impl IntoElement {
    div().w(px(1.)).h(px(18.)).mx_1().bg(cx.theme().border)
}
