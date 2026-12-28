//! 图片格式 is available while one picture is selected.

use super::home::workspace_button;
use super::{Small, group};
use crate::workspace::Workspace;
use crate::workspace::page_setup::{cm_text, points_from_cm, typed_cm};
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use kernova_document::{ImageData, InlineImage, PictureWrap};
use kernova_editor::picture_menu::{WRAPS, layer_menu, position_menu, wrap_menu};
use kernova_editor::{Editor, PictureOperation as Op, Selection, actions};
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Button, Checkbox, DropdownMenu as _, Input, Toast};
use std::sync::Arc;

pub(super) struct PictureControls {
    // Width, height, page x/y, then clearances in document order (L,T,R,B).
    pub(super) fields: [Entity<InputState>; 13],
    position: Option<(f32, f32)>,
    locked: bool,
    shown: Option<(Selection, InlineImage)>,
    _subscriptions: Vec<Subscription>,
}

impl PictureControls {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let fields = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let _subscriptions = fields
            .iter()
            .enumerate()
            .map(|(index, input)| {
                cx.subscribe_in(input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.edit_picture_measurement(index, window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_editor(window, cx);
                    }
                })
            })
            .collect();
        Self {
            fields,
            position: None,
            locked: true,
            shown: None,
            _subscriptions,
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn save_picture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.editor.read(cx).picture_data().cloned() else {
            return;
        };
        let directory = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(crate::workspace::default_directory);
        let name = format!("图片.{}", data.format.extension());
        let path = cx.prompt_for_new_path(&directory, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .and_then(kernova_document::ImageFormat::from_extension);
            if extension != Some(data.format) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.notify(
                        Toast::warning(format!(
                            "请使用原图片的扩展名 .{} 保存。",
                            data.format.extension()
                        )),
                        window,
                        cx,
                    );
                });
                return;
            }
            let saved = cx
                .background_spawn(async move { kernova_format::save_picture(&path, &data) })
                .await;
            if let Err(error) = saved {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.notify(
                        Toast::error(error.to_string()).title("无法保存图片"),
                        window,
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    pub(super) fn picture_groups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<RibbonGroup> {
        let editor = self.editor.read(cx);
        let Some(picture) = editor.selected_picture() else {
            return Vec::new();
        };
        let enabled = editor.can_transform_picture();
        let can_float = editor.can_float_picture();
        let wrap = picture.placement.map(|pos| pos.wrap);
        let floating = wrap.is_some() && can_float;
        let mode = WRAPS
            .iter()
            .find(|(_, mode)| *mode == wrap)
            .map_or("嵌入型", |&(label, _)| label);
        let count = editor.picture_count();
        let cropping = editor.cropping();
        let fx = editor
            .picture_data()
            .map(ImageData::effects)
            .unwrap_or_default();
        let adjustments = effect_values(fx);
        let effects_editor = self.editor.downgrade();
        let selection = editor.selection();
        let edit = |id, icon, label, command, cx: &mut Context<Self>| {
            let tooltip = if enabled {
                label
            } else {
                "支持 PNG、JPEG 和 BMP 静态图片"
            };
            self.labelled_editor_button(
                Small {
                    id,
                    icon,
                    label,
                    tooltip,
                },
                command,
                cx,
            )
            .disabled(!enabled)
        };
        let rotate = ribbon_rows()
            .child(ribbon_row().child(edit(
                "picture-right",
                IconName::RotateCw,
                "向右旋转 90°",
                |e, w, cx| e.transform_picture(Op::RotateRight, w, cx),
                cx,
            )))
            .child(ribbon_row().child(edit(
                "picture-left",
                IconName::RotateCcw,
                "向左旋转 90°",
                |e, w, cx| e.transform_picture(Op::RotateLeft, w, cx),
                cx,
            )));
        let flip = ribbon_rows()
            .child(ribbon_row().child(edit(
                "picture-flip-h",
                IconName::FlipHorizontal2,
                "水平翻转",
                |e, w, cx| e.transform_picture(Op::FlipHorizontal, w, cx),
                cx,
            )))
            .child(ribbon_row().child(edit(
                "picture-flip-v",
                IconName::FlipVertical2,
                "垂直翻转",
                |e, w, cx| e.transform_picture(Op::FlipVertical, w, cx),
                cx,
            )));
        let align = |id, icon, label, command, cx: &mut Context<Self>| {
            ribbon_row().child(self.labelled_editor_button(
                Small {
                    id,
                    icon,
                    label,
                    tooltip: "对齐图片所在的整个段落",
                },
                command,
                cx,
            ))
        };
        let alignment = ribbon_rows()
            .child(align(
                "picture-align-left",
                IconName::TextAlignStart,
                "左对齐",
                |e, w, cx| e.align_left(&actions::AlignLeft, w, cx),
                cx,
            ))
            .child(align(
                "picture-align-center",
                IconName::TextAlignCenter,
                "居中",
                |e, w, cx| e.align_center(&actions::AlignCenter, w, cx),
                cx,
            ))
            .child(align(
                "picture-align-right",
                IconName::TextAlignEnd,
                "右对齐",
                |e, w, cx| e.align_right(&actions::AlignRight, w, cx),
                cx,
            ));
        let crop = self
            .large_button(
                Small {
                    id: "picture-crop",
                    icon: IconName::Crop,
                    label: "裁剪",
                    tooltip: if enabled {
                        "向内拖动黑色手柄，松开裁剪。按 Esc 取消，Ctrl+Z 撤销。"
                    } else {
                        "支持 PNG、JPEG 和 BMP 静态图片"
                    },
                },
                |editor, _, cx| editor.toggle_crop(cx),
                cx,
            )
            .selected(cropping)
            .disabled(!enabled);
        let sizes = ribbon_rows()
            .child(ribbon_row().child(self.labelled_editor_button(
                Small {
                    id: "picture-fit",
                    icon: IconName::MoveHorizontal,
                    label: "适应栏宽",
                    tooltip: "按当前宽高比缩放至正文栏宽",
                },
                Editor::fit_picture,
                cx,
            )))
            .child(ribbon_row().child(self.labelled_editor_button(
                Small {
                    id: "picture-reset",
                    icon: IconName::Ratio,
                    label: "重设大小",
                    tooltip: "恢复当前图片的原始尺寸",
                },
                Editor::reset_picture_size,
                cx,
            )));
        let menu_editor = self.editor.downgrade();
        let positions = self.editor.downgrade();
        let layers = self.editor.downgrade();
        let editors = self.editor.downgrade();
        let menu_button = |id: &'static str, icon, label: &'static str| {
            Button::new(id)
                .ghost()
                .compact()
                .icon(icon)
                .label(label)
                .child(gpui_kit::component::Icon::new(IconName::ChevronDown).size(rems(0.75)))
        };
        let arrange = group("picture-arrange", "排列", IconName::TextWrap)
            .child(
                RibbonButton::new("picture-wrap", IconName::TextWrap, "文字环绕")
                    .caret()
                    .disabled(!can_float)
                    .tooltip("直接拖动图片即可浮动，按住 Alt 暂停吸附，按 Esc 取消")
                    .dropdown_menu(move |menu, _, cx| wrap_menu(menu, &menu_editor, cx)),
            )
            .child(
                RibbonButton::new("picture-place", IconName::Grid3x3, "位置")
                    .caret()
                    .disabled(!can_float)
                    .tooltip("以页边距为基准定位，浮动图片可用方向键微调")
                    .dropdown_menu(move |menu, _, cx| position_menu(menu, &positions, cx)),
            )
            .child(
                ribbon_rows()
                    .child(
                        ribbon_row().child(
                            menu_button("picture-group", IconName::Grid3x3, "多选排列")
                                .disabled(!floating)
                                .tooltip("按 Ctrl 或 Shift 单击同页浮动图片进行多选")
                                .dropdown_menu(move |menu, _, _| {
                                    use kernova_editor::Arrange::*;
                                    [
                                        ("组合", Group),
                                        ("取消组合", Ungroup),
                                        ("左对齐", Left),
                                        ("左右居中", Center),
                                        ("右对齐", Right),
                                        ("顶端对齐", Top),
                                        ("上下居中", Middle),
                                        ("底端对齐", Bottom),
                                        ("横向分布", Horizontal),
                                        ("纵向分布", Vertical),
                                    ]
                                    .into_iter()
                                    .fold(
                                        menu,
                                        |m, (label, op)| {
                                            let e = editors.clone();
                                            m.item(
                                                neo_ui::MenuItem::new(label)
                                                    .disabled(
                                                        count
                                                            < if matches!(op, Horizontal | Vertical)
                                                            {
                                                                3
                                                            } else {
                                                                2
                                                            },
                                                    )
                                                    .on_click(move |_, w, cx| {
                                                        let _ = e.update(cx, |e, cx| {
                                                            e.arrange_pictures(op, w, cx);
                                                            w.focus(&e.focus_handle(cx), cx);
                                                        });
                                                    }),
                                            )
                                        },
                                    )
                                }),
                        ),
                    )
                    .child(
                        ribbon_row().child(
                            menu_button("picture-layers", IconName::Layers, "图层顺序")
                                .disabled(!floating)
                                .tooltip("调整同页浮动图片的前后顺序，或选中被遮挡的图片")
                                .dropdown_menu(move |menu, _, cx| layer_menu(menu, &layers, cx)),
                        ),
                    ),
            );
        let position = floating
            .then(|| self.editor.update(cx, |e, _| e.picture_position_in(window)))
            .flatten();
        let controls = &mut self.ribbon.picture;
        if controls.shown != Some((selection, picture)) || controls.position != position {
            controls.shown = Some((selection, picture));
            controls.position = position;
            let (x, y) = position.unwrap_or_default();
            let distances = picture.placement.map_or([0.; 4], |p| p.distances);
            for (field, value) in controls.fields[8..].iter().zip(&adjustments) {
                field.update(cx, |input, cx| input.set_value(value.clone(), window, cx))
            }
            for (field, points) in controls.fields.iter().zip(
                [picture.width, picture.height, x, y]
                    .into_iter()
                    .chain(distances),
            ) {
                field.update(cx, |input, cx| input.set_value(cm_text(points), window, cx));
            }
        }
        let row = |index: usize, label: &'static str| {
            ribbon_row().child(
                h_flex().gap_2().child(div().text_sm().child(label)).child(
                    div().w(rems(6.25)).child(
                        Input::new(&controls.fields[index])
                            .small()
                            .h(rems(1.6))
                            .accessibility_label(label)
                            .suffix(match index {
                                8 => "°",
                                9.. => "%",
                                _ => "厘米",
                            }),
                    ),
                ),
            )
        };
        let alignment = if floating {
            group("picture-coordinates", "相对纸张", IconName::Grid3x3).child(
                ribbon_rows()
                    .child(row(2, "距左"))
                    .child(row(3, "距上"))
                    .child(ribbon_row().child(div().text_sm().child(mode))),
            )
        } else {
            group("picture-position", "段落对齐", IconName::TextAlignCenter).child(alignment)
        };
        let fields = ribbon_rows()
            .child(row(1, "高度"))
            .child(row(0, "宽度"))
            .child(
                ribbon_row().child(
                    Checkbox::new("picture-lock")
                        .label("锁定纵横比")
                        .checked(controls.locked)
                        .on_click(cx.listener(|this, on: &bool, window, cx| {
                            this.ribbon.picture.locked = *on;
                            this.focus_editor(window, cx);
                            cx.notify();
                        })),
                ),
            );
        // Keep the size fields and (for wrapped pictures) the text
        // clearances reachable while the less frequent commands fold.
        let mut groups = vec![
            group("picture-adjust", "调整", IconName::Image)
                .child(workspace_button(
                    "picture-change",
                    IconName::ImagePlus,
                    "更改图片",
                    "替换图片，保留位置和尺寸",
                    cx,
                    Self::change_picture,
                ))
                .child(crop)
                .child(
                    RibbonButton::new("picture-effects", IconName::Image, "样式和裁剪")
                        .caret()
                        .disabled(!enabled)
                        .tooltip("裁剪比例、形状、边框、压缩或恢复原图")
                        .dropdown_menu(move |menu, _, _| effects_menu(menu, &effects_editor)),
                ),
            group("picture-orientation", "旋转和翻转", IconName::RotateCw)
                .fold_order(1)
                .child(rotate)
                .child(flip),
            arrange,
            group("picture-tone", "校正", IconName::Image)
                .fold_order(0)
                .child(
                    ribbon_rows()
                        .child(row(8, "角度"))
                        .child(row(9, "亮度"))
                        .child(row(10, "对比度")),
                )
                .child(
                    ribbon_rows()
                        .child(row(11, "饱和度"))
                        .child(row(12, "锐化")),
                ),
            alignment.fold_order(2),
            group("picture-size", "大小", IconName::Ratio)
                .fold_order(3)
                .child(sizes)
                .child(fields),
        ];
        if floating && wrap.is_some_and(PictureWrap::wraps_text) {
            let mut spacing = group("picture-spacing", "与文字的距离", IconName::TextWrap)
                .fold_order(4)
                .child(ribbon_rows().child(row(5, "上方")).child(row(7, "下方")));
            if wrap != Some(PictureWrap::TopBottom) {
                spacing = spacing.child(ribbon_rows().child(row(4, "左侧")).child(row(6, "右侧")));
            }
            groups.push(spacing);
        }
        groups
    }

    fn edit_picture_measurement(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controls = &mut self.ribbon.picture;
        let Some((selection, picture)) = controls.shown else {
            return;
        };
        let editor = self.editor.read(cx);
        // A blur event may arrive after the user moved to another picture.
        if editor.selection() != selection || editor.selected_picture() != Some(picture) {
            return;
        }
        let mut points = [picture.width, picture.height];
        let typed = controls.fields[index].read(cx).value();
        if index >= 8 {
            let Some(data) = editor.picture_data() else {
                return;
            };
            if typed == effect_values(data.effects())[index - 8] {
                return;
            }
            controls.shown = None;
            let value = typed
                .trim()
                .trim_end_matches(['°', '%'])
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite());
            if let Some(v) = value {
                let signed = v.round().clamp(-100., 100.) as i16;
                let op = match index {
                    8 => Op::Angle(v.rem_euclid(360.)),
                    9 => Op::Brightness(signed),
                    10 => Op::Contrast(signed),
                    11 => Op::Saturation(signed),
                    _ => Op::Sharpen(signed.max(0) as u8),
                };
                self.editor
                    .update(cx, |e, cx| e.transform_picture(op, window, cx));
            }
            cx.notify();
            return;
        }
        if index >= 4 {
            let Some(mut distances) = picture.placement.map(|pos| pos.distances) else {
                return;
            };
            let edge = index - 4;
            if typed == cm_text(distances[edge]) {
                return;
            }
            controls.shown = None;
            if let Some(value) = typed_cm(&typed).map(points_from_cm) {
                distances[edge] = value;
                self.editor.update(cx, |editor, cx| {
                    editor.set_picture_distances(distances, window, cx)
                });
            }
            cx.notify();
            return;
        }
        if index >= 2 {
            let Some((x, y)) = controls.position else {
                return;
            };
            let mut coords = [x, y];
            if typed == cm_text(coords[index - 2]) {
                return;
            }
            controls.shown = None;
            if let Some(value) = typed_cm(&typed).map(points_from_cm) {
                coords[index - 2] = value;
                self.editor.update(cx, |editor, cx| {
                    editor.position_picture(coords[0], coords[1], window, cx)
                });
            }
            cx.notify();
            return;
        }
        if typed == cm_text(points[index]) {
            return;
        }
        let Some(value) = typed_cm(&typed).map(points_from_cm).filter(|v| *v > 0.) else {
            controls.shown = None;
            cx.notify();
            return;
        };
        if controls.locked {
            points[1 - index] *= value / points[index];
        }
        points[index] = value;
        self.editor.update(cx, |editor, cx| {
            editor.resize_picture(points[0], points[1], window, cx)
        });
    }

    pub(in crate::workspace) fn change_picture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let Some(original) = editor.picture_data().map(|data| data.bytes.clone()) else {
            return;
        };
        let selection = editor.selection();
        let revision = editor.revision();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("更改图片".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let data = cx
                .background_spawn(async move {
                    std::fs::read(path).ok().and_then(ImageData::from_bytes)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let editor = this.editor.read(cx);
                if editor.selection() != selection
                    || editor.revision() != revision
                    || !editor
                        .picture_data()
                        .is_some_and(|data| Arc::ptr_eq(&original, &data.bytes))
                {
                    this.notify(Toast::warning("选区已改变，已取消更改图片。"), window, cx);
                } else if let Some(data) = data {
                    this.editor
                        .update(cx, |editor, cx| editor.replace_picture(data, window, cx));
                } else {
                    this.notify(Toast::error("无法读取或识别这张图片。"), window, cx);
                }
                this.focus_editor(window, cx);
            });
        })
        .detach();
    }
}

