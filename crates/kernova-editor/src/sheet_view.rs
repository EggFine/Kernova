//! Drawing what lies over a sheet's cells in a window: charts, shapes and
//! pictures, as [`crate::sheet_draw`] draws them on any surface.

use crate::drawing::window::{ShapePictures, ShapeScreen};
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::shape_draw::ShapePainter;
use crate::sheet_draw::{LaidCharts, ObjectPainter};
use gpui_kit::{App, Pixels, Point, Window, WindowTextSystem};
use kernova_chart::{Chart, Picture};
use kernova_sheet::{Frame, ObjectId, Workbook};
use std::rc::Rc;

pub use crate::sheet_draw::SheetNumerals;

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
    fn painter<'a>(&'a self, text_system: &'a WindowTextSystem) -> ObjectPainter<'a> {
        ObjectPainter {
            workbook: self.workbook,
            shapes: ShapePainter {
                images: self.workbook.images(),
                palette: self.workbook.theme().palette(),
                fonts: self.fonts,
                text_system,
                kept: Some(&self.pictures.pictures.shapes.made),
            },
            charts: &self.pictures.charts,
            state: self.state,
        }
    }

    /// A chart with the data it shows, as it is laid out in its frame, in
    /// points: for what is at a place on it.
    pub fn chart(&self, object: ObjectId, window: &Window) -> Option<(Rc<Chart>, Rc<Picture>)> {
        self.painter(window.text_system()).chart(object)
    }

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
        let frame = Frame {
            x: 0,
            y: 0,
            ..*frame
        };
        let scale = zoom * PX_PER_PT;
        let pictures = &self.pictures.pictures;
        let text_system = window.text_system().clone();
        let mut canvas = ShapeScreen::new(origin, scale, self.fonts, pictures, window, cx);
        self.painter(&text_system)
            .object(&mut canvas, object, &frame);
    }
}
