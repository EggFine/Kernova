//! Pictures, addressed by their place in the text rather than the bytes
//! they share with any other occurrences.

use super::{Drag, EditKind, Editor, EditorEvent, Selection, input::delete_selection};
use gpui_kit::{Bounds, Context, CursorStyle, Pixels, Point, Window, point, px, size};
use kernova_document::{IMAGE_CHAR, ImageData, ImageFormat, ImageId, InlineImage, Position};
use kernova_ooxml::cards::Card;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

mod arrange;
pub use arrange::Arrange;
mod handles;
mod layers;
pub mod options;
mod placement;
mod transform;
pub(crate) use handles::{PictureDrag, PictureFrame};
pub use layers::PictureOrder;
pub(crate) use placement::PictureMove;
pub use transform::PictureOperation;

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
        let max_width = self.picture_width();
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            let at = delete_selection(tx, selection)?;
            let image = InlineImage::fitting(ImageId(0), &data, max_width);
            let id = tx.add_image(data)?;
            Ok(Selection::collapsed(
                tx.insert_image(at, InlineImage { image: id, ..image })?,
            ))
        });
    }

    fn picture_width(&self) -> f32 {
        let pos = self.ordered_selection().0;
        if let Some(text) = self.text_view()
            && let Some(line) = text.placed_line(pos, false)
        {
            let width = text.layout().line(line).paragraph.available_width;
            if width > px(0.) {
                return f32::from(width) / crate::layout::PX_PER_PT;
            }
        }
        if self.page_text.is_none()
            && let Some(section) = self.doc.section(self.section_here())
            && let Some(width) = section.columns.and_then(|cols| cols.width(&section.page))
        {
            return width;
        }
        self.text_width()
    }

    fn picture_at(&self, pos: Position) -> Option<InlineImage> {
        let (_, picture) = self
            .doc
            .paragraph(pos.block)?
            .images()
            .find(|(at, _)| *at == pos.offset)?;
        let data = self.doc.image(picture.image)?;
        Card::of(&data.bytes).is_none().then_some(picture)
    }

    /// Only a selection of one whole picture is a picture selection.
    pub fn selected_picture(&self) -> Option<InlineImage> {
        if self.selection.is_collapsed() {
            return None;
        }
        let (start, end) = self.ordered_selection();
        if start.block != end.block || end.offset != start.offset + IMAGE_CHAR.len_utf8() {
            return None;
        }
        self.picture_at(start)
    }

    pub fn picture_data(&self) -> Option<&ImageData> {
        self.doc.image(self.selected_picture()?.image)
    }

    /// Offer actual image bytes for pasting into other applications. The
    /// normal Copy command preserves Kernova's document formatting instead.
    pub fn copy_picture(&self, cx: &mut Context<Self>) {
        if let Some(data) = self.picture_data() {
            let image = gpui_kit::Image::from_bytes(gpui_format(data.format), data.bytes.to_vec());
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&image));
        }
    }

    /// Select the last picture after inserting a batch of files.
    pub fn select_previous_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.selection.head;
        if self.selection.is_collapsed()
            && let Some(offset) = head.offset.checked_sub(IMAGE_CHAR.len_utf8())
        {
            self.select_picture(Position::new(head.block, offset), window, cx);
        }
    }

    fn select_picture(
        &mut self,
        anchor: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.picture_at(anchor).is_none() {
            return false;
        }
        let head = Position::new(anchor.block, anchor.offset + IMAGE_CHAR.len_utf8());
        self.select(
            Selection {
                anchor,
                head,
                upstream: true,
            },
            window,
            cx,
        );
        true
    }

    pub fn resize_picture(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut picture) = self.selected_picture() else {
            return;
        };
        if (picture.width, picture.height) == (width, height) {
            return;
        }
        picture.width = width;
        picture.height = height;
        self.update_picture(picture, None, window, cx);
    }

    pub fn reset_picture_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(data) = self.picture_data() {
            let (width, height) = data.natural_size();
            self.resize_picture(width, height, window, cx);
        }
    }

    pub fn fit_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picture) = self.selected_picture() {
            let width = self.picture_width();
            self.resize_picture(width, width * picture.height / picture.width, window, cx);
        }
    }

    pub fn replace_picture(
        &mut self,
        data: ImageData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(picture) = self.selected_picture() {
            self.update_picture(picture, Some(data), window, cx);
        }
    }

    /// Change only the selected occurrence and keep its link and formatting.
    /// New pixels and their reference belong to the same undo step.
    fn update_picture(
        &mut self,
        mut picture: InlineImage,
        data: Option<ImageData>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ![picture.width, picture.height]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
        {
            return;
        }
        self.cropping = false;
        let floating = picture.placement.is_some();
        self.edit(EditKind::Other, window, cx, move |tx, selection| {
            if let Some(data) = data {
                picture.image = tx.add_image(data)?;
            }
            tx.format_text(selection.range(), |props| {
                if props.picture().is_none_or(|old| old.image != picture.image)
                    || !picture.placement.is_some_and(|p| p.wrap.uses_contour())
                {
                    props.wrap_polygon = None;
                }
                props.image = Some(Box::new(picture))
            })?;
            Ok(selection)
        });
        if floating {
            self.autoscroll = false;
        }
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
