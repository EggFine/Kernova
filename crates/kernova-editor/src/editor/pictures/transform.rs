//! Pixel operations run off the UI thread. Keep the original resource for
//! undo and for other references, and encode the edited picture losslessly.

use super::*;
use gpui_kit::AppContext as _;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PictureOperation {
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
    fn apply(self, image: DynamicImage, picture: &mut InlineImage) -> Option<DynamicImage> {
        Some(match self {
            Self::RotateLeft | Self::RotateRight => {
                std::mem::swap(&mut picture.width, &mut picture.height);
                if self == Self::RotateRight {
                    image.rotate90()
                } else {
                    image.rotate270()
                }
            }
            Self::FlipHorizontal => image.fliph(),
            Self::FlipVertical => image.flipv(),
            Self::Crop {
                left,
                top,
                right,
                bottom,
            } => {
                let (w, h) = (image.width(), image.height());
                let x = (w as f32 * left).round() as u32;
                let y = (h as f32 * top).round() as u32;
                let width = ((w as f32 * right).round() as u32).min(w).checked_sub(x)?;
                let height = ((h as f32 * bottom).round() as u32).min(h).checked_sub(y)?;
                if width == 0 || height == 0 {
                    return None;
                }
                picture.width *= width as f32 / w as f32;
                picture.height *= height as f32 / h as f32;
                image.crop_imm(x, y, width, height)
            }
        })
    }

    fn render(
        self,
        data: &ImageData,
        mut picture: InlineImage,
    ) -> Option<(InlineImage, ImageData)> {
        let mut limits = Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        let bytes = Cursor::new(&*data.bytes);
        let image = if data.format == ImageFormat::Png {
            let decoder = image::codecs::png::PngDecoder::with_limits(bytes, limits).ok()?;
            if decoder.is_apng().ok()? {
                return None;
            }
            decode(decoder)?
        } else {
            let mut reader = ImageReader::new(bytes).with_guessed_format().ok()?;
            reader.limits(limits);
            decode(reader.into_decoder().ok()?)?
        };
        let image = self.apply(image, &mut picture)?;
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
        Some((
            picture,
            ImageData::new(ImageFormat::Png, bytes.into_inner()),
        ))
    }
}

/// GPUI applies EXIF orientation before displaying a photo. Use the same
/// coordinates here so a crop always takes the part the user selected.
fn decode(mut decoder: impl ImageDecoder) -> Option<DynamicImage> {
    if decoder.total_bytes() > 128 * 1024 * 1024 {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(image)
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
