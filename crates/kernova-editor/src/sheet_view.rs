//! Drawing what lies over a sheet's cells in a window: charts, shapes and
//! pictures, as [`crate::sheet_draw`] draws them on any surface.

use crate::drawing::window::{ShapePictures, ShapeScreen};
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::shape_draw::ShapePainter;
use crate::sheet_draw::{LaidCharts, ObjectPainter};
use gpui_kit::{App, Pixels, Point, Window};
use kernova_sheet::{Frame, ObjectId, Workbook};

/// What a window keeps for the objects over a workbook's sheets: their
/// pictures, decoded once, and its charts, laid out once.
#[derive(Clone, Default)]
pub struct SheetPictures {
    pictures: ShapePictures,
    charts: LaidCharts,
}

impl SheetPictures {
    /// For another workbook.
    pub fn new(workbook: &Workbook) -> Self {
        SheetPictures {
            pictures: ShapePictures::new(workbook.images()),
            charts: LaidCharts::default(),
        }
    }

    /// Takes in what `workbook` has now.
    pub fn update(&mut self, workbook: &Workbook) {
        self.pictures.update(workbook.images());
        self.charts.keep_those_of(workbook);
    }
}

/// Draws the objects of a workbook in a window.
pub struct SheetObjects<'a> {
    pub workbook: &'a Workbook,
    /// A number that is another whenever the workbook is.
    pub state: u64,
    pub pictures: &'a SheetPictures,
    pub fonts: &'a FontBook,
}

impl SheetObjects<'_> {
    /// Draws an object with the top left corner of its frame at `origin`,
    /// `zoom` times its size. The frame need not be the object's own: a drag
    /// shows it elsewhere before it is let go.
    pub fn paint(
        &self,
        object: ObjectId,
        frame: &Frame,
        origin: Point<Pixels>,
        zoom: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text_system = window.text_system().clone();
        let painter = ObjectPainter {
            workbook: self.workbook,
            shapes: ShapePainter {
                images: self.workbook.images(),
                palette: self.workbook.theme().palette(),
                fonts: self.fonts,
                text_system: &text_system,
                kept: Some(&self.pictures.pictures.shapes.made),
            },
            charts: &self.pictures.charts,
            state: self.state,
        };
        let frame = Frame {
            x: 0,
            y: 0,
            ..*frame
        };
        let scale = zoom * PX_PER_PT;
        let pictures = &self.pictures.pictures;
        let mut canvas = ShapeScreen::new(origin, scale, self.fonts, pictures, window, cx);
        painter.object(&mut canvas, object, &frame);
    }
}
