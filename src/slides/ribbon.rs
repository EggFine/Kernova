//! The presentation window's ribbon, as PowerPoint's 开始 tab has it so far:
//! 剪贴板 (粘贴, 剪切, 复制, for the selected shapes or else the chosen
//! slides), 幻灯片 (新建幻灯片 with its layouts, 版式, 重设, 复制幻灯片 and
//! 删除), 字体 and 段落 (for the text being edited, or all the text of the
//! selected shapes) and 绘图's 排列 (the order, alignment and turning of the
//! selected shapes). 插入 is in `insert`, 设计 in `design`, 幻灯片放映 in
//! `show`, 形状格式 in `shape_format`, 图片格式 in `picture_format`.

use super::insert::{
    HeaderFooter, InsertLink, InsertPicture, InsertTableDialog, InsertTextBox, Placing, SHAPES,
};
use super::objects::{Align, PasteObjects, Turn};
use super::operations::layout_name;
use super::text_edit::{
    AlignCentre, AlignLeft, AlignRight, ClearFormatting, GrowFont, Justify, SIZES, ShrinkFont,
    ToggleBold, ToggleItalic, ToggleStrike, ToggleUnderline,
};
use super::{DuplicateSlides, NewSlide, PresentationWindow};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_editor::fonts::{self, FontBook};
use kernova_editor::text_box::BoxStyle;
use kernova_slides::{
    Alignment, Bullet, Color, Layout, SlideSize, Spacing, VerticalAnchor, ZOrder,
};
use neo_look::Hex;
use neo_ui::ribbon::{
    Ribbon, RibbonButton, RibbonGroup, RibbonSplitButton, RibbonTab, ribbon_row, ribbon_rows,
};
use neo_ui::{
    Button, ColourMenu, DropdownMenu as _, MenuItem, Popover, Select, SelectOption, SelectSize,
};
use std::rc::Rc;

const HOME: &str = "home";
const INSERT: &str = "insert";
const DESIGN: &str = "design";
const SHOW: &str = "slide-show";

/// A small picture of a layout: its placeholders as boxes on a slide, as
/// PowerPoint's menu of layouts shows them.
fn layout_picture(layout: Layout, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (border, muted, paper) = (theme.border, theme.muted_foreground, gpui_kit::white());
    let size = SlideSize::default();
    let (w, h) = (64.0f32, 36.0f32);
    let boxes = layout.placeholders(size).into_iter().map(move |template| {
        let frame = template.frame;
        let x = frame.x as f32 / size.width as f32 * w;
        let y = frame.y as f32 / size.height as f32 * h;
        let bw = frame.width as f32 / size.width as f32 * w;
        let bh = frame.height as f32 / size.height as f32 * h;
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(bw))
            .h(px(bh))
            .border_1()
            .border_dashed()
            .border_color(muted)
    });
    div()
        .relative()
        .flex_shrink_0()
        .w(px(w))
        .h(px(h))
        .bg(paper)
        .border_1()
        .border_color(border)
        .children(boxes)
        .into_any_element()
}

/// The menu of layouts: each with its picture and name; choosing one runs
/// `run` with it. `marked` is checked.
pub(super) fn layout_menu(
    menu: neo_ui::Menu,
    marked: Option<Layout>,
    shown: WeakEntity<PresentationWindow>,
    run: fn(&mut PresentationWindow, Layout, &mut Window, &mut Context<PresentationWindow>),
) -> neo_ui::Menu {
    Layout::ALL.into_iter().fold(menu, |menu, layout| {
        let shown = shown.clone();
        menu.item(
            MenuItem::element(move |_, cx| {
                h_flex_row()
                    .child(layout_picture(layout, cx))
                    .child(div().child(layout_name(layout)))
            })
            .accessibility_label(layout_name(layout))
            .checked(marked == Some(layout))
            .on_click(move |_, window, cx| {
                let _ = shown.update(cx, |this, cx| run(this, layout, window, cx));
            }),
        )
    })
}

fn h_flex_row() -> Div {
    div().flex().flex_row().items_center().gap_2().py_0p5()
}

/// What 字体's lists offer, and its colour button's state.
pub(super) struct TextTools {
    font_options: Rc<[SelectOption<SharedString>]>,
    size_options: Rc<[SelectOption<usize>]>,
    color_open: bool,
    color_recent: Vec<Hex>,
    /// What the font colour button applies: the colour used last,
    /// PowerPoint's red to begin with; `None` is 自动.
    last_color: Option<Color>,
    /// The tab shown: 开始, 插入, 设计 or 幻灯片放映.
    pub(super) tab: &'static str,
    /// Whether 形状's gallery and 表格's grid are open, and how many rows
    /// and columns the pointer is over in the grid.
    pub(super) shapes_open: bool,
    pub(super) table_open: bool,
    pub(super) table_hover: Option<(usize, usize)>,
    /// Whether 设置背景格式 is open.
    pub(super) background_open: bool,
    /// 形状格式's menus.
    pub(super) shape: super::shape_format::ShapeTools,
    /// 设置形状格式 down the right side.
    pub(super) pane: super::format_pane::PaneState,
    /// The menu of 图片格式 that is open, if one is.
    pub(super) picture: Option<super::picture_format::PictureTool>,
}

