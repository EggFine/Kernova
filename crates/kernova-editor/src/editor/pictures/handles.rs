//! Picture selection and handles in window coordinates. The preview does
//! not change the document until the mouse is released.

use super::*;
use gpui_kit::{fill, outline, rgb, rgba};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PictureFrame {
    pub(crate) moving: Option<ImageId>,
    guides: [Option<Bounds<Pixels>>; 2],
    pub(crate) bounds: Bounds<Pixels>,
    crop: bool,
    preview: Option<Bounds<Pixels>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PictureDrag {
    frame: PictureFrame,
    start: Point<Pixels>,
    handle: Handle,
    picture: InlineImage,
    selection: Selection,
}

/// -1 for the near edge, 0 for the middle, 1 for the far edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Handle(i8, i8);

impl Handle {
    const ALL: [Self; 8] = [
        Self(-1, -1),
        Self(1, -1),
        Self(-1, 1),
        Self(1, 1),
        Self(0, -1),
        Self(0, 1),
        Self(-1, 0),
        Self(1, 0),
    ];

    fn at(self, bounds: Bounds<Pixels>) -> Point<Pixels> {
        let center = bounds.center();
        center
            + point(
                bounds.size.width * (self.0 as f32 / 2.),
                bounds.size.height * (self.1 as f32 / 2.),
            )
    }

    fn cursor(self) -> CursorStyle {
        match self {
            Self(0, _) => CursorStyle::ResizeUpDown,
            Self(_, 0) => CursorStyle::ResizeLeftRight,
            Self(x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    fn dragged(self, bounds: Bounds<Pixels>, delta: Point<Pixels>, crop: bool) -> Bounds<Pixels> {
        let w = bounds.size.width;
        let h = bounds.size.height;
        let mut width = (w + delta.x * self.0 as f32).max(px(4.).min(w));
        let mut height = (h + delta.y * self.1 as f32).max(px(4.).min(h));
        if crop {
            width = width.min(w);
            height = height.min(h);
        } else if self.0 != 0 && self.1 != 0 {
            // Project the pointer onto the diagonal to preserve aspect ratio.
            let (a, b) = (f32::from(w), f32::from(h));
            let scale = (a * f32::from(width) + b * f32::from(height)) / (a * a + b * b);
            width = w * scale;
            height = h * scale;
        }
        let x = if self.0 < 0 {
            bounds.right() - width
        } else {
            bounds.left()
        };
        let y = if self.1 < 0 {
            bounds.bottom() - height
        } else {
            bounds.top()
        };
        Bounds::new(point(x, y), size(width, height))
    }
}

impl PictureFrame {
    fn handle(self, at: Point<Pixels>) -> Option<Handle> {
        Handle::ALL
            .into_iter()
            .filter_map(|handle| {
                let distance = (at - handle.at(self.bounds)).magnitude();
                (distance <= 6.).then_some((handle, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(handle, _)| handle)
    }

    pub(crate) fn paint(self, window: &mut Window) {
        for line in self.guides.into_iter().flatten() {
            window.paint_quad(fill(line, rgb(0x09ae84)));
        }
        let bounds = self.preview.unwrap_or(self.bounds);
        let color = if self.crop {
            rgb(0x192624)
        } else {
            rgb(0x00878b)
        };
        if self.crop && self.preview.is_some() {
            let old = self.bounds;
            for (x, y, w, h) in [
                (
                    old.left(),
                    old.top(),
                    old.size.width,
                    bounds.top() - old.top(),
                ),
                (
                    old.left(),
                    bounds.bottom(),
                    old.size.width,
                    old.bottom() - bounds.bottom(),
                ),
                (
                    old.left(),
                    bounds.top(),
                    bounds.left() - old.left(),
                    bounds.size.height,
                ),
                (
                    bounds.right(),
                    bounds.top(),
                    old.right() - bounds.right(),
                    bounds.size.height,
                ),
            ] {
                if w > px(0.) && h > px(0.) {
                    window.paint_quad(fill(Bounds::new(point(x, y), size(w, h)), rgba(0x10182088)));
                }
            }
        }
        window.paint_quad(outline(bounds, color, Default::default()).border_widths(px(1.5)));
        for handle in Handle::ALL {
            let at = handle.at(bounds);
            let dot = Bounds::centered_at(at, size(px(9.), px(9.)));
            let radius = if self.crop { px(0.) } else { px(4.5) };
            let (bg, edge) = if self.crop {
                (color, rgb(0xffffff))
            } else {
                (rgb(0xffffff), color)
            };
            window.paint_quad(fill(dot, bg).corner_radii(radius));
            window.paint_quad(
                outline(dot, edge, Default::default())
                    .border_widths(px(1.5))
                    .corner_radii(radius),
            );
        }
    }
}

impl PictureDrag {
    pub(in crate::editor) fn update(mut self, at: Point<Pixels>) -> Self {
        self.frame.preview = Some(self.handle.dragged(
            self.frame.bounds,
            at - self.start,
            self.frame.crop,
        ));
        self
    }

    pub(in crate::editor) fn finish(
        self,
        editor: &mut Editor,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) {
        let old = self.frame.bounds;
        let Some(new) = self.frame.preview else {
            return;
        };
        if old == new
            || editor.selection != self.selection
            || editor.selected_picture() != Some(self.picture)
        {
            return;
        }
        if self.frame.crop {
            editor.transform_picture(
                PictureOperation::Crop {
                    left: (new.left() - old.left()) / old.size.width,
                    top: (new.top() - old.top()) / old.size.height,
                    right: (new.right() - old.left()) / old.size.width,
                    bottom: (new.bottom() - old.top()) / old.size.height,
                },
                window,
                cx,
            );
        } else {
            let points =
                |length: Pixels| f32::from(length) / crate::layout::PX_PER_PT / editor.zoom;
            if self.picture.placement.is_some() {
                editor.resize_floating(new, self.picture, window, cx);
            } else {
                editor.resize_picture(points(new.size.width), points(new.size.height), window, cx);
            }
        }
    }
}

impl Editor {
    pub(in crate::editor) fn picture_frame(&self) -> Option<PictureFrame> {
        if let Some(Drag::MovePicture(drag)) = self.drag {
            let preview = drag.preview(self)?;
            return Some(PictureFrame {
                moving: Some(preview.image),
                bounds: preview.bounds,
                guides: preview.guides,
                crop: false,
                preview: None,
            });
        }
        if let Some(Drag::Picture(drag)) = self.drag {
            return Some(drag.frame);
        }
        self.selected_picture()?;
        let pos = self.ordered_selection().0;
        let layout = self.layout.as_ref()?;
        let text = self.text_view()?;
        for page in self.visible_pages(layout) {
            if let Some((_, rect)) = text.pictures_on(page).find(|(at, _)| *at == pos) {
                let origin = self.page_in_window(layout, page) + rect.origin * self.zoom;
                let bounds = Bounds::new(
                    origin,
                    size(rect.size.width * self.zoom, rect.size.height * self.zoom),
                );
                if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                    return Some(PictureFrame {
                        moving: None,
                        guides: [None, None],
                        bounds,
                        crop: self.cropping,
                        preview: None,
                    });
                }
            }
        }
        None
    }

    pub(in crate::editor) fn picture_drag(&self, start: Point<Pixels>) -> Option<PictureDrag> {
        let frame = self.picture_frame()?;
        let handle = frame.handle(start)?;
        Some(PictureDrag {
            frame,
            start,
            handle,
            picture: self.selected_picture()?,
            selection: self.selection,
        })
    }

    pub(super) fn hit_picture(&self, at: Point<Pixels>) -> Option<Position> {
        let layout = self.layout.as_ref()?;
        let (page, pos) = self.on_page(layout, self.to_content(at));
        let text = self.text_view()?;
        let sheet = text.sheet(page)?;
        let local = pos - text.corner();
        // A line may pass through the opening of a picture or in front
        // of a watermark. Let those glyphs receive the click and caret.
        let mut over_text = None;
        text.pictures_on(page)
            .find(|(at, rect)| {
                if !rect.contains(&pos) {
                    return false;
                }
                if !sheet.floating.iter().any(|pic| {
                    (pic.wrap.uses_contour() || pic.behind())
                        && text.layout().position_of(pic.block, pic.offset) == *at
                }) {
                    return true;
                }
                !*over_text.get_or_insert_with(|| {
                    sheet.lines.iter().any(|line| {
                        let row = line.layout();
                        local.y >= line.at.y
                            && local.y < line.at.y + row.height
                            && row.pieces.iter().any(|piece| {
                                let left = line.at.x + row.left + piece.x;
                                local.x >= left && local.x < left + piece.glyphs.width
                            })
                    })
                })
            })
            .map(|(pos, _)| pos)
    }

    pub(in crate::editor) fn picture_pointer(&self, at: Point<Pixels>) -> Option<CursorStyle> {
        if let Some(handle) = self.picture_frame().and_then(|frame| frame.handle(at)) {
            return Some(handle.cursor());
        }
        self.picture_at(self.hit_picture(at)?)?;
        Some(CursorStyle::OpenHand)
    }

    pub(in crate::editor) fn click_picture(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(pos) = self.hit_picture(at)
            && !self.extra_pictures.is_empty()
            && (self.extra_pictures.contains(&pos) || pos == self.ordered_selection().0)
        {
            return true;
        }
        if let Some(pos) = self.hit_picture(at)
            && self.select_picture(pos, window, cx)
        {
            self.autoscroll = false;
            return true;
        }
        false
    }

    pub fn cropping(&self) -> bool {
        self.cropping && self.selected_picture().is_some()
    }

    pub fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        if self.can_transform_picture() {
            self.cropping = !self.cropping;
            cx.emit(EditorEvent::SelectionChanged);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_keeps_the_opposite_corner_and_crops_inside_the_picture() {
        let rect = Bounds::new(point(px(50.), px(40.)), size(px(200.), px(100.)));
        let delta = point(px(80.), px(40.));
        let corner = Handle(-1, -1).dragged(rect, delta, false);
        assert_eq!(corner.bottom_right(), rect.bottom_right());
        assert!((corner.size.width - px(120.)).abs() < px(0.001));
        assert!((corner.size.height - px(60.)).abs() < px(0.001));
        let side = Handle(0, 1).dragged(rect, delta, false);
        assert_eq!(side.size, size(px(200.), px(140.)));
        let cropped = Handle(-1, 1).dragged(rect, delta, true);
        assert_eq!(cropped.size, size(px(120.), px(100.)));
        assert_eq!(cropped.bottom_right(), rect.bottom_right());
    }
}
