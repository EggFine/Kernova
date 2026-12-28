//! Insertion tools bound to the selected page and shape, including while a
//! file chooser is open.
use super::{PresentationWindow, Toast};
use gpui_kit::*;
use kernova_slides::{Binding, MAX_CLIP, ShapeKind};
use std::{
    io::{Read, Write},
    sync::Arc,
};
impl PresentationWindow {
    pub(super) fn join_objects(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let [a, b] = self.selected_shapes()[..] else {
            self.notify(Toast::warning("请选择两个形状或图片。"), w, cx);
            return;
        };
        if let Some(id) = self.try_edit(w, cx, |tx| tx.connect(page, a, b, true)) {
            self.select_shapes(vec![id], cx);
        }
    }
    pub(super) fn curve(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let frame = self
            .presentation
            .slide_size()
            .scale_from_default((3048000, 2286000, 6096000, 2286000));
        let weak = cx.weak_entity();
        crate::entry::open(
            "三次贝塞尔曲线",
            [
                ("控制点 1（横坐标, 纵坐标，单位为百分比）", "35,0".into()),
                ("控制点 2（起点为左下，终点为右上）", "65,100".into()),
            ],
            w,
            cx,
            move |v, w, cx| {
                let point = |s: &str| {
                    s.replace('，', ",")
                        .split(',')
                        .map(|n| n.trim().parse::<i64>().ok())
                        .collect::<Option<Vec<_>>>()
                };
                let (Some(a), Some(b)) = (point(&v[0]), point(&v[1])) else {
                    return Err("请输入数字坐标。".into());
                };
                if a.len() != 2 || b.len() != 2 {
                    return Err("每个点需要两个坐标。".into());
                }
                let _ = weak.update(cx, |this, cx| {
                    if let Some(id) =
                        this.try_edit(w, cx, |tx| tx.bezier(page, frame, [a[0], a[1], b[0], b[1]]))
                    {
                        this.select_shapes(vec![id], cx);
                    }
                });
                Ok(())
            },
        );
    }
    pub(super) fn smart_art(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.presentation.slides().get(self.current).map(|s| s.id) else {
            return;
        };
        let frame = self
            .presentation
            .slide_size()
            .scale_from_default((950000, 2350000, 10292000, 1800000));
        let selected = self.selected_shapes();
        let current = match selected[..] {
            [id] => self
                .shape_on_slide(id)
                .filter(|s| matches!(s.binding, Some(Binding::Process))),
            _ => None,
        };
        let initial = current.map_or_else(
            || "计划、执行、复盘".to_owned(),
            |s| s.plain_text().replace('\n', "、"),
        );
        let existing = current.map(|s| s.id);
        let weak = cx.weak_entity();
        crate::entry::open(
            "SmartArt 流程图",
            [("步骤（用顿号分隔）", initial)],
            w,
            cx,
            move |v, w, cx| {
                let labels = v[0]
                    .split('、')
                    .map(|s| s.trim().to_string())
                    .collect::<Vec<_>>();
                if !(2..=12).contains(&labels.len())
                    || labels
                        .iter()
                        .any(|s| s.is_empty() || s.chars().count() > 128)
                {
                    return Err("请填写 2 至 12 个步骤，每步最多 128 个字符。".into());
                }
                let _ = weak.update(cx, |this, cx| {
                    if let Some(id) = this.try_edit(w, cx, |tx| {
                        if let Some(id) = existing {
                            tx.set_text(id, &labels.join("\n"))?;
                            Ok(id)
                        } else {
                            tx.process(page, frame, &labels)
                        }
                    }) {
                        this.select_shapes(vec![id], cx);
                    }
                });
                Ok(())
            },
        );
    }
    pub(super) fn media_for_picture(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let selection = self.selected_shapes();
        let poster = match selection[..] {
            [id] if self
                .shape_on_slide(id)
                .is_some_and(|s| matches!(s.kind, ShapeKind::Picture(_))) =>
            {
                id
            }
            _ => {
                self.notify(Toast::warning("请先选择一张图片作为音视频封面。"), w, cx);
                return;
            }
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("嵌入媒体".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = cx
                .background_spawn(async move {
                    let file = std::fs::File::open(path)?;
                    let mut data = Vec::new();
                    file.take((MAX_CLIP + 1) as u64).read_to_end(&mut data)?;
                    Ok::<_, std::io::Error>(Arc::<[u8]>::from(data))
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(data) => {
                    if this
                        .try_edit(w, cx, |tx| tx.attach_clip(poster, data))
                        .is_some()
                    {
                        this.notify(Toast::success("已嵌入媒体，放映时单击封面播放。"), w, cx);
                    }
                }
                Err(e) => this.notify(Toast::error(e.to_string()), w, cx),
            });
        })
        .detach();
    }
}

// The caller keeps the temporary file alive for the duration of the show.
// The extension is derived from the file signature. Never use a file name
// or command supplied by the presentation.
pub(super) fn play(bytes: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
    let (ext, _) = kernova_slides::clip_format(bytes).ok_or(std::io::ErrorKind::InvalidData)?;
    let mut file = tempfile::Builder::new()
        .prefix("kernova-")
        .suffix(&format!(".{ext}"))
        .tempfile()?;
    file.write_all(bytes)?;
    file.flush()?;
    #[cfg(target_os = "windows")]
    let viewer = "explorer.exe";
    #[cfg(target_os = "macos")]
    let viewer = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let viewer = "xdg-open";
    let mut handle = std::process::Command::new(viewer)
        .arg(file.path())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = handle.wait();
    });
    Ok(file)
}