impl TextTools {
    pub(super) fn new(fonts: &FontBook) -> Self {
        TextTools {
            font_options: crate::workspace::font_options(fonts, false),
            size_options: SIZES
                .iter()
                .enumerate()
                .map(|(at, points)| SelectOption::new(at, size_text(*points)))
                .collect(),
            color_open: false,
            color_recent: Vec::new(),
            last_color: Some(Color::rgb(0xFF, 0x00, 0x00)),
            tab: HOME,
            shapes_open: false,
            table_open: false,
            table_hover: None,
            background_open: false,
            shape: Default::default(),
            pane: Default::default(),
            picture: None,
        }
    }
}

/// A size as the list writes it: 10.5, or 18 without a point.
fn size_text(points: f32) -> String {
    if points.fract() == 0. {
        format!("{points:.0}")
    } else {
        format!("{}", (points * 10.).round() / 10.)
    }
}

/// A colour menu for the presentation, as the documents' are: the theme's
/// colours named as Office names them, with the colour there is, as the
/// theme shows it, ringed.
pub(super) fn colour_menu(
    id: &'static str,
    label: &'static str,
    theme: &kernova_slides::Theme,
    now: Option<Color>,
    recent: &[Hex],
) -> ColourMenu {
    let palette = theme.palette();
    crate::colours::menu(
        id,
        label,
        palette,
        now.map(|color| color.resolved(&palette)),
        recent,
    )
}

/// The line spacings 行距 offers, in lines.
const LINE_SPACINGS: [f32; 6] = [1.0, 1.5, 2.0, 2.5, 3.0, 0.9];

impl PresentationWindow {
    pub(super) fn ribbon(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        use super::picture_format::PICTURE_FORMAT;
        use super::shape_format::SHAPE_FORMAT;
        // 形状格式 goes with the shapes it is for, and 图片格式 with the
        // pictures.
        let shapes = self.shape_format_shown();
        let pictures = self.picture_format_shown();
        if (self.home.tab == SHAPE_FORMAT && !shapes)
            || (self.home.tab == PICTURE_FORMAT && !pictures)
        {
            self.home.tab = HOME;
        }
        let groups = if self.home.tab == SHAPE_FORMAT {
            self.shape_format_groups(cx)
        } else if self.home.tab == PICTURE_FORMAT {
            self.picture_format_groups(cx)
        } else if self.home.tab == INSERT {
            self.insert_groups(cx)
        } else if self.home.tab == DESIGN {
            self.design_groups(cx)
        } else if self.home.tab == super::transitions::TRANSITIONS {
            self.transition_groups(cx)
        } else if self.home.tab == SHOW {
            self.show_groups(cx)
        } else if self.home.tab == super::view::VIEW {
            self.view_groups(cx)
        } else {
            vec![
                self.clipboard_group(cx),
                self.slides_group(cx),
                self.font_group(cx),
                self.paragraph_group(cx),
                self.drawing_group(cx),
            ]
        };
        let shown = cx.entity().downgrade();
        Ribbon::new("presentation-ribbon")
            .tab(RibbonTab::app("file", "文件"))
            .tab(RibbonTab::new(HOME, "开始"))
            .tab(RibbonTab::new(INSERT, "插入"))
            .tab(RibbonTab::new(DESIGN, "设计"))
            .tab(RibbonTab::new(super::transitions::TRANSITIONS, "切换"))
            .tab(RibbonTab::new(SHOW, "幻灯片放映"))
            .tab(RibbonTab::new(super::view::VIEW, "视图"))
            .tab(
                RibbonTab::new(SHAPE_FORMAT, "形状格式")
                    .contextual()
                    .hidden(!shapes),
            )
            .tab(
                RibbonTab::new(PICTURE_FORMAT, "图片格式")
                    .contextual()
                    .hidden(!pictures),
            )
            .selected(self.home.tab)
            // 文件 opens the backstage, at 打开.
            .on_app(move |_, window, cx| {
                let _ = shown.update(cx, |this, cx| {
                    this.open_backstage(super::backstage::BackstagePage::Open, window, cx)
                });
            })
            .on_select(cx.listener(|this, id: &SharedString, window, cx| {
                this.home.tab = match id.as_ref() {
                    INSERT => INSERT,
                    DESIGN => DESIGN,
                    super::transitions::TRANSITIONS => super::transitions::TRANSITIONS,
                    SHOW => SHOW,
                    super::view::VIEW => super::view::VIEW,
                    SHAPE_FORMAT => SHAPE_FORMAT,
                    PICTURE_FORMAT => PICTURE_FORMAT,
                    _ => HOME,
                };
                if !this.ribbon_collapsed.folded(window) {
                    window.focus(&this.focus, cx);
                }
                cx.notify();
            }))
            .collapsed(self.ribbon_collapsed.folded(window))
            .collapse_shortcut("Ctrl+F1")
            .content_focus(&self.focus)
            .on_collapse(cx.listener(|this, collapsed: &bool, window, cx| {
                this.ribbon_collapsed.set(*collapsed, window);
                window.focus(&this.focus, cx);
                cx.notify();
            }))
            .groups(groups)
            .into_any_element()
    }

