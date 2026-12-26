//! The ribbon, context menu and the button by the picture use the same choices.
use super::{Editor, PictureOrder};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_document::{PictureOffset, PictureReference, PictureWrap, WrapSide};
use neo_ui::{Button, DropdownMenu as _, Menu, MenuItem};

pub const WRAPS: [(&str, Option<PictureWrap>); 7] = [
    ("嵌入型", None),
    ("四周型", Some(PictureWrap::Square)),
    ("紧密型", Some(PictureWrap::Tight)),
    ("穿越型", Some(PictureWrap::Through)),
    ("上下型", Some(PictureWrap::TopBottom)),
    ("衬于文字下方", Some(PictureWrap::Behind)),
    ("浮于文字上方", Some(PictureWrap::Front)),
];

pub fn wrap_menu(menu: Menu, editor: &WeakEntity<Editor>, cx: &App) -> Menu {
    let placement = editor
        .upgrade()
        .and_then(|e| e.read(cx).selected_picture()?.placement);
    let current = placement.map(|p| p.wrap);
    let menu =
        WRAPS.into_iter().fold(menu, |menu, (label, mode)| {
            let editor = editor.clone();
            let menu = if matches!(mode, Some(PictureWrap::Square | PictureWrap::Behind)) {
                menu.separator()
            } else {
                menu
            };
            menu.item(MenuItem::new(label).checked(current == mode).on_click(
                move |_, window, cx| {
                    let _ = editor.update(cx, |editor, cx| {
                        editor.set_picture_wrap(mode, window, cx);
                        window.focus(&editor.focus_handle(cx), cx);
                    });
                },
            ))
        });
    let Some(placement) = placement else {
        return menu;
    };
    let menu = if placement.wrap.wraps_text() && placement.wrap != PictureWrap::TopBottom {
        let quick = editor.clone();
        menu.submenu("文字位置", move |menu, _, _| {
            [
                ("两侧", WrapSide::Both),
                ("只在左侧", WrapSide::Left),
                ("只在右侧", WrapSide::Right),
                ("只在较宽一侧", WrapSide::Largest),
            ]
            .into_iter()
            .fold(menu, |menu, (label, side)| {
                let editor = quick.clone();
                menu.item(
                    MenuItem::new(label)
                        .checked(placement.side == side)
                        .on_click(move |_, window, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.set_picture_wrap_side(side, window, cx);
                                window.focus(&editor.focus_handle(cx), cx);
                            });
                        }),
                )
            })
        })
    } else {
        menu
    };
    let menu =
        if placement.wrap.wraps_text() {
            let quick = editor.clone();
            menu.submenu("与文字的距离", move |menu, _, _| {
                let default = [9., 0., 9., 0.];
                let cm = |n: f32| [n * 72. / 2.54; 4];
                [
                    ("默认", default),
                    ("无间距", [0.; 4]),
                    ("0.2 厘米", cm(0.2)),
                    ("0.5 厘米", cm(0.5)),
                    ("1 厘米", cm(1.)),
                ]
                .into_iter()
                .fold(menu, |menu, (label, value)| {
                    let editor = quick.clone();
                    let active = value
                        .iter()
                        .zip(placement.distances)
                        .all(|(a, b)| (a - b).abs() < 0.01);
                    menu.item(MenuItem::new(label).checked(active).on_click(
                        move |_, window, cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.set_picture_distances(value, window, cx);
                                window.focus(&editor.focus_handle(cx), cx);
                            });
                        },
                    ))
                })
            })
        } else {
            menu
        };
    [("随文字移动", true), ("固定在页面上", false)]
        .into_iter()
        .fold(menu.separator(), |menu, (label, follow)| {
            let editor = editor.clone();
            menu.item(
                MenuItem::new(label)
                    .checked(placement.moves_with_text() == follow)
                    .on_click(move |_, window, cx| {
                        let _ = editor.update(cx, |editor, cx| {
                            editor.move_picture_with_text(follow, window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        });
                    }),
            )
        })
}

