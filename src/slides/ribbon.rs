//! The presentation window's ribbon, as PowerPoint's 开始 tab has it so far:
//! 剪贴板 (粘贴, 剪切, 复制, for the selected shapes or else the chosen
//! slides), 幻灯片 (新建幻灯片 with its layouts, 版式, 重设, 复制幻灯片 and
//! 删除) and 绘图's 排列 (the order, alignment and turning of the selected
//! shapes). The other tabs come with the steps that need them.

use super::objects::{Align, PasteObjects, Turn};
use super::operations::layout_name;
use super::{DuplicateSlides, NewSlide, PresentationWindow};
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use kernova_slides::{Layout, SlideSize, ZOrder};
use neo_ui::ribbon::{Ribbon, RibbonGroup, RibbonSplitButton, RibbonTab, ribbon_row, ribbon_rows};
use neo_ui::{Button, DropdownMenu as _, MenuItem};

const HOME: &str = "home";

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

impl PresentationWindow {
    pub(super) fn ribbon(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let groups = vec![
            self.clipboard_group(cx),
            self.slides_group(cx),
            self.drawing_group(cx),
        ];
        Ribbon::new("presentation-ribbon")
            .tab(RibbonTab::new(HOME, "开始"))
            .selected(HOME)
            .collapsed(self.ribbon_collapsed)
            .collapse_shortcut("Ctrl+F1")
            .content_focus(&self.focus)
            .on_collapse(cx.listener(|this, collapsed: &bool, window, cx| {
                this.ribbon_collapsed = *collapsed;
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
fn arrange_menu(menu: neo_ui::Menu, shown: WeakEntity<PresentationWindow>) -> neo_ui::Menu {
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