    fn clipboard_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let labelled =
            |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
                Button::new(id)
                    .ghost()
                    .compact()
                    .icon(icon)
                    .label(label)
                    .tooltip(tip)
            };
        let any = self.slide_count() > 0;
        let objects = self.can_paste_objects(cx);
        let paste = RibbonSplitButton::new("paste", IconName::ClipboardPaste, "粘贴")
            .large()
            .tooltip("粘贴 (Ctrl+V)")
            .arrow_label("粘贴选项")
            .disabled(!objects && !self.can_paste_slides(cx))
            .on_click(
                cx.listener(|this, _, window, cx| this.paste_objects(&PasteObjects, window, cx)),
            )
            .menu({
                let shown = cx.entity().downgrade();
                move |menu, _, _| {
                    let shown = shown.clone();
                    let label = if objects {
                        "粘贴对象"
                    } else {
                        "粘贴幻灯片"
                    };
                    menu.item(MenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = shown
                            .update(cx, |this, cx| this.paste_objects(&PasteObjects, window, cx));
                    }))
                }
            });
        RibbonGroup::new("clipboard", "剪贴板")
            .icon(IconName::Clipboard)
            .fold_order(2)
            .child(paste)
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            labelled("cut", IconName::Scissors, "剪切", "剪切 (Ctrl+X)")
                                .disabled(!any)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.cut_anything(window, cx)
                                    }),
                                ),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            labelled("copy", IconName::Copy, "复制", "复制 (Ctrl+C)")
                                .disabled(!any)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.copy_anything(window, cx)
                                })),
                        ),
                    ),
            )
    }

    fn slides_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let any = self.slide_count() > 0;
        let shown = cx.entity().downgrade();
        let new_slide = RibbonSplitButton::new("new-slide", IconName::SquarePlus, "新建幻灯片")
            .large()
            .tooltip("新建幻灯片 (Ctrl+M)")
            .arrow_label("新建幻灯片的版式")
            .on_click(cx.listener(|this, _, window, cx| this.new_slide(&NewSlide, window, cx)))
            .menu({
                let shown = shown.clone();
                move |menu, _, _| {
                    layout_menu(menu, None, shown.clone(), |this, layout, window, cx| {
                        let after = (this.slide_count() > 0).then_some(this.current);
                        this.new_slide_after(after, Some(layout), window, cx)
                    })
                }
            });
        let marked = self.shown_layout();
        let layout = Button::new("slide-layout")
            .ghost()
            .compact()
            .icon(IconName::LayoutTemplate)
            .label("版式")
            .tooltip("版式：给所选幻灯片换一种版式")
            .disabled(!any)
            .dropdown_menu({
                let shown = shown.clone();
                move |menu, _, _| {
                    layout_menu(menu, marked, shown.clone(), |this, layout, window, cx| {
                        this.apply_layout(layout, window, cx)
                    })
                }
            });
        let reset = Button::new("reset-slide")
            .ghost()
            .compact()
            .icon(IconName::RotateCcw)
            .label("重设")
            .tooltip("重设：把占位符放回版式里的位置")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| this.reset_slides(window, cx)));
        let duplicate = Button::new("duplicate-slide")
            .ghost()
            .compact()
            .icon(IconName::CopyPlus)
            .label("复制幻灯片")
            .tooltip("复制幻灯片 (Ctrl+D)")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                this.duplicate_slides(&DuplicateSlides, window, cx)
            }));
        let delete = Button::new("delete-slide")
            .ghost()
            .compact()
            .icon(IconName::Trash)
            .label("删除")
            .tooltip("删除所选幻灯片 (在幻灯片窗格里按 Delete)")
            .disabled(!any)
            .on_click(cx.listener(|this, _, window, cx| {
                let keys: Vec<u64> = this.chosen_slides(cx).iter().map(|id| id.0).collect();
                this.delete_slides(&keys, window, cx)
            }));
        let hide = Button::new("hide-slide")
            .ghost()
            .compact()
            .icon(IconName::EyeOff)
            .label("隐藏幻灯片")
            .tooltip("隐藏幻灯片：放映时跳过所选幻灯片")
            .disabled(!any)
            .selected(self.chosen_hidden(cx))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_hidden(window, cx)));
        RibbonGroup::new("slides", "幻灯片")
            .icon(IconName::Presentation)
            .fold_order(1)
            .child(new_slide)
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(layout))
                    .child(ribbon_row().child(reset))
                    .child(ribbon_row().child(duplicate)),
            )
            .child(
                ribbon_rows()
                    .child(ribbon_row().child(delete))
                    .child(ribbon_row().child(hide)),
            )
    }

    /// A small button of 字体 or 段落: its id, icon, name and tooltip.
    fn tool(
        &self,
        (id, icon, label, tooltip): (&'static str, IconName, &'static str, &'static str),
        selected: bool,
        cx: &mut Context<Self>,
        command: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        Button::new(id)
            .ghost()
            .compact()
            .icon(icon)
            .accessibility_label(label)
            .tooltip(tooltip)
            .selected(selected)
            .disabled(!self.can_format())
            .on_click(cx.listener(move |this, _, window, cx| command(this, window, cx)))
    }

    /// How the text formatted looks: its run formatting over what the
    /// slide's master gives it.
    fn shown_style(
        &self,
    ) -> (
        BoxStyle,
        Alignment,
        VerticalAnchor,
        kernova_slides::TextParagraph,
    ) {
        let (format, _, paragraph) = self.current_format();
        let shape = self.formatted_shape();
        let defaults = self.formatted_defaults(paragraph.level, &format);
        let (style, alignment, anchor) =
            defaults.unwrap_or((BoxStyle::default(), Alignment::Left, VerticalAnchor::Top));
        let anchor = shape
            .and_then(|id| self.shape_on_slide(id))
            .and_then(|shape| shape.text())
            .and_then(|text| text.anchor)
            .unwrap_or(anchor);
        let alignment = paragraph.alignment.unwrap_or(alignment);
        (style, alignment, anchor, paragraph)
    }

    /// 字体: the font and its size, growing and shrinking it, clearing the
    /// formatting, bold, italic, underline, strikethrough and the colour.
    fn font_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let (style, _, _, _) = self.shown_style();
        let (_, formats, _) = self.current_format();
        let all = |get: fn(&kernova_slides::RunFormat) -> Option<bool>, inherited: bool| {
            formats
                .iter()
                .all(|format| get(format).unwrap_or(inherited))
        };
        let family = self.fonts.latin(style.font.as_deref());
        let points = style.size;
        let size_at = SIZES.iter().position(|size| (size - points).abs() < 0.01);
        let enabled = self.can_format();
        let first_row = ribbon_row()
            .child(
                div().flex_none().w(rems(7.5)).child(
                    Select::new("text-font", self.home.font_options.clone())
                        .size(SelectSize::Compact)
                        .searchable(true)
                        .menu_width(rems(15.))
                        .disabled(!enabled)
                        .selected(Some(family.clone()))
                        .shown_text(fonts::display_name(&family).to_owned())
                        .accessibility_label("字体")
                        .on_change(cx.listener(|this, family: &SharedString, window, cx| {
                            let family = family.to_string();
                            let chinese = fonts::is_chinese_family(&family);
                            this.format_runs(window, cx, move |format| {
                                format.font = Some(family.clone());
                                if chinese {
                                    format.font_east_asian = Some(family.clone());
                                }
                            });
                        })),
                ),
            )
            .child(
                div().flex_none().w(rems(4.)).child(
                    Select::new("text-font-size", self.home.size_options.clone())
                        .size(SelectSize::Compact)
                        .disabled(!enabled)
                        .selected(size_at)
                        .shown_text(size_text(points))
                        .accessibility_label("字号")
                        .on_change(cx.listener(|this, at: &usize, window, cx| {
                            let points = SIZES[*at];
                            this.format_runs(window, cx, move |format| format.size = Some(points));
                        })),
                ),
            )
            .child(self.tool(
                (
                    "grow-font",
                    IconName::AArrowUp,
                    "增大字号",
                    "增大字号 (Ctrl+Shift+>)",
                ),
                false,
                cx,
                |this, window, cx| this.grow_font(&GrowFont, window, cx),
            ))
            .child(self.tool(
                (
                    "shrink-font",
                    IconName::AArrowDown,
                    "减小字号",
                    "减小字号 (Ctrl+Shift+<)",
                ),
                false,
                cx,
                |this, window, cx| this.shrink_font(&ShrinkFont, window, cx),
            ))
            .child(self.tool(
                (
                    "clear-formatting",
                    IconName::RemoveFormatting,
                    "清除所有格式",
                    "清除所有格式 (Ctrl+空格)",
                ),
                false,
                cx,
                |this, window, cx| this.clear_formatting(&ClearFormatting, window, cx),
            ));
        let second_row = ribbon_row()
            .child(self.tool(
                ("bold", IconName::Bold, "加粗", "加粗 (Ctrl+B)"),
                enabled && all(|f| f.bold, style.bold),
                cx,
                |this, window, cx| this.toggle_bold(&ToggleBold, window, cx),
            ))
            .child(self.tool(
                ("italic", IconName::Italic, "倾斜", "倾斜 (Ctrl+I)"),
                enabled && all(|f| f.italic, style.italic),
                cx,
                |this, window, cx| this.toggle_italic(&ToggleItalic, window, cx),
            ))
            .child(self.tool(
                (
                    "underline",
                    IconName::Underline,
                    "下划线",
                    "下划线 (Ctrl+U)",
                ),
                enabled && all(|f| f.underline, style.underline),
                cx,
                |this, window, cx| this.toggle_underline(&ToggleUnderline, window, cx),
            ))
            .child(self.tool(
                ("strike", IconName::Strikethrough, "删除线", "删除线"),
                enabled && all(|f| f.strike, style.strike),
                cx,
                |this, window, cx| this.toggle_strike(&ToggleStrike, window, cx),
            ))
            .child(self.colour_button(style.color, cx));
        RibbonGroup::new("font", "字体")
            .icon(IconName::Type)
            .fold_order(2)
            .child(ribbon_rows().child(first_row).child(second_row))
    }

    fn colour_button(&self, now: Color, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, label) = ("font-color", "字体颜色");
        let last = self.home.last_color;
        let open = self.home.color_open;
        let shown = cx.entity().downgrade();
        let palette = self.presentation.theme().palette();
        let menu = colour_menu(
            "font-color-menu",
            label,
            self.presentation.theme(),
            Some(now),
            &self.home.color_recent,
        )
        .automatic("自动")
        .on_pick(move |pick, window, cx| {
            let color = crate::colours::picked(&palette, pick);
            let _ = shown.update(cx, |this, cx| this.apply_colour(color, window, cx));
        });
        let on_open_change = cx.listener(move |this, open: &bool, _, cx| {
            this.home.color_open = *open;
            cx.notify();
        });
        RibbonSplitButton::new(id, IconName::Baseline, label)
            .tooltip(label)
            .arrow_label("字体颜色选项")
            .disabled(!self.can_format())
            .on_click(cx.listener(move |this, _, window, cx| this.apply_colour(last, window, cx)))
            .with_arrow(move |arrow| {
                Popover::new("font-color-popover")
                    .open(open)
                    .on_open_change(on_open_change)
                    .trigger(arrow.selected(open))
                    .p_2()
                    .child(menu)
                    .into_any_element()
            })
    }

    fn apply_colour(&mut self, color: Option<Color>, window: &mut Window, cx: &mut Context<Self>) {
        self.home.color_open = false;
        self.home.last_color = color;
        if let Some(color) = color {
            crate::colours::remember(&mut self.home.color_recent, color);
        }
        self.format_runs(window, cx, move |format| format.color = color);
    }

    /// 段落: bullets and numbering, the list level, the line spacing, the
    /// paragraphs' alignment and where the text sits in its shape.
    fn paragraph_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let (_, alignment, anchor, paragraph) = self.shown_style();
        let enabled = self.can_format();
        let bulleted = matches!(paragraph.bullet, Some(Bullet::Char { .. }));
        let numbered = matches!(paragraph.bullet, Some(Bullet::Numbered { .. }));
        let shown = cx.entity().downgrade();
        let spacing_now = match paragraph.line_spacing {
            Some(Spacing::Lines(lines)) => Some(lines),
            None => Some(1.0),
            _ => None,
        };
        let spacing = Button::new("line-spacing")
            .ghost()
            .compact()
            .icon(IconName::ListChevronsUpDown)
            .accessibility_label("行距")
            .tooltip("行距")
            .disabled(!enabled)
            .dropdown_menu({
                let shown = shown.clone();
                move |menu, _, _| {
                    LINE_SPACINGS.iter().fold(menu, |menu, lines| {
                        let shown = shown.clone();
                        let lines = *lines;
                        menu.item(
                            MenuItem::new(format!("{lines:.1}"))
                                .checked(spacing_now.is_some_and(|now| (now - lines).abs() < 0.01))
                                .on_click(move |_, window, cx| {
                                    let _ = shown.update(cx, |this, cx| {
                                        this.set_line_spacing(lines, window, cx)
                                    });
                                }),
                        )
                    })
                }
            });
        let anchor_menu = Button::new("text-anchor")
            .ghost()
            .compact()
            .icon(match anchor {
                VerticalAnchor::Top => IconName::AlignVerticalJustifyStart,
                VerticalAnchor::Middle => IconName::AlignVerticalJustifyCenter,
                VerticalAnchor::Bottom => IconName::AlignVerticalJustifyEnd,
            })
            .accessibility_label("对齐文本")
            .tooltip("对齐文本")
            .disabled(!enabled)
            .dropdown_menu(move |menu, _, _| {
                [
                    (
                        "顶端对齐",
                        VerticalAnchor::Top,
                        IconName::AlignVerticalJustifyStart,
                    ),
                    (
                        "中部对齐",
                        VerticalAnchor::Middle,
                        IconName::AlignVerticalJustifyCenter,
                    ),
                    (
                        "底端对齐",
                        VerticalAnchor::Bottom,
                        IconName::AlignVerticalJustifyEnd,
                    ),
                ]
                .into_iter()
                .fold(menu, |menu, (label, how, icon)| {
                    let shown = shown.clone();
                    menu.item(
                        MenuItem::new(label)
                            .icon(icon)
                            .checked(anchor == how)
                            .on_click(move |_, window, cx| {
                                let _ =
                                    shown.update(cx, |this, cx| this.set_anchor(how, window, cx));
                            }),
                    )
                })
            });
        let first_row = ribbon_row()
            .child(self.tool(
                ("bullets", IconName::List, "项目符号", "项目符号"),
                enabled && bulleted,
                cx,
                |this, window, cx| this.toggle_bullets(false, window, cx),
            ))
            .child(self.tool(
                ("numbering", IconName::ListOrdered, "编号", "编号"),
                enabled && numbered,
                cx,
                |this, window, cx| this.toggle_bullets(true, window, cx),
            ))
            .child(self.tool(
                (
                    "outdent",
                    IconName::ListIndentDecrease,
                    "降低列表级别",
                    "降低列表级别 (Shift+Tab)",
                ),
                false,
                cx,
                |this, window, cx| this.shift_level(false, window, cx),
            ))
            .child(self.tool(
                (
                    "indent",
                    IconName::ListIndentIncrease,
                    "提高列表级别",
                    "提高列表级别 (Tab)",
                ),
                false,
                cx,
                |this, window, cx| this.shift_level(true, window, cx),
            ))
            .child(spacing);
        let second_row = ribbon_row()
            .child(self.tool(
                (
                    "align-left",
                    IconName::TextAlignStart,
                    "左对齐",
                    "左对齐 (Ctrl+L)",
                ),
                enabled && alignment == Alignment::Left,
                cx,
                |this, window, cx| this.align_left(&AlignLeft, window, cx),
            ))
            .child(self.tool(
                (
                    "align-centre",
                    IconName::TextAlignCenter,
                    "居中",
                    "居中 (Ctrl+E)",
                ),
                enabled && alignment == Alignment::Center,
                cx,
                |this, window, cx| this.align_centre(&AlignCentre, window, cx),
            ))
            .child(self.tool(
                (
                    "align-right",
                    IconName::TextAlignEnd,
                    "右对齐",
                    "右对齐 (Ctrl+R)",
                ),
                enabled && alignment == Alignment::Right,
                cx,
                |this, window, cx| this.align_right(&AlignRight, window, cx),
            ))
            .child(self.tool(
                (
                    "justify",
                    IconName::TextAlignJustify,
                    "两端对齐",
                    "两端对齐 (Ctrl+J)",
                ),
                enabled && alignment == Alignment::Justify,
                cx,
                |this, window, cx| this.justify(&Justify, window, cx),
            ))
            .child(anchor_menu);
        RibbonGroup::new("paragraph", "段落")
            .icon(IconName::Pilcrow)
            .fold_order(1)
            .child(ribbon_rows().child(first_row).child(second_row))
    }

    /// 插入: 幻灯片, 表格, 图像, 插图, 链接 and 文本.
    fn insert_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let any = self.slide_count() > 0;
        // As in PowerPoint and on 开始: the icon over its label, as tall as
        // the group.
        let large = |id: &'static str, icon: IconName, label: &'static str, tip: &'static str| {
            RibbonButton::new(id, icon, label)
                .tooltip(tip)
                .disabled(!any)
        };
        let new_slide = large(
            "insert-new-slide",
            IconName::SquarePlus,
            "新建幻灯片",
            "新建幻灯片 (Ctrl+M)",
        )
        .disabled(false)
        .on_click(cx.listener(|this, _, window, cx| this.new_slide(&NewSlide, window, cx)));
        let picture = large(
            "insert-picture",
            IconName::Image,
            "图片",
            "图片：从文件插入图片",
        )
        .on_click(
            cx.listener(|this, _, window, cx| this.insert_picture(&InsertPicture, window, cx)),
        );
        let link = large("insert-link", IconName::Link, "链接", "链接 (Ctrl+K)")
            .disabled(!self.can_format())
            .on_click(cx.listener(|this, _, window, cx| this.insert_link(&InsertLink, window, cx)));
        let placing = self.placing();
        let text_box = large(
            "insert-text-box",
            IconName::SquareDashedText,
            "文本框",
            "文本框：在幻灯片上单击或拖出一个文本框",
        )
        .selected(placing == Some(Placing::TextBox))
        .on_click(
            cx.listener(|this, _, window, cx| this.insert_text_box(&InsertTextBox, window, cx)),
        );
        let shown = cx.entity().downgrade();
        let open_footers = move |shown: gpui_kit::WeakEntity<PresentationWindow>| {
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = shown.update(cx, |this, cx| this.header_footer(&HeaderFooter, window, cx));
            }
        };
        let header_footer = RibbonButton::new("header-footer", IconName::PanelBottom, "页眉和页脚")
            .tooltip("页眉和页脚：日期、幻灯片编号和页脚")
            .disabled(!any)
            .on_click(open_footers(shown.clone()));
        let footers = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .tooltip(format!("{label}：日期、幻灯片编号和页脚"))
                .disabled(!any)
                .on_click(open_footers(shown.clone()))
        };
        vec![
            RibbonGroup::new("insert-slides", "幻灯片")
                .icon(IconName::Presentation)
                .fold_order(3)
                .child(new_slide),
            RibbonGroup::new("insert-tables", "表格")
                .icon(IconName::Table)
                .fold_order(2)
                .child(self.table_button(cx)),
            RibbonGroup::new("insert-images", "图像")
                .icon(IconName::Image)
                .fold_order(2)
                .child(picture)
                .child(
                    large(
                        "embed-media",
                        IconName::Presentation,
                        "音视频",
                        "把 MP4、MP3、M4A 或 WAV 嵌入选中图片，最大 32 MiB",
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.media_for_picture(w, cx))),
                ),
            RibbonGroup::new("insert-illustrations", "插图")
                .icon(IconName::Shapes)
                .fold_order(2)
                .child(self.shapes_button(cx))
                .child(
                    large(
                        "process",
                        IconName::Shapes,
                        "SmartArt",
                        "新建流程图或编辑选中流程图的步骤",
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.smart_art(w, cx))),
                )
                .child(
                    large(
                        "connect-objects",
                        IconName::Link,
                        "连接对象",
                        "连接两个选中的对象，移动对象时自动跟随",
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.join_objects(w, cx))),
                )
                .child(
                    large(
                        "cubic",
                        IconName::Shapes,
                        "曲线",
                        "用两个控制点创建贝塞尔曲线",
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.curve(w, cx))),
                ),
            RibbonGroup::new("insert-links", "链接")
                .icon(IconName::Link)
                .fold_order(1)
                .child(link),
            RibbonGroup::new("insert-text", "文本")
                .icon(IconName::Type)
                .fold_order(1)
                .child(text_box)
                .child(header_footer)
                .child(
                    ribbon_rows()
                        .child(ribbon_row().child(footers(
                            "insert-date",
                            IconName::Calendar,
                            "日期和时间",
                        )))
                        .child(ribbon_row().child(footers(
                            "insert-slide-number",
                            IconName::Hash,
                            "幻灯片编号",
                        ))),
                ),
        ]
    }

    /// 表格: a grid to pick the rows and columns from, and 插入表格….
    fn table_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const COLUMNS: usize = 10;
        const ROWS: usize = 8;
        let open = self.home.table_open;
        let hover = self.home.table_hover;
        let theme = cx.theme();
        let (border, accent, muted, paper) = (
            theme.border,
            theme.primary,
            theme.muted_foreground,
            theme.background,
        );
        let caption = match hover {
            Some((rows, columns)) => format!("{columns}x{rows} 表格"),
            None => "插入表格".to_owned(),
        };
        let shown = cx.entity().downgrade();
        let grid = (0..ROWS).map(|row| {
            h_flex_row()
                .gap_0p5()
                .py_0()
                .children((0..COLUMNS).map(|column| {
                    let lit = hover.is_some_and(|(rows, columns)| row < rows && column < columns);
                    let (on_hover, on_click) = (shown.clone(), shown.clone());
                    div()
                        .id(("table-cell", row * COLUMNS + column))
                        .size(px(16.))
                        .border_1()
                        .border_color(if lit { accent } else { border })
                        .bg(if lit { accent.opacity(0.25) } else { paper })
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                let _ = on_hover.update(cx, |this, cx| {
                                    this.hover_table(Some((row + 1, column + 1)), cx)
                                });
                            }
                        })
                        .on_click(move |_, window, cx| {
                            let _ = on_click.update(cx, |this, cx| {
                                this.insert_table(row + 1, column + 1, window, cx)
                            });
                        })
                }))
        });
        let dialog = {
            let shown = shown.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let _ = shown.update(cx, |this, cx| {
                    this.insert_table_dialog(&InsertTableDialog, window, cx)
                });
            }
        };
        let panel = gpui_kit::component::v_flex()
            .gap_1()
            .child(div().text_sm().text_color(muted).child(caption))
            .child(gpui_kit::component::v_flex().gap_0p5().children(grid))
            .child(
                Button::new("insert-table-dialog")
                    .ghost()
                    .compact()
                    .icon(IconName::Table)
                    .label("插入表格…")
                    .on_click(dialog),
            );
        let on_open_change = cx.listener(|this, open: &bool, _, cx| {
            this.home.table_open = *open;
            if !*open {
                this.home.table_hover = None;
            }
            cx.notify();
        });
        Popover::new("insert-table-popover")
            .open(open)
            .on_open_change(on_open_change)
            .trigger(
                RibbonButton::new("insert-table", IconName::Table, "表格")
                    .caret()
                    .tooltip("表格：选择行数和列数")
                    .disabled(self.slide_count() == 0)
                    .selected(open),
            )
            .p_2()
            .child(panel)
    }

    /// 形状: PowerPoint's gallery of shapes, in its groups; a pick is drawn
    /// on the slide with the pointer.
    fn shapes_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.home.shapes_open;
        let theme = cx.theme();
        let (muted, ink) = (theme.muted_foreground, theme.foreground);
        let shown = cx.entity().downgrade();
        let mut index = 0usize;
        let groups = SHAPES.iter().map(|(group, choices)| {
            let buttons = choices.iter().map(|choice| {
                let choice = *choice;
                index += 1;
                let shown = shown.clone();
                Button::new(("shape-choice", index))
                    .ghost()
                    .compact()
                    .tooltip(choice.name)
                    .accessibility_label(choice.name)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let inset = icon_box(choice.preset, bounds.dilate(px(-1.)));
                                kernova_editor::slide_view::paint_preset_icon(
                                    choice.preset,
                                    choice.arrows,
                                    inset,
                                    ink,
                                    window,
                                );
                            },
                        )
                        .size(px(18.)),
                    )
                    .on_click(move |_, window, cx| {
                        let _ = shown.update(cx, |this, cx| {
                            this.start_placing(Placing::Shape(choice), window, cx)
                        });
                    })
            });
            gpui_kit::component::v_flex()
                .gap_0p5()
                .child(div().text_xs().text_color(muted).child(*group))
                .child(div().flex().flex_wrap().gap_0p5().children(buttons))
        });
        let on_open_change = cx.listener(|this, open: &bool, _, cx| {
            this.home.shapes_open = *open;
            cx.notify();
        });
        Popover::new("insert-shapes-popover")
            .open(open)
            .on_open_change(on_open_change)
            .trigger(
                RibbonButton::new("insert-shapes", IconName::Shapes, "形状")
                    .caret()
                    .tooltip("形状：选一种形状，在幻灯片上单击或拖出来")
                    .disabled(self.slide_count() == 0)
                    .selected(open || matches!(self.placing(), Some(Placing::Shape(_)))),
            )
            .p_2()
            .child(
                gpui_kit::component::v_flex()
                    .id("shape-gallery")
                    .w(px(330.))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .gap_2()
                    .children(groups),
            )
    }

    /// 绘图's 排列, for the selected shapes: their order, then aligning
    /// and distributing them, then turning and mirroring them.
    fn drawing_group(&self, cx: &mut Context<Self>) -> RibbonGroup {
        let shown = cx.entity().downgrade();
        let arrange = Button::new("arrange")
            .ghost()
            .icon(IconName::Layers)
            .label("排列")
            .tooltip("排列：所选对象的层次、对齐和旋转")
            .disabled(!self.any_selected())
            .dropdown_menu(move |menu, _, _| arrange_menu(menu, shown.clone()));
        RibbonGroup::new("drawing", "绘图")
            .icon(IconName::Layers)
            .fold_order(3)
            .child(arrange)
    }
}

