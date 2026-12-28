//! Pixel operations run off the UI thread. Keep the original resource for
//! undo and for other references, and encode the edited picture losslessly.

use super::*;
use gpui_kit::AppContext as _;
use kernova_document::photo::{Effects, Frame, Mask};
#[cfg(test)]
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureOperation {
    Reset,
    ResetCrop,
    Angle(f32),
    Brightness(i16),
    Contrast(i16),
    Saturation(i16),
    Sharpen(u8),
    Shape(Mask),
    Style(Frame),
    CropRatio(f32),
    Compress(u32),
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
    /// Edges of the kept rectangle as fractions of the original picture.
    Crop {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    },
}

impl PictureOperation {
    fn render(
        self,
        data: &ImageData,
        mut picture: InlineImage,
    ) -> Option<(InlineImage, ImageData)> {
        if let Self::Compress(limit) = self {
            return Some((picture, data.compressed(limit)?));
        }
        let old = data.effects();
        let mut fx = old;
        let source = data.original();
        let (mut w, mut h) = old.unrotated(picture.width, picture.height, source.natural_size());
        let [l, t, r, b] = old.trim;
        let (rw, rh) = (1. - l - r, 1. - t - b);
        match self {
            Self::Reset => fx = Effects::default(),
            Self::ResetCrop => {
                fx.trim = [0.; 4];
                fx.mask = Mask::Rectangle
            }
            Self::RotateLeft => fx.degrees -= 90.,
            Self::RotateRight => fx.degrees += 90.,
            Self::Angle(v) => fx.degrees = v,
            Self::FlipHorizontal if old.turned() => fx.flip_v ^= true,
            Self::FlipVertical if old.turned() => fx.flip_h ^= true,
            Self::FlipHorizontal => fx.flip_h ^= true,
            Self::FlipVertical => fx.flip_v ^= true,
            Self::Brightness(v) => fx.brightness = v,
            Self::Contrast(v) => fx.contrast = v,
            Self::Saturation(v) => fx.saturation = v,
            Self::Sharpen(v) => fx.sharpen = v,
            Self::Shape(v) => fx.mask = v,
            Self::Style(v) => fx.frame = v,
            Self::CropRatio(ratio) => {
                if ratio <= 0. || !ratio.is_finite() {
                    return None;
                }
                let ratio = if old.turned() { ratio.recip() } else { ratio };
                let target = ratio * (h / rh) / (w / rw);
                let dx = (1. - target.min(1.)) * 0.5;
                let dy = (1. - target.recip().min(1.)) * 0.5;
                fx.trim = [dx, dy, dx, dy];
            }
            Self::Crop {
                left,
                top,
                right,
                bottom,
            } => {
                // Undo the view transform before composing a second crop.
                let mut sides = [left, top, 1. - right, 1. - bottom];
                sides.rotate_left((old.degrees.rem_euclid(360.) / 90.).round() as usize % 4);
                if old.flip_h {
                    sides.swap(0, 2)
                }
                if old.flip_v {
                    sides.swap(1, 3)
                }
                fx.trim = [
                    l + sides[0] * rw,
                    t + sides[1] * rh,
                    r + sides[2] * rw,
                    b + sides[3] * rh,
                ];
            }
            Self::Compress(_) => unreachable!(),
        }
        let edited = data.with_effects(fx)?;
        w *= (1. - fx.trim[0] - fx.trim[2]) / rw;
        h *= (1. - fx.trim[1] - fx.trim[3]) / rh;
        (w, h) = fx.bounds(w, h);
        if self == Self::Reset {
            (w, h) = source.natural_size();
        }
        (picture.width, picture.height) = (w, h);
        Some((picture, edited))
    }
}

impl Editor {
    /// Avoid rasterizing vectors or silently discarding animation frames.
    pub fn can_transform_picture(&self) -> bool {
        self.picture_data().is_some_and(|data| {
            matches!(
                data.format,
                ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp
            )
        })
    }

    pub fn transform_picture(
        &mut self,
        operation: PictureOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_transform_picture() {
            return;
        }
        let Some(picture) = self.selected_picture() else {
            return;
        };
        let Some(data) = self.picture_data().cloned() else {
            return;
        };
        let selection = self.selection;
        let revision = self.revision();
        let original = data.bytes.clone();
        self.cropping = false;
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
        let task = cx.background_spawn(async move { operation.render(&data, picture) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |editor, window, cx| {
                if editor.revision() != revision
                    || editor.selection != selection
                    || !editor
                        .picture_data()
                        .is_some_and(|data| Arc::ptr_eq(&original, &data.bytes))
                {
                    cx.emit(EditorEvent::PictureError(
                        "文档或选区已改变，图片操作已取消。",
                    ));
                } else if let Some((picture, data)) = result {
                    editor.update_picture(picture, Some(data), window, cx);
                } else {
                    cx.emit(EditorEvent::PictureError(
                        "无法处理图片，请检查图片大小、格式或裁剪区域。",
                    ));
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_pixels_follow_the_displayed_orientation_size_and_transparency() {
        let original =
            image::RgbaImage::from_fn(4, 2, |x, y| image::Rgba([x as u8, y as u8, 20, 150]));
        let mut bytes = Cursor::new(Vec::new());
        original
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let data = ImageData::new(ImageFormat::Png, bytes.into_inner());
        let picture = InlineImage {
            placement: None,
            image: ImageId(1),
            width: 72.,
            height: 36.,
        };
        let pixels = |d: &ImageData| image::load_from_memory(&d.bytes).unwrap().to_rgba8();
        let (shown, rotated) = PictureOperation::RotateRight
            .render(&data, picture)
            .unwrap();
        assert_eq!((shown.width, shown.height), (36., 72.));
        assert_eq!(pixels(&rotated).get_pixel(1, 3), original.get_pixel(3, 0));
        let (restored, back) = PictureOperation::RotateLeft
            .render(&rotated, shown)
            .unwrap();
        assert_eq!(restored, picture);
        assert_eq!(pixels(&back), original);
        let (diagonal, angled) = PictureOperation::Angle(45.).render(&data, picture).unwrap();
        assert!((diagonal.width - diagonal.height).abs() < 0.001);
        let (back, _) = PictureOperation::Angle(0.)
            .render(&angled, diagonal)
            .unwrap();
        assert!(
            (back.width - picture.width).abs() < 0.001
                && (back.height - picture.height).abs() < 0.001
        );
        let (_, flipped) = PictureOperation::FlipHorizontal
            .render(&data, picture)
            .unwrap();
        assert_eq!(pixels(&flipped).get_pixel(0, 0), original.get_pixel(3, 0));
        let crop = PictureOperation::Crop {
            left: 0.25,
            top: 0.5,
            right: 0.75,
            bottom: 1.,
        };
        let (shown, cropped) = crop.render(&data, picture).unwrap();
        assert_eq!((shown.width, shown.height), (36., 18.));
        assert_eq!((cropped.width, cropped.height), (2, 1));
        assert_eq!(pixels(&cropped).get_pixel(0, 0), original.get_pixel(1, 1));
    }
}
