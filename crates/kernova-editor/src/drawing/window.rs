//! Drawing shapes with their pictures and their text in a window: what
//! [`crate::shape_draw`] draws goes to a [`ScreenCanvas`], and pictures,
//! which GPUI decodes once and keeps, to the window itself.

use super::page::{self, PictureFile};
use super::screen::{ScreenCanvas, ScreenPictures};
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::shape_draw::ShapeCanvas;
use crate::text_box::TextBox;
use gpui_kit::{App, Bounds, Image, Pixels, Point, Window, fill, point, px, size};
use kernova_document::{ImageData, ImageFormat, ImageId};
use kernova_drawing::{Affine, Bitmap, Canvas, Paint, Path, Rect};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The pictures of a presentation or a workbook, ready for the screen: each
/// made once, and kept while the file keeps it, so that it is decoded once.
#[derive(Clone, Default)]
pub struct ShapePictures {
    images: HashMap<ImageId, Arc<PictureFile>>,
    /// What the window keeps of the shapes drawn beside them.
    pub(crate) shapes: ScreenPictures,
}

impl ShapePictures {
    pub fn new(images: &BTreeMap<ImageId, ImageData>) -> Self {
        let mut pictures = ShapePictures::default();
        pictures.update(images);
        pictures
    }

    /// Takes in the pictures the file has now: new ones are made, gone ones
    /// let go of.
    pub fn update(&mut self, images: &BTreeMap<ImageId, ImageData>) {
        self.images.retain(|id, file| {
            images
                .get(id)
                .is_some_and(|data| file.image.bytes() == &data.bytes[..])
        });
        for (id, data) in images {
            self.images.entry(*id).or_insert_with(|| {
                Arc::new(PictureFile::new(Image::from_bytes(
                    gpui_format(data.format),
                    data.bytes.to_vec(),
                )))
            });
        }
    }

    /// A picture small, for the galleries of what can be done to it:
    /// `None` while it is being decoded, and if it cannot be.
    pub fn sample(&self, id: ImageId, window: &mut Window, cx: &mut App) -> Option<Arc<Bitmap>> {
        let file = self.file(id)?;
        let decoded = file.image.clone().use_render_image(window, cx)?;
        file.dots(|| page::decoded(&decoded))?;
        file.sample((160, 120))
    }

    pub(crate) fn file(&self, id: ImageId) -> Option<Arc<PictureFile>> {
        self.images.get(&id).cloned()
    }
}

fn gpui_format(format: ImageFormat) -> gpui_kit::ImageFormat {
    match format {
        ImageFormat::Png => gpui_kit::ImageFormat::Png,
        ImageFormat::Jpeg => gpui_kit::ImageFormat::Jpeg,
        ImageFormat::Gif => gpui_kit::ImageFormat::Gif,
        ImageFormat::Bmp => gpui_kit::ImageFormat::Bmp,
        ImageFormat::Webp => gpui_kit::ImageFormat::Webp,
        ImageFormat::Tiff => gpui_kit::ImageFormat::Tiff,
        ImageFormat::Svg => gpui_kit::ImageFormat::Svg,
    }
}

/// A window's canvas with a file's pictures.
pub(crate) struct ShapeScreen<'a> {
    pub(crate) canvas: ScreenCanvas<'a>,
    pictures: &'a ShapePictures,
}

impl<'a> ShapeScreen<'a> {
    /// The window from `origin`, points drawn `scale` pixels large.
    pub(crate) fn new(
        origin: Point<Pixels>,
        scale: f32,
        fonts: &'a FontBook,
        pictures: &'a ShapePictures,
        window: &'a mut Window,
        cx: &'a mut App,
    ) -> Self {
        ShapeScreen {
            canvas: ScreenCanvas::new(origin, scale, fonts, &pictures.shapes, window, cx),
            pictures,
        }
    }
}

impl ShapeCanvas for ShapeScreen<'_> {
    fn canvas(&mut self) -> &mut dyn Canvas {
        &mut self.canvas
    }

    fn text_scale(&self) -> f32 {
        self.canvas.scale() / PX_PER_PT
    }

    fn picture(&mut self, image: ImageId, (width, height): (f32, f32), whole: Rect, _: bool) {
        let canvas = &mut self.canvas;
        let file = self.pictures.file(image);
        let shown = canvas.upright(0.0, 0.0, width, height);
        let found = file.and_then(|file| {
            let image = file.image.clone();
            let window = image.use_render_image(canvas.window, canvas.cx)?;
            Some((file, window))
        });
        let Some((file, decoded)) = found else {
            // While it decodes, or if it cannot be, a grey box holds its
            // place.
            let grey = gpui_kit::hsla(0.0, 0.0, 0.85, 1.0);
            canvas.masked(|window, _| window.paint_quad(fill(shown, grey)));
            return;
        };
        if canvas.current().is_upright() {
            let grow = canvas.current().uniform_scale() * canvas.scale();
            let whole = Bounds::new(
                shown.origin + point(px(whole.x * grow), px(whole.y * grow)),
                size(px(whole.width * grow), px(whole.height * grow)),
            );
            canvas.masked(|window, _| {
                let _ = window.paint_image(shown, whole, Default::default(), decoded, 0, false);
            });
            return;
        }
        // The window draws pictures upright only.
        if let Some(bitmap) = file.dots(|| page::decoded(&decoded)) {
            let place = Affine::translate(whole.x, whole.y).then(Affine::scale(
                whole.width / bitmap.width() as f32,
                whole.height / bitmap.height() as f32,
            ));
            let paint = Paint::Picture {
                bitmap,
                place,
                tiled: false,
                smooth: true,
                alpha: 1.0,
            };
            let shown = Rect::new(0.0, 0.0, width, height);
            canvas.fill(&Path::rect(shown), &paint);
        }
    }

    fn dots(&mut self, image: ImageId) -> Option<Arc<Bitmap>> {
        let file = self.pictures.file(image)?;
        let (window, cx) = (&mut *self.canvas.window, &mut *self.canvas.cx);
        let decoded = file.image.clone().use_render_image(window, cx)?;
        file.dots(|| page::decoded(&decoded))
    }

    fn text(&mut self, text: &TextBox, x: f32, y: f32) {
        self.canvas.text_box(text, x, y);
    }
}
