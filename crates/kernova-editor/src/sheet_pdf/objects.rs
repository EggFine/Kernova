//! The charts, shapes and pictures over the cells, printed where the page's
//! rows and columns have them: rows that grow to fit their text take the
//! objects on them along.

use super::SheetLayout;
use crate::drawing::pdf::{PdfCanvas, PdfImages, PdfPictures, PdfShapes};
use crate::fonts::FontBook;
use crate::pdf::GlyphWriter;
use crate::shape_draw::{ShapePainter, emu};
use crate::sheet_draw::{LaidCharts, ObjectPainter};
use gpui_kit::WindowTextSystem;
use kernova_drawing::PictureCache;
use kernova_sheet::{Anchor, CellRange, CellRef, Corner, Frame, Object, Sheet, Workbook};
use krilla::surface::Surface;

/// EMU to the point.
const POINT: f32 = 12_700.0;

/// What a PDF keeps for the objects on all its pages.
#[derive(Default)]
pub(super) struct Kept {
    charts: LaidCharts,
    cache: PictureCache,
    images: PdfImages,
    pictures: PdfPictures,
}

/// Whether an object prints: it shows, and 打印对象 is on.
fn prints(object: &Object) -> bool {
    !object.hidden && !object.unprinted
}

/// What a sheet prints when nothing says so: the cells it uses, and those
/// its objects reach.
pub(super) fn used_with_objects(workbook: &Workbook, sheet: &Sheet) -> Option<CellRange> {
    let objects = sheet.objects().into_iter().filter(|object| prints(object));
    let under = objects.filter_map(|object| match &object.anchor {
        Anchor::Page {
            x,
            y,
            width,
            height,
        } => {
            let held = Anchor::Cell {
                from: sheet.corner_at(*x, *y),
                width: *width,
                height: *height,
            };
            sheet.cells_under(&held)
        }
        anchor => sheet.cells_under(anchor),
    });
    under
        .chain(workbook.used_range(sheet.id()))
        .reduce(|all, range| {
            let start = CellRef::new(
                all.start.row.min(range.start.row),
                all.start.col.min(range.start.col),
            );
            let end = CellRef::new(
                all.end.row.max(range.end.row),
                all.end.col.max(range.end.col),
            );
            CellRange::new(start, end)
        })
}

impl SheetLayout<'_> {
    /// Where a line starts, in points from the area's first: `first` is
    /// that, `line` the one asked for, and `size` says how large each is.
    fn along(first: u32, line: u32, size: impl Fn(u32) -> f32) -> f32 {
        match line >= first {
            true => (first..line).map(size).sum(),
            false => -(line..first).map(size).sum::<f32>(),
        }
    }

    /// Where a corner is, in points from the top left of the area printed.
    fn corner(&self, corner: &Corner) -> (f32, f32) {
        let (row, col) = (corner.cell.row, corner.cell.col);
        let left = Self::along(self.cols[0].0, col, |col| self.width(col));
        let top = Self::along(self.rows[0].0, row, |row| self.height(row));
        (
            left + emu(corner.x).min(self.width(col)),
            top + emu(corner.y).min(self.height(row)),
        )
    }

    /// Where an object prints on a page whose top left corner is at `(x, y)`
    /// of the area.
    fn printed(&self, object: &Object, (x, y): (f32, f32)) -> Frame {
        let own = self.sheet.object_frame(object);
        let length = |points: f32| (points * POINT).round() as i64;
        let ((left, top), width, height) = match &object.anchor {
            Anchor::Cells { from, to } => {
                let ((left, top), (right, bottom)) = (self.corner(from), self.corner(to));
                let size = |points: f32| length(points.max(0.0));
                ((left, top), size(right - left), size(bottom - top))
            }
            anchor => {
                let from = match anchor {
                    Anchor::Cell { from, .. } => *from,
                    _ => self.sheet.corner_at(own.x, own.y),
                };
                (self.corner(&from), own.width, own.height)
            }
        };
        Frame {
            x: length(left - x),
            y: length(top - y),
            width,
            height,
            ..own
        }
    }

    /// Draws the objects over a page of a size, whose top left corner is at
    /// `corner` of the area printed, in points.
    pub(super) fn objects(
        &self,
        surface: &mut Surface<'_>,
        glyphs: &mut GlyphWriter<'_>,
        kept: &mut Kept,
        (corner, size): ((f32, f32), (f32, f32)),
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) {
        let objects = self.sheet.objects();
        if objects.is_empty() {
            return;
        }
        let workbook: &Workbook = self.workbook;
        let painter = ObjectPainter {
            workbook,
            shapes: ShapePainter {
                images: workbook.images(),
                palette: workbook.theme().palette(),
                fonts,
                text_system,
                kept: Some(&kept.cache),
            },
            charts: &kept.charts,
            state: 0,
        };
        let canvas = PdfCanvas::new(surface, glyphs, &mut kept.pictures, fonts, text_system);
        let mut canvas = PdfShapes {
            canvas,
            made: &mut kept.images,
            images: workbook.images(),
        };
        for object in objects.into_iter().filter(|object| prints(object)) {
            let frame = self.printed(object, corner);
            // One that ends where the page starts is on the page before,
            // though half of its line is on this one.
            let on = |from: i64, length: i64, size: f32| {
                emu(from + length) > 0.01 && emu(from) < size - 0.01
            };
            let turned = object.rotation != 0.0;
            if turned || on(frame.x, frame.width, size.0) && on(frame.y, frame.height, size.1) {
                painter.object(&mut canvas, object.id, &frame);
            }
        }
    }
}
