//! Pictures: inserting them, and keeping them ready to draw.

use super::{EditKind, Editor, Selection, input::delete_selection};
use gpui_kit::{Context, Window};
use kernova_document::{ImageData, ImageFormat, ImageId, InlineImage};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

impl Editor {
    /// The document's pictures as GPUI images, made again only for pictures
    /// that are new or changed.
    pub(super) fn gpui_images(&mut self) -> Rc<HashMap<ImageId, Arc<gpui_kit::Image>>> {
        let pictures = self.doc.images();
        let current = pictures.len() == self.images.len()
            && pictures.iter().all(|(id, data)| {
                self.images
                    .get(id)
                    .is_some_and(|image| image.bytes() == &data.bytes[..])
            });
        if !current {
            let images = pictures
                .iter()
                .map(|(id, data)| {
                    let image =
                        gpui_kit::Image::from_bytes(gpui_format(data.format), data.bytes.to_vec());
                    (*id, Arc::new(image))
                })
                .collect();
            self.images = Rc::new(images);
        }
        self.images.clone()
    }

    /// Inserts a picture in place of the selection, at its natural size made
    /// smaller to fit between the margins.
    pub fn insert_picture(&mut self, data: ImageData, window: &mut Window, cx: &mut Context<Self>) {
        let max_width = self.doc.page().content_width();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let image = InlineImage::fitting(ImageId(0), &data, max_width);
            let id = tx.add_image(data)?;
            Ok(Selection::collapsed(
                tx.insert_image(at, InlineImage { image: id, ..image })?,
            ))
        });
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
