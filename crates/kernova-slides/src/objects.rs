//! Bindings that travel with a shape. Do not trust a file name, a URI or an
//! extension to identify media. No file is launched while a deck is read.
use crate::{
    CustomGeometry, EditError, Frame, Freeform, Geometry, Shape, ShapeId, ShapeKind, Slide,
    SlideId, TextBody, Tx,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Binding {
    Connector { from: ShapeId, to: ShapeId },
    Clip { data: Arc<[u8]> },
    Process,
}

pub const MAX_CLIP: usize = 32 * 1024 * 1024;
pub fn clip_format(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() > MAX_CLIP || bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        Some(("wav", "audio/wav"))
    } else if bytes.starts_with(b"ID3") || bytes.starts_with(&[0xff, 0xfb]) {
        Some(("mp3", "audio/mpeg"))
    } else if bytes.get(4..8) == Some(b"ftyp") {
        if &bytes[8..12] == b"M4A " {
            Some(("m4a", "audio/mp4"))
        } else {
            Some(("mp4", "video/mp4"))
        }
    } else {
        None
    }
}
impl Slide {
    pub(crate) fn remap_connectors(&mut self, ids: &HashMap<ShapeId, ShapeId>) {
        for s in &mut self.shapes {
            if let Some(Binding::Connector { from, to }) = s.binding {
                s.binding = ids
                    .get(&from)
                    .zip(ids.get(&to))
                    .map(|(&from, &to)| Binding::Connector { from, to });
            }
        }
    }
}
impl Shape {
    pub fn clip(&self) -> Option<(&'static str, &'static str, Arc<[u8]>)> {
        let Binding::Clip { data } = self.binding.as_ref()? else {
            return None;
        };
        let (ext, kind) = clip_format(data)?;
        Some((ext, kind, data.clone()))
    }
}
/// From the middle of the right edge to the middle of the left edge,
/// swapping sides when the two objects pass each other.
pub fn connected_frame(a: Frame, b: Frame) -> Frame {
    let reverse = a.x + a.width / 2 > b.x + b.width / 2;
    let (x, end) = if reverse {
        (a.x, b.x + b.width)
    } else {
        (a.x + a.width, b.x)
    };
    let (y, bottom) = (a.y + a.height / 2, b.y + b.height / 2);
    let mut f = Frame::new(
        x.min(end),
        y.min(bottom),
        (end - x).abs().max(1),
        (bottom - y).abs().max(1),
    );
    f.flip_h = end < x;
    f.flip_v = bottom < y;
    f
}
impl Tx<'_> {
    pub fn connect(
        &mut self,
        page: SlideId,
        from: ShapeId,
        to: ShapeId,
        curved: bool,
    ) -> Result<ShapeId, EditError> {
        let slide = self
            .presentation()
            .slide(page)
            .ok_or(EditError::SlideNotFound(page))?;
        let endpoint = |id| {
            slide
                .shape(id)
                .filter(|s| !matches!(s.binding, Some(Binding::Connector { .. })))
                .ok_or(EditError::Invalid("请选中同一页的两个对象。"))
        };
        if from == to {
            return Err(EditError::Invalid("请选择不同的对象。"));
        }
        let frame = connected_frame(endpoint(from)?.frame, endpoint(to)?.frame);
        let id = self.add_geometry(
            page,
            if curved {
                "curvedConnector3"
            } else {
                "straightConnector1"
            },
            frame,
        )?;
        self.update_shape(id, |s| {
            s.binding = Some(Binding::Connector { from, to });
            if let ShapeKind::Geometry(g) = &mut s.kind
                && let Some(line) = &mut g.outline
            {
                line.tail = crate::LineEndKind::Triangle.into();
            }
        })?;
        Ok(id)
    }
    pub(crate) fn reconnect(
        &mut self,
        page: SlideId,
        moved: ShapeId,
        remove: bool,
    ) -> Result<(), EditError> {
        let Some(slide) = self.presentation().slide(page) else {
            return Ok(());
        };
        let edits = slide
            .shapes
            .iter()
            .filter_map(|s| {
                let Binding::Connector { from, to } = s.binding.as_ref()? else {
                    return None;
                };
                if moved != *from && moved != *to {
                    return None;
                }
                let frame = connected_frame(slide.shape(*from)?.frame, slide.shape(*to)?.frame);
                Some((s.id, frame))
            })
            .collect::<Vec<_>>();
        for (id, f) in edits {
            if id == moved {
                continue;
            }
            self.update_shape(id, |s| {
                if remove {
                    s.binding = None;
                } else {
                    s.frame = f;
                }
            })?;
        }
        Ok(())
    }
    /// Store an actual DrawingML cubic, editable by PowerPoint's Edit Points.
    pub fn bezier(
        &mut self,
        page: SlideId,
        frame: Frame,
        points: [i64; 4],
    ) -> Result<ShapeId, EditError> {
        use kernova_drawing::custom::{CustomPath, Step, Value};
        if points.iter().any(|v| !(-200..=300).contains(v)) {
            return Err(EditError::Invalid("控制点坐标超出范围。"));
        }
        let [x1, y1, x2, y2] = points;
        let definition = CustomGeometry {
            paths: vec![CustomPath {
                width: 100,
                height: 100,
                steps: vec![
                    Step::MoveTo([0, 100].map(Value::Number)),
                    Step::CubicTo([x1, y1, x2, y2, 100, 0].map(Value::Number)),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let custom = Freeform::new(definition).map_err(|_| EditError::Invalid("无法创建曲线。"))?;
        let id = self.add_geometry(page, "line", frame)?;
        self.update_shape(id, |s| {
            if let ShapeKind::Geometry(g) = &mut s.kind {
                g.preset = "rect".into();
                g.custom = Some(custom);
            }
        })?;
        Ok(id)
    }
    pub fn process(
        &mut self,
        page: SlideId,
        frame: Frame,
        labels: &[String],
    ) -> Result<ShapeId, EditError> {
        if !(2..=12).contains(&labels.len())
            || labels
                .iter()
                .any(|v| v.trim().is_empty() || v.contains(['\n', '\r']) || v.chars().count() > 128)
        {
            return Err(EditError::Invalid("请输入 2 到 12 个简短的步骤。"));
        }
        let mut s = Shape::new(
            ShapeId(0),
            "流程",
            frame,
            ShapeKind::Geometry(Geometry {
                text: TextBody::from_text(&labels.join("\n")),
                ..Geometry::default()
            }),
        );
        s.binding = Some(Binding::Process);
        self.add_shape(page, s)
    }
    pub fn attach_clip(&mut self, poster: ShapeId, data: Arc<[u8]>) -> Result<(), EditError> {
        if clip_format(&data).is_none() {
            return Err(EditError::Invalid(
                "请选择 32 MiB 以内的 MP4、M4A、MP3 或 WAV 文件。",
            ));
        }
        if !self
            .presentation()
            .shape(poster)
            .is_some_and(|s| matches!(s.kind, ShapeKind::Picture(_)))
        {
            return Err(EditError::Invalid("请先选择一张图片作为媒体封面。"));
        }
        self.update_shape(poster, |s| s.binding = Some(Binding::Clip { data }))
    }
}
