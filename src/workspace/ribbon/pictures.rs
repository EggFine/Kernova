//! 图片格式 is available while one inline picture is selected.

use super::home::workspace_button;
use super::{Small, group};
use crate::workspace::Workspace;
use crate::workspace::page_setup::{cm_text, points_from_cm, typed_cm};
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use kernova_document::{ImageData, InlineImage};
use kernova_editor::{Editor, PictureOperation as Op, Selection, actions};
use neo_ui::ribbon::{RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Checkbox, Input, Toast};
use std::sync::Arc;

pub(super) struct PictureControls {
    pub(super) fields: [Entity<InputState>; 2],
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
                        this.set_picture_size(index, window, cx);
                    }
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.focus_editor(window, cx);
                    }
                })
            })
            .collect();
        Self {
            fields,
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
        let cropping = editor.cropping();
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
        let controls = &mut self.ribbon.picture;
        if controls.shown != Some((selection, picture)) {
            controls.shown = Some((selection, picture));
            for (field, points) in controls.fields.iter().zip([picture.width, picture.height]) {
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
                            .suffix("厘米"),
                    ),
                ),
            )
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
        vec![
            group("picture-adjust", "调整", IconName::Image)
                .child(workspace_button(
                    "picture-change",
                    IconName::ImagePlus,
                    "更改图片",
                    "替换图片，保留位置和尺寸",
                    cx,
                    Self::change_picture,
                ))
                .child(crop),
            group("picture-orientation", "旋转和翻转", IconName::RotateCw)
                .child(rotate)
                .child(flip),
            group("picture-position", "段落对齐", IconName::TextAlignCenter).child(alignment),
            group("picture-size", "大小", IconName::Ratio)
                .child(sizes)
                .child(fields),
        ]
    }

    fn set_picture_size(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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