pub fn position_menu(menu: Menu, editor: &WeakEntity<Editor>, cx: &App) -> Menu {
    use PictureOffset::{Center, End, Start};
    let current = editor
        .upgrade()
        .and_then(|e| e.read(cx).selected_picture()?.placement);
    let presets = [
        ("左上角", Start, Start),
        ("顶部居中", Center, Start),
        ("右上角", End, Start),
        ("中部靠左", Start, Center),
        ("页面居中", Center, Center),
        ("中部靠右", End, Center),
        ("左下角", Start, End),
        ("底部居中", Center, End),
        ("右下角", End, End),
    ];
    presets
        .into_iter()
        .enumerate()
        .fold(menu, |menu, (i, (label, x, y))| {
            let menu = if i == 3 || i == 6 {
                menu.separator()
            } else {
                menu
            };
            let editor = editor.clone();
            let selected = current.is_some_and(|p| {
                p.horizontal == (PictureReference::Margin, x)
                    && p.vertical == (PictureReference::Margin, y)
            });
            menu.item(
                MenuItem::new(label)
                    .checked(selected)
                    .on_click(move |_, window, cx| {
                        let _ = editor.update(cx, |editor, cx| {
                            editor.align_picture(x, y, window, cx);
                            window.focus(&editor.focus_handle(cx), cx);
                        });
                    }),
            )
        })
}

pub fn layer_menu(menu: Menu, editor: &WeakEntity<Editor>, cx: &App) -> Menu {
    let Some(entity) = editor.upgrade() else {
        return menu;
    };
    let selected = entity.read(cx);
    let (up, down) = selected
        .picture_stack()
        .map_or((false, false), |(stack, i)| (i + 1 < stack.len(), i > 0));
    let mut menu = menu;
    for (label, order, enabled) in [
        ("置于顶层", PictureOrder::Front, up),
        ("置于底层", PictureOrder::Back, down),
        ("上移一层", PictureOrder::Forward, up),
        ("下移一层", PictureOrder::Backward, down),
    ] {
        let editor = editor.clone();
        let icon = if matches!(order, PictureOrder::Front | PictureOrder::Forward) {
            IconName::BringToFront
        } else {
            IconName::SendToBack
        };
        menu = menu.item(MenuItem::new(label).icon(icon).disabled(!enabled).on_click(
            move |_, window, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.reorder_picture(order, window, cx);
                    window.focus(&editor.focus_handle(cx), cx);
                });
            },
        ));
    }
    let overlap = selected.overlapping_picture();
    let editor = editor.clone();
    menu.separator().item(
        MenuItem::new("选择下一张重叠图片")
            .disabled(overlap.is_none())
            .on_click(move |_, window, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    if let Some(pos) = editor.overlapping_picture() {
                        editor.select_picture(pos, window, cx);
                        editor.autoscroll = false;
                    }
                    window.focus(&editor.focus_handle(cx), cx);
                });
            }),
    )
}

impl Editor {
    /// A floating trigger next to the selected picture, outside its handles.
    /// Keep it inside the viewport even at high zoom and at the paper edges.
    pub(in crate::editor) fn quick_layout(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.cropping || self.drag.is_some() || !self.can_float_picture() {
            return None;
        }
        self.lay_out(window);
        let bounds = self.picture_frame()?.bounds;
        let area = self.viewport;
        let side = px(34.);
        let gap = px(10.);
        if !bounds.intersects(&area)
            || area.size.width < side + gap
            || area.size.height < side + gap + px(2.)
        {
            return None;
        }
        let right = bounds.right() + gap;
        let left = bounds.left() - side - gap;
        let x = if right + side + gap <= area.right() {
            right
        } else if left >= area.left() + gap {
            left
        } else {
            bounds.right() - side - gap
        };
        let x = (x - area.left()).clamp(px(0.), area.size.width - side - gap);
        let y = (bounds.top() - area.top()).clamp(px(2.), area.size.height - side - gap);
        let editor = cx.entity().downgrade();
        let button = Button::new("picture-quick-layout")
            .outline()
            .icon(IconName::TextWrap)
            .accessibility_label("布局选项")
            .tooltip("布局选项")
            .dropdown_menu(move |menu, _, cx| {
                let position = editor.clone();
                let menu = wrap_menu(menu.label("文字环绕"), &editor, cx)
                    .separator()
                    .submenu("位置", move |menu, _, cx| {
                        position_menu(menu, &position, cx)
                    });
                if editor.upgrade().is_some_and(|e| {
                    e.read(cx)
                        .selected_picture()
                        .is_some_and(|p| p.placement.is_some())
                }) {
                    let order = editor.clone();
                    menu.submenu("图层顺序", move |menu, _, cx| {
                        layer_menu(menu, &order, cx)
                    })
                } else {
                    menu
                }
            });
        Some(
            div()
                .absolute()
                .left(x)
                .top(y)
                .occlude()
                .shadow_sm()
                .rounded_md()
                .child(button)
                .into_any_element(),
        )
    }
}
