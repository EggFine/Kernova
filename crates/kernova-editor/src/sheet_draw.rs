//! Drawing the charts, shapes and pictures over a sheet's cells, for any
//! surface: a window or a PDF's page.
//!
//! [`ObjectPainter`] draws one object at a time, at the origin of the
//! coordinates pushed for it, as [`crate::shape_draw`] and `kernova-chart`
//! draw it. What a shape's text leaves unset is as Excel has it: the
//! theme's body fonts in 11 point, from the top left. Charts are laid out
//! once and kept in [`LaidCharts`] for as long as they show the same.

use crate::chart_view::lay_out;
use crate::shape_draw::{Loaded, ShapeCanvas, ShapePainter, TextDefaults, draw_text};
use kernova_chart::{Chart, Numerals};
use kernova_drawing::Scene;
use kernova_sheet::{Frame, ObjectId, ObjectKind, Palette, Sheet, SheetShape, Workbook};
use kernova_slides::{Alignment, Spacing, VerticalAnchor};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The size of a shape's text where it says none, in points.
const TEXT_SIZE: f32 = 11.0;

/// A workbook's number formats, for the charts in it, with the day it
/// counts dates from.
pub struct SheetNumerals {
    pub from_1904: bool,
}

impl Numerals for SheetNumerals {
    fn format(&self, value: f64, code: &str) -> String {
        let _dates = kernova_sheet::format::Dates::from_1904(self.from_1904);
        kernova_sheet::format::format_number(value, code)
    }
}

/// A chart laid out, and what it was laid out from.
#[derive(Clone)]
struct Laid {
    /// The state of the workbook this was last found right for.
    state: u64,
    chart: Rc<Chart>,
    palette: Palette,
    family: (String, String),
    size: (f32, f32),
    picture: Rc<kernova_chart::Picture>,
}

/// The charts laid out, kept from one drawing to the next. Clones share it.
#[derive(Clone, Default)]
pub(crate) struct LaidCharts(Rc<RefCell<HashMap<ObjectId, Laid>>>);

impl LaidCharts {
    /// Lets go of the charts `workbook` has no more.
    pub(crate) fn keep_those_of(&self, workbook: &Workbook) {
        let mut laid = self.0.borrow_mut();
        laid.retain(|id, _| workbook.object(*id).is_some());
    }
}

/// Draws the objects over the sheets of a workbook.
pub(crate) struct ObjectPainter<'a> {
    pub(crate) workbook: &'a Workbook,
    pub(crate) shapes: ShapePainter<'a>,
    pub(crate) charts: &'a LaidCharts,
    /// A number that is another whenever the workbook is: charts read their
    /// cells again only then.
    pub(crate) state: u64,
}

impl ObjectPainter<'_> {
    /// Draws an object `frame` large, turned and mirrored as that says, its
    /// top left corner where `frame` has it.
    pub(crate) fn object(&self, canvas: &mut impl ShapeCanvas, id: ObjectId, frame: &Frame) {
        let Some((sheet, object)) = self.workbook.object(id) else {
            return;
        };
        let at = crate::shape_draw::place(frame);
        match &object.kind {
            ObjectKind::Chart(chart) => {
                let size = at.size();
                if size.0 <= 0.0 || size.1 <= 0.0 {
                    return;
                }
                let (_, picture) = self.laid(id, chart, sheet, size);
                let mut fills = Vec::new();
                chart.clone().each_fill(&mut |fill| {
                    if fill.picture().is_some() {
                        fills.push(fill.clone());
                    }
                });
                let scene = Scene {
                    palette: &self.shapes.palette,
                    pictures: &Loaded::of(self.shapes.images, canvas, &fills),
                    kept: self.shapes.kept,
                };
                canvas.canvas().push_transform(at.transform());
                picture.draw(canvas.canvas(), &scene);
                canvas.canvas().pop();
            }
            ObjectKind::Shape(shape) => {
                self.shapes.shape(canvas, &shape.geometry, &at);
                let Some(geometry) = self.workbook.shape_shown(id) else {
                    return;
                };
                if geometry.text.is_empty() {
                    return;
                }
                let defaults = self.text_defaults(shape);
                let scale = canvas.text_scale();
                let text = self
                    .shapes
                    .shape_text(scale, &geometry, &at, &defaults, 0, false);
                draw_text(canvas, &text);
            }
            ObjectKind::Picture(picture) => self.shapes.picture(canvas, picture, &at),
        }
    }

    /// What a shape's text leaves unset. Over a fill, its colour is one that
    /// can be read there.
    fn text_defaults(&self, shape: &SheetShape) -> TextDefaults {
        let theme = self.workbook.theme();
        let palette = &self.shapes.palette;
        let paper = theme.colors.light1;
        let behind = shape.geometry.fill.ground(paper, palette);
        TextDefaults {
            sizes: [TEXT_SIZE; 9],
            first_level: None,
            alignment: Alignment::Left,
            anchor: VerticalAnchor::Top,
            heading_fonts: false,
            body: false,
            line_spacing: Spacing::Lines(1.0),
            color: palette.shape_text_on(behind.unwrap_or(paper)),
            bold: false,
            fonts: theme.fonts.clone(),
            link: theme.colors.link,
        }
    }

    /// The chart with its data as it was laid out, or laid out now if what
    /// it shows has changed since.
    fn laid(
        &self,
        id: ObjectId,
        chart: &Chart,
        sheet: &Sheet,
        size: (f32, f32),
    ) -> (Rc<Chart>, Rc<kernova_chart::Picture>) {
        let mut charts = self.charts.0.borrow_mut();
        if let Some(laid) = charts.get(&id)
            && laid.state == self.state
            && laid.size == size
        {
            return (laid.chart.clone(), laid.picture.clone());
        }
        let mut chart = chart.clone();
        self.workbook.fill_chart(&mut chart, sheet.id());
        let palette = self.shapes.palette;
        let body = &self.workbook.theme().fonts.body;
        let family = (body.latin.clone(), body.east_asian.clone());
        if let Some(laid) = charts.get_mut(&id)
            && *laid.chart == chart
            && laid.palette == palette
            && laid.family == family
            && laid.size == size
        {
            laid.state = self.state;
            return (laid.chart.clone(), laid.picture.clone());
        }
        let picture = Rc::new(lay_out(
            &chart,
            size,
            &palette,
            (&family.0, &family.1),
            self.shapes.fonts,
            self.shapes.text_system,
        ));
        let chart = Rc::new(chart);
        let laid = Laid {
            state: self.state,
            chart: chart.clone(),
            palette,
            family,
            size,
            picture: picture.clone(),
        };
        charts.insert(id, laid);
        (chart, picture)
    }

    /// A chart with the data it shows, as it is laid out in its own frame.
    pub(crate) fn chart(&self, id: ObjectId) -> Option<(Rc<Chart>, Rc<kernova_chart::Picture>)> {
        let (sheet, object) = self.workbook.object(id)?;
        let frame = Frame {
            x: 0,
            y: 0,
            ..sheet.object_frame(object)
        };
        let size = crate::shape_draw::place(&frame).size();
        let shown = size.0 > 0.0 && size.1 > 0.0;
        shown.then(|| Some(self.laid(id, object.chart()?, sheet, size)))?
    }
}