/// 排列's menu: 排列对象 (the order), 放置对象 (对齐 and 旋转).
pub(super) fn arrange_menu(
    menu: neo_ui::Menu,
    shown: WeakEntity<PresentationWindow>,
) -> neo_ui::Menu {
    let order = |label: &'static str, icon: IconName, order: ZOrder| {
        let shown = shown.clone();
        MenuItem::new(label)
            .icon(icon)
            .on_click(move |_, window, cx| {
                let _ = shown.update(cx, |this, cx| this.reorder(order, window, cx));
            })
    };
    let aligns = {
        let shown = shown.clone();
        move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
            Align::ALL.into_iter().fold(menu, |menu, how| {
                let shown = shown.clone();
                let menu = if how == Align::Top || how == Align::Across {
                    menu.separator()
                } else {
                    menu
                };
                menu.item(MenuItem::new(how.label()).icon(align_icon(how)).on_click(
                    move |_, window, cx| {
                        let _ = shown.update(cx, |this, cx| this.align(how, window, cx));
                    },
                ))
            })
        }
    };
    let turns =
        {
            let shown = shown.clone();
            move |menu: neo_ui::Menu, _: &mut Window, _: &mut App| {
                Turn::ALL.into_iter().fold(menu, |menu, how| {
                    let shown = shown.clone();
                    let icon = match how {
                        Turn::Right => IconName::RotateCw,
                        Turn::Left => IconName::RotateCcw,
                        Turn::FlipVertical => IconName::FlipVertical2,
                        Turn::FlipHorizontal => IconName::FlipHorizontal2,
                    };
                    menu.item(MenuItem::new(how.label()).icon(icon).on_click(
                        move |_, window, cx| {
                            let _ = shown.update(cx, |this, cx| this.turn(how, window, cx));
                        },
                    ))
                })
            }
        };
    menu.label("排列对象")
        .item(order("置于顶层", IconName::BringToFront, ZOrder::Front))
        .item(order("置于底层", IconName::SendToBack, ZOrder::Back))
        .item(order("上移一层", IconName::BringToFront, ZOrder::Forward))
        .item(order("下移一层", IconName::SendToBack, ZOrder::Backward))
        .separator()
        .label("放置对象")
        .submenu("对齐", aligns)
        .submenu("旋转", turns)
}