fn effect_values(fx: kernova_document::photo::Effects) -> [String; 5] {
    [
        fx.degrees.to_string(),
        fx.brightness.to_string(),
        fx.contrast.to_string(),
        fx.saturation.to_string(),
        fx.sharpen.to_string(),
    ]
}
fn effects_menu(menu: neo_ui::Menu, editor: &WeakEntity<Editor>) -> neo_ui::Menu {
    use kernova_document::photo::{Frame, Mask};
    let item = |label: &'static str, op| {
        let editor = editor.clone();
        neo_ui::MenuItem::new(label).on_click(move |_, window, cx| {
            let _ = editor.update(cx, |e, cx| {
                e.transform_picture(op, window, cx);
                window.focus(&e.focus_handle(cx), cx);
            });
        })
    };
    menu.item(item("正方形 1∶1", Op::CropRatio(1.)))
        .item(item("横向 4∶3", Op::CropRatio(4. / 3.)))
        .item(item("宽屏 16∶9", Op::CropRatio(16. / 9.)))
        .item(item("纵向 3∶4", Op::CropRatio(0.75)))
        .item(item("取消裁剪", Op::ResetCrop))
        .separator()
        .item(item("裁剪为椭圆", Op::Shape(Mask::Ellipse)))
        .item(item("裁剪为圆角矩形", Op::Shape(Mask::RoundRect)))
        .item(item("裁剪为菱形", Op::Shape(Mask::Diamond)))
        .separator()
        .item(item("墨色相框", Op::Style(Frame::Ink)))
        .item(item("白色相框", Op::Style(Frame::White)))
        .item(item("青色相框", Op::Style(Frame::Teal)))
        .item(item("无相框", Op::Style(Frame::None)))
        .separator()
        .item(item("压缩至 1920 像素并丢弃原图", Op::Compress(1920)))
        .item(item("压缩至 960 像素并丢弃原图", Op::Compress(960)))
        .item(item("恢复原图及原始大小", Op::Reset))
}