fn align_icon(how: Align) -> IconName {
    match how {
        Align::Left => IconName::AlignStartVertical,
        Align::Centre => IconName::AlignCenterVertical,
        Align::Right => IconName::AlignEndVertical,
        Align::Top => IconName::AlignStartHorizontal,
        Align::Middle => IconName::AlignCenterHorizontal,
        Align::Bottom => IconName::AlignEndHorizontal,
        Align::Across => IconName::AlignHorizontalDistributeCenter,
        Align::Down => IconName::AlignVerticalDistributeCenter,
    }
}

/// Where a shape's picture goes in its gallery button: arrows that point
/// across get a wide box and those that point up or down a tall one, as
/// in PowerPoint's gallery, so their shafts show.
fn icon_box(preset: &str, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let wide = matches!(
        preset,
        "rightArrow"
            | "leftArrow"
            | "leftRightArrow"
            | "notchedRightArrow"
            | "homePlate"
            | "chevron"
    );
    let tall = matches!(preset, "upArrow" | "downArrow" | "upDownArrow");
    let size = bounds.size;
    if wide {
        let height = size.height * 0.6;
        Bounds::new(
            bounds.origin + point(px(0.), (size.height - height) / 2.),
            gpui_kit::size(size.width, height),
        )
    } else if tall {
        let width = size.width * 0.6;
        Bounds::new(
            bounds.origin + point((size.width - width) / 2., px(0.)),
            gpui_kit::size(width, size.height),
        )
    } else {
        bounds
    }
}
